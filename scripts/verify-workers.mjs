// Two distinct application processes sharing just the disposable JWKS database.
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { wait } from "./personal-test-client.mjs";

export async function verifyWorkers({ bin, db, env, jwt }) {
  assert.equal(new URL(db).pathname, "/personal_jwks");
  const secondBind = "127.0.0.1:18788";
  const other = spawn(bin, ["personal"], {
    env: { ...env, SHIORIUM_BIND: secondBind },
    stdio: "ignore",
  });
  const calls = { ocr: 0, embedding: 0, wiki: 0 };
  let release;
  const held = new Promise((r) => (release = r));
  const service = createServer(async (req, res) => {
    req.resume();
    await once(req, "end");
    let data;
    if (req.url.endsWith("/ocr")) {
      calls.ocr++;
      data = { pages: [{ markdown: "SharedOcrResult" }] };
    } else if (req.url.endsWith("/embeddings")) {
      calls.embedding++;
      data = {
        data: [{ index: 0, embedding: [1, 0, 0] }],
        usage: { total_tokens: 1 },
      };
      await held;
    } else {
      calls.wiki++;
      data = { choices: [{ message: { content: "本地模拟整理结果" } }] };
      await held;
    }
    res
      .writeHead(200, { "Content-Type": "application/json" })
      .end(JSON.stringify(data));
  });
  const post = async (path, args, bind = env.SHIORIUM_BIND) => {
    const file = Buffer.isBuffer(args);
    const response = await fetch("http://" + bind + path, {
      method: "POST",
      headers: {
        Authorization: "Bearer " + jwt(),
        "Content-Type": file ? "application/octet-stream" : "application/json",
      },
      body: file ? args : JSON.stringify(args),
      signal: AbortSignal.timeout(65000),
    });
    const text = await response.text();
    assert.equal(response.status, 200, path + " " + text.slice(0, 120));
    return JSON.parse(text);
  };
  const write = (op, args) =>
    post("/api/" + op, { request_id: randomUUID(), ...args });
  const sql = (q) =>
    execFileSync("psql", ["-XqAt", "-v", "ON_ERROR_STOP=1", db, "-c", q], {
      encoding: "utf8",
    }).trim();
  let lock, uploads;
  try {
    await new Promise((resolve, reject) =>
      service.once("error", reject).listen(0, "127.0.0.1", resolve),
    );
    await wait(async () => {
      assert.equal(other.exitCode, null);
      return fetch("http://" + secondBind + "/readyz").then(
        (r) => r.ok,
        () => false,
      );
    });
    const endpoint = "http://127.0.0.1:" + service.address().port;
    const save = async (kind, options = {}) =>
      (
        await post("/system", {
          action: "save",
          kind,
          name: kind,
          secret: randomUUID(),
          endpoint,
          model: "fixture",
          ...options,
        })
      ).items.find((c) => c.name === kind);
    const ocr = await save("ocr", {
      auth: "bearer",
      engine: "mistral",
      endpoint: endpoint + "/ocr",
    });
    const libraries = () => post("/api/list_knowledge_bases", {});
    const { kb } = await write("create_library", { title: "双进程原件" });
    const current = async () =>
      (await libraries()).results.find((l) => l.id === kb);
    await write("configure_ocr", {
      kb,
      mode: "priority",
      service: ocr.name,
      service_revision: ocr.revision,
      consent: true,
      expected: (await current()).ocr_revision,
    });
    const file = await readFile(
      join(process.env.SHIORIUM_VERIFY_FILES, "扫描件.png"),
    );
    const path =
      "/files?" +
      new URLSearchParams({
        kb,
        request_id: randomUUID(),
        name: "共享.png",
        ocr_revision: (await current()).ocr_revision,
      });
    // Hold the final file write across a 25s renewal. A renewal must not
    // prevent the same future from committing the transaction it waits on.
    lock = spawn("psql", ["-XqAt", "-v", "ON_ERROR_STOP=1", db], {
      stdio: ["pipe", "pipe", "inherit"],
    });
    const locked = once(lock.stdout, "data", {
      signal: AbortSignal.timeout(8000),
    });
    lock.stdin.write(
      "BEGIN; LOCK TABLE file_blocks IN SHARE MODE; SELECT 1;\n",
    );
    await locked;
    uploads = Promise.all([post(path, file), post(path, file, secondBind)]);
    // Attach the rejection handler immediately while inspecting the lock.
    const result = uploads.then(() => {
      throw Error("Upload finished before lock release");
    });
    await Promise.race([
      result,
      wait(
        () =>
          sql(
            "SELECT count(*) FROM pg_locks WHERE relation='file_blocks'::regclass AND NOT granted",
          ) === "1",
      ),
    ]);
    await delay(26100);
    assert.equal(calls.ocr, 1);
    const unlock = once(lock, "exit");
    lock.stdin.end("ROLLBACK;\n");
    await unlock;
    const [first, repeated] = await uploads;
    assert.deepEqual(first, repeated);
    assert.equal(calls.ocr, 1);
    assert.equal(sql("SELECT count(*) FROM file_assets"), "1");
    assert.equal(sql("SELECT count(*) FROM upload_claims"), "0");
    assert.equal(
      (await post("/api/fetch", { id: first.id })).text.includes(
        "SharedOcrResult",
      ),
      true,
    );
    console.log(
      "Two servers, 26s stalled final file write, same receipt, one OCR call and one asset passed",
    );

    const dest = (await write("create_library", { title: "双进程模型" })).kb;
    await save("generator");
    await save("embedder", { dimensions: 3 });
    const { results, models } = await libraries();
    const config = {
      kb: dest,
      policy: "review",
      dependencies: [],
      consent: true,
      expected: results.find((l) => l.id === dest).settings_revision,
    };
    for (const kind of ["generator", "embedder"]) {
      config[kind] = kind;
      config[kind + "_target"] = models.find((m) => m.name === kind).target;
    }
    await write("configure", config);
    await write("create_document", {
      kb: dest,
      title: "双进程.txt",
      body: "只调用一次",
      tags: ["一次"],
      tag_mode: "manual",
    });
    await wait(() => calls.wiki > 0 && calls.embedding > 0);
    await delay(2400);
    assert.deepEqual(calls, { ocr: 1, embedding: 1, wiki: 1 });
    release();
    await wait(
      async () =>
        (await post("/api/tasks", { kb: dest })).results[0]?.state === "review",
    );
    await wait(
      () =>
        sql("SELECT count(*) FROM passages WHERE embedding IS NOT NULL") ===
        "1",
    );
    assert.deepEqual(calls, { ocr: 1, embedding: 1, wiki: 1 });
    console.log(
      "Two processes, one concurrent embedding and one Wiki generation, no duplicate calls passed",
    );
  } finally {
    release();
    if (lock?.exitCode === null) lock.stdin.end();
    await uploads?.catch(() => {});
    service.closeAllConnections();
    service.close();
    if (other.exitCode === null && other.signalCode === null) {
      other.kill("SIGINT");
      await once(other, "exit");
    }
  }
}
