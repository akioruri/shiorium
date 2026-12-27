// Exercise failure handling and privacy using only a local OpenAI-style mock.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { randomUUID } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import {
  api,
  library,
  current,
  write,
  configure,
  settings,
  system,
  wait,
} from "./personal-test-client.mjs";

let hold,
  bad = true;
const requests = [];
const mock = createServer(async (req, res) => {
  let data = "";
  for await (const chunk of req) data += chunk;
  const parsed = JSON.parse(data);
  const input = parsed.input?.[0] ?? parsed.messages.at(-1).content;
  requests.push(input);
  const fail = (status) =>
    res.writeHead(status).end("private provider message");
  if (input === "BadSlice" && bad) return fail(400);
  if (
    input === "TemporarySlice" &&
    requests.filter((x) => x === input).length === 1
  )
    return fail(503);
  if (input === "QueryFailure") return fail(500);
  if (hold?.test(input)) {
    hold.count++;
    await hold.pending;
  }
  if (req.headers.authorization === "Bearer rejected-fixture") return fail(401);
  res.writeHead(200, { "content-type": "application/json" }).end(
    JSON.stringify(
      parsed.input
        ? {
            data: [{ index: 0, embedding: [1, 0, 0] }],
            usage: { total_tokens: 1 },
          }
        : { choices: [{ message: { content: "已按裁定整理的模拟答案" } }] },
    ),
  );
});
function gate(test) {
  let release;
  const pending = new Promise((r) => (release = r));
  hold = { test, count: 0, pending, release };
  return hold;
}
const doc = (kb, title, body) =>
  write("create_document", { kb, title, body, tags: [], tag_mode: "manual" });
const config = (kb, opts) => configure(kb, { policy: "review", ...opts });
const failures = async (kb) =>
  (await system()).embeddingFailures.filter((row) => row.kb === kb);
