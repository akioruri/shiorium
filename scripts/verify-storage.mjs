// Personal S3 mirroring, download and database fallback on a disposable owner.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import {
  api,
  library,
  origin,
  system,
  token,
  upload,
  wait,
} from "./personal-test-client.mjs";

const initial = await system();
assert.equal(
  initial.stats.assets,
  0,
  "Use an empty test instance for object mirroring",
);
assert(!initial.items.some((item) => item.kind === "s3"));
const objects = new Map();
let release,
  transfer,
  reads = 0;
const block = new Promise((done) => (release = done));
const mock = createServer(async (req, res) => {
  const key = new URL(req.url, "http://127.0.0.1").pathname;
  if (
    !key.startsWith("/test-bucket/shiorium/") ||
    !req.headers.authorization?.startsWith("AWS4-HMAC-SHA256 ")
  )
    return res.writeHead(403).end();
  const asset = key.includes("/originals/");
  if (req.method === "PUT") {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    if (asset) {
      transfer = key;
      await block;
    }
    objects.set(key, Buffer.concat(chunks));
    return res.writeHead(200, { ETag: '"test"' }).end();
  }
  if (req.method === "DELETE") {
    objects.delete(key);
    return res.writeHead(204).end();
  }
  if (asset && req.method === "GET") reads++;
  const object = objects.get(key);
  if (!object) return res.writeHead(404).end();
  res.writeHead(200, {
    "Content-Length": object.length,
    "Last-Modified": new Date().toUTCString(),
    ETag: '"test"',
  });
  res.end(req.method === "GET" ? object : null);
});
await new Promise((resolve, reject) =>
  mock.once("error", reject).listen(0, "127.0.0.1", resolve),
);
try {
  const kb = await library("原件同步");
  const source = await readFile(
    join(process.env.SHIORIUM_VERIFY_FILES, "扫描件.png"),
  );
  const item = await upload(kb, "扫描件.png", source);
  const service = {
    kind: "s3",
    endpoint: "http://127.0.0.1:" + mock.address().port,
    bucket: "test-bucket",
    region: "us-east-1",
    access: "fixture",
    secret: randomUUID(),
    enabled: true,
  };
  assert.equal((await system("test", service)).ok, true);
  assert.equal(objects.size, 0, "Test probe must clean up its object");
  const saved = await system("save", service);
  assert(!JSON.stringify(saved).includes(service.secret));
  const config = saved.items.find((x) => x.kind === "s3");
  await wait(() => transfer);
  assert.equal(
    (await api("catalog", { kb, kind: "document" })).results.length,
    1,
  );
  const download = async () => {
    const res = await fetch(origin + "/files/" + item.version + "/original", {
      headers: { Authorization: "Bearer " + token() },
    });
    assert.equal(res.status, 200);
    assert.deepEqual(Buffer.from(await res.arrayBuffer()), source);
  };
  await download();
  assert.equal(reads, 0);
  release();
  await wait(async () => (await system()).copied === 1);
  assert.deepEqual(objects.get(transfer), source);
  await download();
  assert.equal(reads, 1);
  objects.delete(transfer);
  await download();
  assert.equal(reads, 2);
  await system("remove", config);
  // The mirror and local downloads share the SQL statement cache. Exercise
  // all pool connections after the S3 configuration has been removed.
  for (let i = 0; i < 10; i++)
    await Promise.all(Array.from({ length: 5 }, download));
  assert.equal(reads, 2);
  console.log(
    "S3 fixture probe, in-flight access, mirror bytes, remote download, missing object and 50 PostgreSQL downloads passed",
  );
} finally {
  release();
  mock.closeAllConnections();
  mock.close();
}
