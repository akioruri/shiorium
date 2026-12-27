// Run once against an empty personal_jwks database. No external network requests.
import { generateKeyPairSync, sign, randomUUID } from "node:crypto";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { writeFile, mkdtemp } from "node:fs/promises";
import { request } from "node:http";
import assert from "node:assert/strict";
const issuer = "https://login.example.invalid/oidc",
  origin = "https://kb.example.invalid";
const db = process.env.SHIORIUM_DATABASE_URL;
assert.equal(new URL(db).pathname, "/personal_jwks");
const { publicKey, privateKey } = generateKeyPairSync("rsa", {
  modulusLength: 2048,
});
const jwks = (await mkdtemp("target/signing-")) + "/keys.json";
await writeFile(
  jwks,
  JSON.stringify({
    keys: [
      {
        ...publicKey.export({ format: "jwk" }),
        kid: "test",
        use: "sig",
        alg: "RS256",
      },
    ],
  }),
);
const env = {
  PATH: process.env.PATH,
  SHIORIUM_PYTHON: process.env.SHIORIUM_PYTHON,
  SHIORIUM_SETTINGS_KEY: randomUUID(),
  PGUSER: process.env.PGUSER,
  PGPASSWORD: process.env.PGPASSWORD,
  SHIORIUM_MODE: "jwks",
  SHIORIUM_BIND: "127.0.0.1:18787",
  SHIORIUM_ORIGIN: origin,
  SHIORIUM_ISSUER: issuer,
  SHIORIUM_JWKS_FILE: jwks,
  SHIORIUM_DATABASE_URL: db,
};
const bin = "target/debug/shiorium";
execFileSync(bin, ["personal", "init", "test"], { env });
const child = spawn(bin, ["personal"], {
  env,
  stdio: ["ignore", "ignore", "inherit"],
});
function jwt(override = {}) {
  const b = (o) => Buffer.from(JSON.stringify(o)).toString("base64url");
  const input =
    b({ kid: "test", alg: "RS256" }) +
    "." +
    b({
      iss: issuer,
      sub: "test",
      scope: "knowledge:read knowledge:write",
      exp: Math.floor(Date.now() / 1000) + 120,
      aud: origin + "/mcp",
      ...override,
    });
  return (
    input +
    "." +
    sign("sha256", Buffer.from(input), privateKey).toString("base64url")
  );
}
function rpc(name, args, token = jwt()) {
  return new Promise((resolve, reject) => {
    const req = request(
      "http://127.0.0.1:18787/mcp",
      {
        method: "POST",
        headers: {
          host: "kb.example.invalid",
          authorization: "Bearer " + token,
          accept: "application/json, text/event-stream",
          "content-type": "application/json",
        },
      },
      (res) => {
        let s = "";
        res.on("data", (d) => (s += d));
        res.on("end", () =>
          resolve({
            status: res.statusCode,
            result: s ? JSON.parse(s).result : null,
          }),
        );
      },
    );
    req.on("error", reject);
    req.end(
      JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method: "tools/call",
        params: { name, arguments: args },
      }),
    );
  });
}
try {
  const url = "http://127.0.0.1:18787/.well-known/oauth-protected-resource/mcp";
  for (let i = 0; i < 100; i++) {
    if (
      await fetch(url)
        .then((r) => r.ok)
        .catch(() => false)
    )
      break;
    await new Promise((r) => setTimeout(r, 50));
  }
  const meta = await (await fetch(url)).json();
  assert.equal(meta.resource, origin + "/mcp");
  assert.deepEqual(meta.authorization_servers, [issuer]);
  assert.equal(
    (await rpc("list_knowledge_bases", {}, jwt({ aud: "invalid" }))).status,
    401,
  );
  const kb = (await rpc("list_knowledge_bases", {})).result.structuredContent
    .results[0].id;
  const args = { kb, title: "test", body: "hello", request_id: randomUUID() };
  assert(
    (await rpc("create_page", args, jwt({ scope: "knowledge:read" }))).result
      .isError,
  );
  const page = (await rpc("create_page", args)).result.structuredContent;
  assert.equal(
    (await rpc("fetch", { id: page.id })).result.structuredContent.text,
    "hello",
  );
  if (process.env.SHIORIUM_TEST_WORKERS === "1") {
    const { verifyWorkers } = await import("./verify-workers.mjs");
    await verifyWorkers({ bin, db, env, jwt });
  }
  execFileSync("psql", [
    db,
    "-c",
    "UPDATE users SET disabled=true WHERE subject='test'",
  ]);
  assert.equal((await rpc("fetch", { id: page.id })).status, 403);
  console.log("JWKS personal MCP authorization, scope and revocation passed");
} finally {
  if (child.exitCode === null) {
    child.kill("SIGINT");
    await once(child, "exit");
  }
}