const search = (kb, query) => api("search", { kb, query, kind: "document" });
const idle = async (kb) => {
  const start = performance.now();
  await api("catalog", { kb });
  const elapsed = Math.round(performance.now() - start);
  assert(
    elapsed < 1500,
    "unrelated catalog was blocked for " + elapsed + " ms",
  );
  return elapsed;
};
await new Promise((resolve, reject) =>
  mock.once("error", reject).listen(18999, "127.0.0.1", resolve),
);
try {
  const kb = await library("设置比较");
  const initial = await settings(kb);
  const writes = await Promise.allSettled(
    ["review", "auto"].map((policy) =>
      write("configure", { ...initial, policy }),
    ),
  );
  assert.equal(writes.filter((r) => r.status === "fulfilled").length, 1);
  assert.match(
    writes.find((r) => r.status === "rejected").reason.message,
    /设置已更改/,
  );
  const setup = await settings(kb, { generator: "fake" });
  await assert.rejects(
    write("configure", { ...setup, consent: false }),
    /确认/,
  );
  await assert.rejects(
    write("configure", { ...setup, expected: undefined }),
    /设置已更改/,
  );
  await assert.rejects(
    write("configure", {
      ...setup,
      generator_target: [
        "generator",
        "http://127.0.0.1:18999/v2",
        "test",
        null,
      ],
    }),
    /连接已更改/,
  );
  const saved = {
    kind: "generator",
    name: "更换端点" + randomUUID(),
    model: "test",
    endpoint: "http://127.0.0.1:18999/v1",
    secret: "local-only",
  };
  const save = async (args) =>
    (await system("save", args)).items.find((c) => c.name === saved.name);
  const first = await save(saved);
  const confirmed = await settings(kb, { generator: saved.name });
  await system("remove", first);
  const second = await save({
    ...saved,
    endpoint: "http://127.0.0.1:18999/v2",
  });
  await assert.rejects(write("configure", confirmed), /连接已更改/);
  await system("remove", second);
  assert.equal((await current(kb)).generator, null);
  console.log(
    "Version compare-and-set, missing consent and alias reuse rejected",
  );
  await config(kb, { embedder: "vec" });
  const failed = await doc(kb, "拒绝.txt", "BadSlice");
  const error = await wait(async () =>
    (await failures(kb)).find((r) => r.version === failed.version),
  );
  assert.equal(error.attempts, 1);
  assert.equal(error.category, "input");
  assert.equal(error.next_attempt, null);
  assert(!JSON.stringify(error).includes("private provider message"));
  await doc(kb, "正常.txt", "GoodSlice");
  await wait(() => requests.includes("GoodSlice"));
  assert.equal(requests.filter((x) => x === "BadSlice").length, 1);
  const changed = await current(kb);
  bad = false;
  await system("retry_embedding", {
    ...error,
    settings_revision: changed.settings_revision,
  });
  await wait(() => requests.filter((x) => x === "BadSlice").length === 2);
  await wait(
    async () => (await search(kb, "UnrelatedQuery")).results.length === 2,
  );
  const temporary = await doc(kb, "暂时错误.txt", "TemporarySlice");
  const pending = await wait(async () =>
    (await failures(kb)).find((r) => r.version === temporary.version),
  );
  assert.equal(pending.category, "temporary");
  assert(pending.next_attempt);
  const degraded = await search(kb, "QueryFailure");
  assert.equal(degraded.warning, "embedding_unavailable");
  assert.equal(degraded.search_mode, "keyword");
  assert(!requests.includes("StaleClient"));
  const stale = await api("search", {
    kb,
    query: "StaleClient",
    settings_revision: randomUUID(),
  });
  assert.equal(stale.warning, "settings_changed");
  assert(!requests.includes("StaleClient"));
  await wait(
    () => requests.filter((x) => x === "TemporarySlice").length === 2,
    24000,
  );
  assert.equal((await failures(kb)).length, 0);
  console.log(
    "400 isolated, healthy passage progressed, manual retry, automatic 503 retry, degraded and stale searches passed",
  );
  const slow = gate((input) => input.startsWith("DelayedQuery"));
  const queries = Promise.all(
    Array.from({ length: 5 }, (_, i) => search(kb, "DelayedQuery" + i)),
  );
  await wait(() => slow.count === 5, 8000);
  const elapsed = await idle(kb);
  await configure(kb, { embedder: null });
  slow.release();
  for (const response of await queries) {
    assert.equal(response.warning, "settings_changed");
    assert.equal(response.search_mode, "keyword");
    assert.equal(response.results.length, 0);
  }
  console.log(
    "5 blocked vector calls, unrelated catalog " +
      elapsed +
      " ms. Stale vectors discarded",
  );
  // The destination and profile remain the same across a credential change.
  const rotation = await library("向量密钥更换");
  const alias = "独立向量" + randomUUID();
  const service = {
    name: alias,
    kind: "embedder",
    model: "vec",
    dimensions: 3,
    endpoint: "http://127.0.0.1:18999/v1",
  };
  async function rotate(secret, revision) {
    const out = await system("save", { ...service, secret, revision });
    return out.items.find((c) => c.name === alias);
  }
  let savedKey = await rotate("rejected-fixture");
  await config(rotation, { embedder: alias });
  await doc(rotation, "暂停.txt", "AuthorizationFailure");
  const paused = await wait(async () => (await failures(rotation))[0]);
  assert.equal(paused.category, "authorization");
  assert.equal(paused.next_attempt, null);
  await doc(rotation, "等待中.txt", "WaitingForKey");
  await delay(2250);
  assert(!requests.includes("WaitingForKey"));
  savedKey = await rotate("working-fixture", savedKey.revision);
  await wait(
    () =>
      requests.includes("WaitingForKey") &&
      requests.filter((x) => x === "AuthorizationFailure").length === 2,
  );
  await wait(
    async () => (await search(rotation, "UnrelatedQuery")).results.length === 2,
  );
  savedKey = await rotate("rejected-fixture", savedKey.revision);
  const late = gate((input) => input === "LateAuthorization");
  await doc(rotation, "更换中.txt", "LateAuthorization");
  await wait(() => late.count === 1);
  savedKey = await rotate("working-fixture", savedKey.revision);
  late.release();
  await wait(() => late.count === 2);
  await wait(
    async () => (await search(rotation, "UnrelatedQuery")).results.length === 3,
  );
  assert.equal((await failures(rotation)).length, 0);
  savedKey = await rotate("rejected-fixture", savedKey.revision);
  await doc(rotation, "切换服务.txt", "SwitchedAlias");
  await wait(async () =>
    (await failures(rotation)).some((r) => r.category === "authorization"),
  );
  await config(rotation, { embedder: "vec" });
  await wait(
    async () => (await search(rotation, "UnrelatedQuery")).results.length === 4,
  );
  assert.equal(requests.filter((x) => x === "SwitchedAlias").length, 2);
  await config(rotation, { embedder: null });
  await system("remove", savedKey);
  console.log(
    "401 paused, key rotation, delayed 401 and same-profile alias recovery passed",
  );
  const gen = await library("模型裁定");
  await config(gen, { generator: "fake" });
  const a = await doc(gen, "第一份", "甲来源 22 天");
  const b = await doc(gen, "第二份", "乙来源 33 天");
  const dispute = await write("report_conflict", {
    kb: gen,
    expected: a.version,
    version: b.version,
    reason: "不同工期",
  });
  const analysis = gate((input) => input.includes("不同工期"));
  const advice = api("advice", {
    id: dispute.id,
    settings_revision: (await current(gen)).settings_revision,
  });
  await wait(() => analysis.count === 1);
  await idle(gen);
  await write("resolve_conflict", {
    kb: gen,
    id: dispute.id,
    decision: "采用甲来源，按首批通知执行",
  });
  analysis.release();
  await assert.rejects(advice, /已改变/);
  const model = gate((input) => input.includes("综合工期"));
  const { task } = await write("synthesize", {
    kb: gen,
    title: "综合工期",
    sources: [a.version, b.version],
  });
  await wait(() => model.count === 1);
  const prompt = requests.find((input) => input.includes("综合工期"));
  assert(prompt.includes("采用甲来源，按首批通知执行"));
  assert(prompt.includes(a.version) && prompt.includes(b.version));
  await idle(gen);
  await write("update_document", {
    id: b.id,
    expected: b.version,
    title: "第二份",
    body: "已换版",
  });
  model.release();
  await delay(550);
  assert(
    !(await api("tasks", { kb: gen, include_queued: true })).results.some(
      (r) => r.id === task,
    ),
  );
  assert.equal(
    (await api("catalog", { kb: gen, kind: "wiki" })).results.length,
    0,
  );
  await config(gen, { generator: null });
  console.log(
    "Advice revalidation, scoped decisions in prompts and stale Wiki publication checks passed",
  );
} finally {
  hold?.release();
  mock.closeAllConnections();
  mock.close();
}
