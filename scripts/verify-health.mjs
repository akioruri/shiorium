// Run only on the fresh, disposable database created by regression.sh.
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import {
  origin,
  api,
  current,
  system,
  configure,
  wait,
} from "./personal-test-client.mjs";
const url = process.env.SHIORIUM_DATABASE_URL;
assert.equal(new URL(url).pathname, "/personal_health");
const bin = "target/debug/shiorium";
const key = randomBytes(32).toString("hex");
const name = "凭据回归";
const secret = randomBytes(32).toString("hex");
const launch = async (settings, run) => {
  const child = spawn(bin, ["personal"], {
    env: {
      ...process.env,
      SHIORIUM_SETTINGS_KEY: settings,
      SHIORIUM_BIND: new URL(origin).host,
    },
    stdio: "ignore",
  });
  try {
    await wait(async () => {
      assert.equal(child.exitCode, null, "health service startup failed");
      return fetch(origin + "/livez").then(
        (r) => r.ok,
        () => false,
      );
    });
    await run();
  } finally {
    if (child.exitCode === null) {
      child.kill("SIGINT");
      await once(child, "exit");
    }
  }
};
const status = async (n) => {
  const r = await fetch(origin + "/readyz");
  assert.equal(r.status, n);
  assert.equal(await r.text(), "");
  assert.equal((await fetch(origin + "/livez")).status, 200);
};
const sql = (text) =>
  execFileSync("psql", ["-XqAt", "-v", "ON_ERROR_STOP=1", url, "-c", text], {
    encoding: "utf8",
  }).trim();
execFileSync(bin, ["personal", "init", "owner"], {
  env: { ...process.env, SHIORIUM_BIND: new URL(origin).host },
});
let kb;
await launch(key, async () => {
  await status(200);
  kb = (await api("list_knowledge_bases")).results[0].id;
  const s = await system("save", {
    name,
    endpoint: "http://127.0.0.1:18999/v1",
    kind: "generator",
    model: "fixture",
    secret,
  });
  assert(!JSON.stringify(s).includes(secret));
  assert.equal(s.ready, true);
  await configure(kb, { generator: name });
  await status(200);
  // Simulate a missing migration without changing any code or data tables.
  const version = sql("SELECT max(version) FROM _sqlx_migrations");
  assert.match(version, /^\d+$/);
  try {
    sql("UPDATE _sqlx_migrations SET success=false WHERE version=" + version);
    await status(503);
  } finally {
    sql("UPDATE _sqlx_migrations SET success=true WHERE version=" + version);
  }
  await status(200);
});
await launch(randomBytes(32).toString("hex"), async () => {
  await status(503);
  const s = await system();
  assert.equal(s.keyConfigured, true);
  assert.equal(s.ready, false);
  assert.equal(s.unreadable, 1);
  assert.equal(s.items.find((c) => c.name === name).readable, false);
  assert(!JSON.stringify(s).includes(secret));
  const libraries = await api("list_knowledge_bases");
  const l = libraries.results.find((l) => l.id === kb);
  assert.equal(l.generator, name);
  assert(!libraries.models.some((m) => m.name === name));
  // A policy-only update must preserve an unavailable binding and its pin.
  await api("configure", {
    kb,
    expected: l.settings_revision,
    policy: "review",
    request_id: crypto.randomUUID(),
    generator: l.generator,
    generator_target: l.generator_target,
    dependencies: l.dependencies,
  });
  assert.equal((await current(kb)).generator, name);
});
await launch(key, async () => {
  await status(200);
  const s = await system();
  assert(s.ready && s.unreadable === 0);
  assert(
    (await api("list_knowledge_bases")).models.some((m) => m.name === name),
  );
  assert.equal((await current(kb)).generator, name);
});
console.log(
  "Liveness, migration state, wrong settings key, retained bindings, no exposed credentials and recovery passed",
);
