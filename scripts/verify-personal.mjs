// Run only against a disposable personal database initialized with subject "owner".
import assert from "node:assert/strict";
import {randomUUID} from "node:crypto";
import {origin,token} from "./personal-test-client.mjs";
async function call(op, v = {}, mcp = false, auth = token()) {
  const body = mcp
    ? {
        jsonrpc: "2.0",
        id: 1,
        method: "tools/call",
        params: { name: op, arguments: v },
      }
    : v;
  const r = await fetch(origin + (mcp ? "/mcp" : "/api/" + op), {
    method: "POST",
    headers: {
      authorization: "Bearer " + auth,
      accept: "application/json, text/event-stream",
      "content-type": "application/json",
    },
    body: JSON.stringify(body),
  });
  const raw = await r.text();
  if (!r.ok) throw Error(op + " " + r.status + " " + raw);
  const obj = JSON.parse(raw);
  if (!mcp) return obj;
  if (obj.error || obj.result.isError) throw Error(op + " " + raw);
  return obj.result.structuredContent;
}
async function wait(fn) {
  for (let i = 0; i < 30; i++) {
    const r = await fn();
    if (r) return r;
    await new Promise((r) => setTimeout(r, 500));
  }
  throw Error("timeout");
}
async function write(op, v, mcp = false) {
  if (op === "configure") {
    const { results, models } = await call("list_knowledge_bases");
    const target = (name) => models.find((m) => m.name === name)?.target;
    v = {
      expected: results.find((l) => l.id === v.kb)?.settings_revision,
      generator_target: target(v.generator),
      embedder_target: target(v.embedder),
      consent: true,
      ...v,
    };
  }
  return call(op, { request_id: randomUUID(), ...v }, mcp);
}
await assert.rejects(call("search", { query: "x" }, false, "bad"), /401/);
await assert.rejects(
  call("search", { query: "x" }, false, token("knowledge:read", "other")),
  /403/,
);
const kb = (await write("create_library", { title: "Test " + randomUUID() }))
  .kb;
assert(
  (await call("list_knowledge_bases", {}, true)).results.some(
    (x) => x.id === kb,
  ),
);
// Assert the public tool catalogue, not only direct calls to the handlers.
const discover = await fetch(origin + "/mcp", {
  method: "POST",
  headers: {
    authorization: "Bearer " + token(),
    accept: "application/json, text/event-stream",
    "content-type": "application/json",
  },
  body: JSON.stringify({
    jsonrpc: "2.0",
    id: 2,
    method: "tools/list",
    params: {},
  }),
});
assert.equal(discover.status, 200);
const tools = (await discover.json()).result.tools;
const schema = (name) => tools.find((t) => t.name === name).inputSchema;
assert.deepEqual(
  tools.map((t) => t.name).sort(),
  [
    "list_knowledge_bases",
    "list_topics",
    "search",
    "fetch",
    "list_versions",
    "create_document",
    "update_document",
    "create_page",
    "update_page",
    "list_trash",
    "delete_item",
    "restore_version",
    "list_conflicts",
    "report_conflict",
    "resolve_conflict",
  ].sort(),
);
assert.deepEqual(schema("list_topics").required, []);
assert.deepEqual(schema("search").properties.kind.enum, ["document", "wiki"]);
assert.equal(schema("search").properties.tag.type, "string");
for (const name of ["create_document", "update_document"]) {
  assert.deepEqual(schema(name).properties.tag_mode.enum, ["auto", "manual"]);
  assert(schema(name).required.includes("request_id"));
}
for (const t of tools)
  for (const def of Object.values(t.inputSchema.properties))
    assert(def?.type, t.name);
console.log("MCP discovery, schemas and tool list passed");
const readonly = token("knowledge:read");
const access = await call("list_knowledge_bases", {}, true, readonly);
assert.equal(access.write, false);
for (const name of ["manage", "edit", "delete", "upload"])
  assert.equal(access.results[0][name], false);
await assert.rejects(
  call("advice", { id: randomUUID() }, false, readonly),
  /knowledge:write/,
);
const v = {
  kb,
  title: "同名.md",
  body: "采购审批 80000",
  tags: ["采购"],
  request_id: randomUUID(),
};
await assert.rejects(
  call("create_document", v, false, token("knowledge:read")),
  /knowledge:write/,
);
const a = await call("create_document", v, true);
assert.deepEqual(await call("create_document", v, true), a);
const b = await write("create_document", { ...v, request_id: randomUUID() });
assert.notEqual(a.id, b.id);
assert.equal(b.duplicate, true);
assert.equal(
  (await call("search", { kb, query: "审批", kind: "document" }, true)).results
    .length,
  2,
);
const k2 = (await write("create_library", { title: "Project" })).kb;
const page = { title: "Blue", kb: k2, body: "采购上限", sources: [a.version] };
await assert.rejects(write("create_page", page), /invalid/);
const config = { kb: k2, policy: "review", dependencies: [kb] };
await write("configure", config);
await assert.rejects(
  write("configure", { ...config, kb, dependencies: [k2] }),
  /cyclic/,
);
const p = await write("create_page", page, true);
assert.equal((await call("fetch", { id: p.id })).evidence[0].id, a.id);
await write("configure", { ...config, dependencies: [] });
await assert.rejects(call("fetch", { id: p.id }, true), /stale/);
const hidden = (await call("list_versions", { id: p.id }, true)).results[0];
assert.equal(hidden.available, false);
assert.equal(hidden.title, null);
await assert.rejects(
  call("version_text", { id: p.id, version: p.version }),
  /不可用/,
);
await write("configure", config);
// A library move to trash is reversible and invalidates its derived content.
const getLibrary = async () =>
  (await call("list_knowledge_bases")).results.find((l) => l.id === kb);
const library = await getLibrary();
assert.equal(library.documents, 2);
assert.equal(library.affected, 1);
assert.equal(
  (await call("catalog", { kb, kind: "document" })).results.length,
  2,
);
const wiki = async (kb) =>
  (await call("catalog", { kb, kind: "wiki" })).results;
const localPage = await wait(async () => (await wiki(kb))[0]);
assert.equal(localPage.title, "采购");
assert(
  (await call("fetch", { id: localPage.id })).text.includes("采购审批 80000"),
);
assert.deepEqual(localPage.tags, ["采购"]);
assert.equal((await wiki(kb)).length, 1);
const metadata = {
  kb,
  title: "新名称",
  description: "测试简介",
  expected: library.management_version,
};
await write("update_library", metadata);
assert.equal((await getLibrary()).description, metadata.description);
await assert.rejects(write("delete_library", metadata), /已更改/);
const deletion = { kb, expected: (await getLibrary()).management_version };
await assert.rejects(
  call(
    "delete_library",
    { ...deletion, request_id: randomUUID() },
    false,
    token("knowledge:read"),
  ),
  /knowledge:write/,
);
await write("delete_library", deletion);
assert.equal(await getLibrary(), undefined);
assert.equal(
  (await call("search", { kb, query: "采购" }, true)).results.length,
  0,
);
await assert.rejects(call("fetch", { id: p.id }, true), /stale/);
await assert.rejects(call("fetch", { id: a.id }), /stale/);
const removed = (await call("removed_libraries")).results.find(
  (l) => l.id === kb,
);
assert.equal(removed.count, 3);
await write("restore_library", { kb, expected: removed.management_version });
assert.equal((await call("fetch", { id: p.id }, true)).text, page.body);
assert.equal((await call("fetch", { id: a.id })).version, a.version);
const issue = await write(
  "report_conflict",
  { kb, expected: a.version, version: b.version, reason: "contradiction" },
  true,
);
const conflicts = (await call("list_conflicts", { kb })).results;
assert.equal(conflicts.length, 1);
assert.equal(conflicts[0].first.id, a.id);
assert.equal(conflicts[0].second.id, b.id);
await assert.rejects(
  write("report_conflict", {
    kb,
    expected: b.version,
    version: a.version,
    reason: "重复",
  }),
  /已有待裁定/,
);
await write(
  "resolve_conflict",
  { kb, id: issue.id, decision: "reviewed" },
  true,
);
await write("authority", { kb, id: b.id, expected: b.version, weight: 3 });
const ruling = await write(
  "report_conflict",
  { kb, expected: a.version, version: b.version, reason: "formal" },
  true,
);
assert.equal(ruling.winner, b.version);
await write("authority", { kb, id: b.id, expected: b.version, weight: 0 });
const outdated = await write("report_conflict", {
  kb,
  expected: a.version,
  version: b.version,
  reason: "待复核",
});
assert.equal(
  (await call("catalog", { kb })).results.find((x) => x.id === b.id).disputed,
  true,
);
const update = { id: a.id, expected: a.version, title: v.title, body: "更新" };
const next = await write("update_document", update, true);
for (const op of ["catalog", "search"]) {
  const item = (await call(op, { kb, query: "审批" })).results.find(
    (x) => x.id === b.id,
  );
  assert.equal(item.disputed, false);
}
assert.deepEqual((await call("list_conflicts", { kb })).results, []);
await assert.rejects(
  write("resolve_conflict", { kb, id: outdated.id, decision: "stale" }),
  /已变更/,
);
await assert.rejects(write("update_document", update), /conflict/);
await assert.rejects(call("fetch", { id: p.id }), /stale/);
assert.equal((await call("fetch", { id: b.id }, true)).text, v.body);
assert.equal((await call("list_versions", { id: a.id })).results.length, 2);
// Superseded citations are only editable while every source remains authorized.
const repairs = async (id) => (await call("repairs", { kb: k2, id })).results;
const stalePages = await repairs();
assert.equal(stalePages.length, 1);
assert.equal(
  (await call("list_knowledge_bases")).results.find((l) => l.id === k2).repairs,
  1,
);
assert.equal(stalePages[0].text, null);
assert.deepEqual(
  (await call("repairs", { kb: k2, id: p.id }, false, readonly)).results,
  [],
);
const candidate = (await repairs(p.id))[0];
assert.equal(
  (await call("version_text", { id: a.id, version: a.version })).text,
  v.body,
);
await assert.rejects(
  call("version_text", { id: p.id, version: p.version }),
  /不可用/,
);
await assert.rejects(
  call("version_text", { id: a.id, version: a.version }, true),
);
assert.equal(candidate.text, page.body);
assert.deepEqual(candidate.sources, [next.version]);
assert.equal(candidate.evidence[0].previous, a.version);
await write("configure", { ...config, dependencies: [] });
assert.deepEqual(await repairs(p.id), []);
await write("configure", config);
const fixed = await write("update_page", {
  id: p.id,
  expected: candidate.version,
  title: page.title,
  body: "核对后更新",
  sources: candidate.sources,
});
assert.deepEqual(await repairs(), []);
assert.equal(
  (await call("fetch", { id: fixed.id })).evidence[0].version,
  next.version,
);

await write("delete_item", { id: a.id, expected: next.version }, true);
await assert.rejects(call("fetch", { id: a.id }), /stale/);
await write(
  "restore_version",
  { id: a.id, expected: next.version, version: a.version },
  true,
);
assert.equal((await call("fetch", { id: a.id })).text, v.body);
console.log("personal Web / MCP assertions passed");
const tagLib = (await write("create_library", { title: "自动标签" })).kb;
const configTags = { kb: tagLib, policy: "auto", dependencies: [] };
await write("configure", configTags);
const uploaded = await fetch(
  origin +
    "/files?" +
    new URLSearchParams({
      kb: tagLib,
      name: "采购审批.md",
      request_id: randomUUID(),
    }),
  {
    method: "POST",
    headers: { authorization: "Bearer " + token() },
    body: "采购审批流程，采购合同审批。",
  },
);
assert.equal(uploaded.status, 200);
const article = await call("fetch", { id: (await uploaded.json()).id });
assert(article.tags.includes("采购"));
const pages = await wait(async () => {
  const rows = await wiki(tagLib);
  return rows.length === article.tags.length && rows;
});
assert.deepEqual(pages.map((x) => x.title).sort(), [...article.tags].sort());
const shared = pages.find((x) => x.title === "采购");
assert.equal(
  (await call("tag_page", { kb: tagLib, tag: "采购" })).id,
  shared.id,
);
assert.equal((await call("tag_page", { kb, tag: "采购" })).id, null);
const getShared = async () =>
  (await wiki(tagLib)).find((x) => x.id === shared.id);
const other = await write("create_document", {
  kb: tagLib,
  title: "第二份.md",
  body: "归档材料",
  tags: [" 采购 ", "采购", "ERP", "erp"],
});
assert.deepEqual((await call("fetch", { id: other.id })).tags, ["采购", "ERP"]);
await wait(
  async () =>
    (await getShared())?.version !== shared.version && (await getShared()),
);
const merged = await call("fetch", { id: shared.id });
assert.deepEqual(
  merged.sources.sort(),
  [article.version, other.version].sort(),
);
assert.equal((await wiki(tagLib)).filter((x) => x.title === "采购").length, 1);
const changed = await write("update_document", {
  id: other.id,
  expected: other.version,
  title: "归档",
  body: "调整",
  tags: ["ERP"],
});
await wait(getShared);
assert.deepEqual((await call("fetch", { id: shared.id })).sources, [
  article.version,
]);
await write("delete_item", { id: article.id, expected: article.version });
assert.equal(await getShared(), undefined);
const restored = await write("restore_version", {
  id: article.id,
  expected: article.version,
  version: article.version,
});
await wait(getShared);
assert.deepEqual((await call("fetch", { id: shared.id })).sources, [
  restored.version,
]);
await write("configure", { ...configTags, policy: "review", rebuild: true });
const taskFor = async (topic) =>
  (await call("tasks", { kb: tagLib })).results.find((x) => x.topic === topic);
const stale = await wait(() => taskFor("采购"));
await write("update_document", {
  id: other.id,
  expected: changed.version,
  title: "合同",
  body: "新合同",
  tags: ["采购"],
});
await assert.rejects(write("review", { kb: tagLib, id: stale.id }));
const fresh = await wait(() => taskFor("采购"));
assert.equal(fresh.refs.length, 2);
assert.equal(
  (await write("review", { kb: tagLib, id: fresh.id })).id,
  shared.id,
);
console.log(
  "upload, tag grouping, retag, delete, restore and stale review passed",
);
const demo = (await write("create_library", { title: "标签与审核" })).kb;
await write("configure", { kb: demo, policy: "review", dependencies: [] });
const original = {
  kb: demo,
  title: "采购指南.md",
  body: "测试 ERP 分类与审批",
};
const classified = await write(
  "create_document",
  { ...original, tags: ["ERP", "采购"] },
  true,
);
const untagged = await write(
  "create_document",
  { ...original, tag_mode: "manual", tags: [] },
  true,
);
const separate = await write(
  "create_document",
  { ...original, tags: ["ERP 操作"] },
  true,
);
const topicsFor = async () =>
  (await call("list_topics", { kb: demo }, true)).results;
const topics = await topicsFor();
assert.equal(topics.length, 4);
assert.equal(topics.find((t) => t.tag === "").documents, 1);
assert.equal(topics.find((t) => t.tag === "ERP").documents, 1);
assert.deepEqual(
  (await call("catalog", { kb: demo, tag: "" })).results.map((x) => x.id),
  [untagged.id],
);
assert.deepEqual(
  (
    await call(
      "search",
      { kb: demo, query: "审批", kind: "document", tag: " erp " },
      true,
    )
  ).results.map((x) => x.id),
  [classified.id],
);
assert.equal(
  (await call("search", { kb: demo, query: "", tag: "ERP 操作" }, true))
    .results[0].id,
  separate.id,
);
assert.equal((await call("fetch", { id: untagged.id })).automatic_tags, false);
const retag = await write(
  "update_document",
  {
    id: untagged.id,
    expected: untagged.version,
    title: "合同.md",
    body: "合同归档",
    tag_mode: "auto",
  },
  true,
);
const tagged = await call("fetch", { id: retag.id });
assert(tagged.automatic_tags && tagged.tags.includes("合同"));
assert(!(await topicsFor()).some((t) => t.tag === ""));
const taskByTitle = async (topic) =>
  (await call("tasks", { kb: demo })).results.find((t) => t.topic === topic);
const erp = await wait(() => taskByTitle("ERP"));
assert.deepEqual(
  (await call("tasks", { kb: demo }, false, readonly)).results,
  [],
);
assert.equal(erp.evidence[0].id, classified.id);
await assert.rejects(
  write("rebuild_topic", { kb: demo, tag: "erp" }),
  /已有任务/,
);
await assert.rejects(
  write("review", { kb: demo, id: erp.id, body: "   " }),
  /不能为空/,
);
const published = await write("review", {
  kb: demo,
  id: erp.id,
  body: "审核后发布的正文",
});
assert.equal(
  (await call("fetch", { id: published.id })).text,
  "审核后发布的正文",
);
assert.equal(
  (await topicsFor()).find((t) => t.tag === "ERP").page,
  published.id,
);
await write("rebuild_topic", { kb: demo, tag: "erp" });
const revised = await wait(() => taskByTitle("ERP"));
assert.equal(revised.human_edited, true);
assert.equal(revised.target, published.id);
await write("review", { kb: demo, id: revised.id, reject: true });
assert.equal(
  (await call("fetch", { id: published.id })).text,
  "审核后发布的正文",
);
await assert.rejects(
  write("rebuild_topic", { kb: demo, tag: "空标签" }),
  /没有可用原文/,
);
console.log(
  "Topic directory, exact filter, manual/automatic tags, source repair and edited approval passed",
);

// Multi-file labels are validated before processing and remain part of the retry identity.
const batch = (await write("create_library", { title: "Batch" })).kb;
const send = (name, request_id, tags, extra = {}) =>
  fetch(
    origin +
      "/files?" +
      new URLSearchParams({ kb: batch, name, request_id, ...extra }),
    {
      method: "POST",
      headers: {
        authorization: "Bearer " + token(),
        "X-Shiorium-Tags": Buffer.from(JSON.stringify(tags)).toString("base64"),
      },
      body: "批量归档 " + name,
    },
  );
const request = randomUUID(),
  labels = [" 标准 ", "ERP", "erp"];
const first = await (await send("一.md", request, labels)).json();
assert(first.id);
assert.deepEqual(await (await send("一.md", request, labels)).json(), first);
assert.equal((await send("一.md", request, ["其他"])).status, 400);
assert.equal(
  (
    await send("一.md", randomUUID(), labels, {
      id: first.id,
      expected: first.version,
    })
  ).status,
  400,
);
assert.equal((await send("二.md", randomUUID(), ["x".repeat(65)])).status, 400);
assert.equal((await send("二.md", randomUUID(), labels)).status, 200);
const manualDoc = await call("fetch", { id: first.id });
assert.deepEqual(manualDoc.tags, ["标准", "ERP"]);
assert.equal(manualDoc.automatic_tags, false);
assert.deepEqual(
  (await call("list_topics", { kb: batch })).results.map((x) => x.documents),
  [2, 2],
);
const lifecycle = (await write("create_library", { title: "回收站" })).kb;
const src = await write("create_document", {
  kb: lifecycle,
  title: "专题文档",
  body: "正文",
  tags: ["专题"],
});
const prior = await wait(async () => (await wiki(lifecycle))[0]);
const note = await write("create_document", {
  kb: lifecycle,
  title: "相关备忘",
  body: "备忘",
  links: [src.id],
  tag_mode: "manual",
});
await write("delete_item", { id: prior.id, expected: prior.version });
const inTrash = async () =>
  (await call("list_trash", { kb: lifecycle })).results.find(
    (x) => x.id === prior.id,
  );
assert.equal((await inTrash()).available, true);
await write("rebuild_topic", { kb: lifecycle, tag: "专题" });
const replacement = await wait(async () => (await wiki(lifecycle))[0]);
assert.notEqual(replacement.id, prior.id);
assert.equal((await inTrash()).blocked, "duplicate");
await assert.rejects(
  write("restore_version", {
    id: prior.id,
    expected: prior.version,
    version: prior.version,
  }),
  /无法恢复重复页面/,
);
await write("delete_item", { id: src.id, expected: src.version });
assert.deepEqual((await call("fetch", { id: note.id })).links, []);
assert.equal((await inTrash()).blocked, "sources");
const independent = await write(
  "update_document",
  {
    id: note.id,
    expected: note.version,
    title: "相关备忘",
    body: "无关联资料也能更新",
  },
  true,
);
await assert.rejects(
  write("update_document", {
    id: note.id,
    expected: independent.version,
    title: "错误关联",
    body: "测试",
    links: [src.id],
  }),
  /invalid link/,
);
await write("restore_version", {
  id: note.id,
  expected: independent.version,
  version: note.version,
});
assert.deepEqual((await call("fetch", { id: note.id })).links, []);
console.log(
  "Batch labels, access control, stale links, recovery and version-scoped disputes passed",
);
if (process.env.SHIORIUM_TEST_PAGING === "1") {
  const pages = (await write("create_library", { title: "分页" })).kb;
  const args = {
    kb: pages,
    kind: "document",
    tag: "",
    query: "Pagination",
    sort: "name",
  };
  const add = (i) =>
    write("create_document", {
      kb: pages,
      title: "sample" + String(i).padStart(3, "0"),
      body: "Pagination " + i,
      tag_mode: "manual",
    });
  for (let i = 0; i < 100; i++) await add(i);
  for (const op of ["catalog", "search"]) {
    const out = await call(op, args);
    assert.equal(out.results.length, 100);
    assert.equal(out.has_more, false);
  }
  await add(100);
  for (const op of ["catalog", "search"]) {
    const a = await call(op, args),
      b = await call(op, { ...args, offset: 100 });
    assert.equal(a.has_more, true);
    assert.equal(b.has_more, false);
    assert.equal(b.results.length, 1);
    assert.equal(
      new Set([...a.results, ...b.results].map((x) => x.id)).size,
      101,
    );
  }
  console.log("100 and 101 item catalogue and search pagination passed");
}
if (process.env.SHIORIUM_MOCK_MODELS === "1") {
  const { createServer } = await import("node:http");
  let release, held, mergedInput;
  const mock = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const prompt =
      JSON.parse(Buffer.concat(chunks)).messages?.[1].content || "";
    if (prompt.includes("模拟故障")) {
      res.statusCode = 503;
      res.end("test");
      return;
    }
    if (prompt.includes("并发测试")) {
      if (!held) {
        held = true;
        await new Promise((resolve) => {
          release = resolve;
          setTimeout(resolve, 5000).unref();
        });
      } else mergedInput = prompt;
    }
    res.setHeader("content-type", "application/json");
    res.end(
      JSON.stringify(
        req.url.endsWith("embeddings")
          ? {
              data: [{ index: 0, embedding: [1, 0, 0] }],
              usage: { total_tokens: 2 },
            }
          : { choices: [{ message: { content: "示例摘要" } }] },
      ),
    );
  });
  mock.listen(18999, "127.0.0.1");
  try {
    const lib = (await write("create_library", { title: "AI test" })).kb;
    const cfg = {
      kb: lib,
      dependencies: [],
      policy: "review",
      generator: "fake",
      embedder: "vec",
    };
    await write("configure", cfg);
    const doc = await write("create_document", {
      kb: lib,
      title: "测试.md",
      body: "模型联调",
      tags: ["模型"],
    });
    const task = await wait(
      async () => (await call("tasks", { kb: lib })).results[0],
    );
    assert.equal(task.state, "review");
    await wait(
      async () =>
        (await call("search", { kb: lib, query: "nothing" })).results.length ===
        1,
    );
    const draft = await write("review", { kb: lib, id: task.id });
    assert.equal((await call("fetch", { id: draft.id })).text, "示例摘要");
    await write("configure", { ...cfg, policy: "auto", embedder: null });
    await write("update_document", {
      id: doc.id,
      expected: doc.version,
      title: "测试.md",
      body: "新的原文",
    });
    await wait(async () =>
      (await call("search", { kb: lib, query: "" })).results.some(
        (x) => x.id === draft.id && x.version !== draft.version,
      ),
    );
    // A second upload while the first model request is pending must invalidate the first answer.
    const concurrent = {
      kb: lib,
      tags: ["并发测试"],
      title: "原文一",
      body: "来自第一份资料",
    };
    await write("create_document", concurrent);
    await wait(() => release);
    try {
      await write("create_document", {
        ...concurrent,
        title: "原文二",
        body: "来自第二份资料",
      });
    } finally {
      release();
    }
    const combined = await wait(async () =>
      (await wiki(lib)).find((x) => x.title === "并发测试"),
    );
    assert(
      mergedInput.includes("来自第一份资料") &&
        mergedInput.includes("来自第二份资料"),
    );
    assert.equal((await call("fetch", { id: combined.id })).sources.length, 2);
    assert.equal(
      (await call("list_versions", { id: combined.id })).results.length,
      1,
    );
    await assert.rejects(
      write("update_page", {
        id: combined.id,
        expected: combined.version,
        title: combined.title,
        body: "手动移除来源",
        sources: [],
      }),
      /来源由原文标签决定/,
    );
    const manual = await write("update_page", {
      id: combined.id,
      expected: combined.version,
      title: "人工维护的标题",
      tags: ["人工分类"],
      links: [doc.id],
      body: "人工修订",
    });
    await write("create_document", { ...concurrent, title: "原文三" });
    const pending = await wait(async () =>
      (await call("tasks", { kb: lib })).results.find(
        (t) => t.target === combined.id,
      ),
    );
    assert.equal(pending.baseline, manual.version);
    const progress = (
      await call("list_topics", { kb: lib }, true)
    ).results.find((t) => t.tag === "并发测试");
    assert.equal(progress.documents, 3);
    assert.equal(progress.published_documents, 2);
    assert.equal((await call("fetch", { id: manual.id })).topic_outdated, true);
    const compare = {
      id: combined.id,
      version: manual.version,
      task: pending.id,
    };
    assert.equal((await call("version_text", compare)).text, "人工修订");
    await assert.rejects(
      call("version_text", compare, false, readonly),
      /knowledge:write/,
    );
    await assert.rejects(
      call("version_text", { ...compare, task: randomUUID() }),
      /不可用/,
    );
    assert.equal((await call("fetch", { id: combined.id })).text, "人工修订");
    assert.equal(
      (await write("review", { kb: lib, id: pending.id })).id,
      combined.id,
    );
    assert.equal(
      (await wiki(lib)).filter((x) => x.title === "人工维护的标题").length,
      1,
    );
    await assert.rejects(call("version_text", compare), /不可用/);
    const curated = await call("fetch", { id: combined.id });
    assert.equal(curated.topic_outdated, false);
    assert.deepEqual(curated.tags, ["人工分类"]);
    assert(curated.links.includes(doc.id));
    assert.equal(curated.sources.length, 3);
    assert.equal(
      (await call("tag_page", { kb: lib, tag: "并发测试" })).id,
      combined.id,
    );
    await write("rebuild_topic", { kb: lib, tag: "并发测试" });
    const retained = await wait(async () =>
      (await call("tasks", { kb: lib })).results.find(
        (t) => t.target === combined.id,
      ),
    );
    assert.equal(retained.human_edited, true);
    await write("review", { kb: lib, id: retained.id, reject: true });
    await write("create_document", {
      kb: lib,
      title: "测试故障",
      tags: ["模拟故障"],
      body: "仍然能检索到我",
    });
    const failed = await wait(async () =>
      (await call("tasks", { kb: lib })).results.find(
        (t) => t.topic === "模拟故障" && t.state === "failed",
      ),
    );
    assert.equal(
      (await write("review", { kb: lib, id: failed.id, reject: true }))
        .rejected,
      failed.id,
    );
    assert(
      !(await call("tasks", { kb: lib })).results.some(
        (t) => t.id === failed.id,
      ),
    );
    assert.equal(
      (await call("list_topics", { kb: lib })).results.find(
        (t) => t.tag === "模拟故障",
      ).state,
      null,
    );
    const target = (await write("create_library", { title: "cross" })).kb;
    const refs = [(await call("fetch", { id: doc.id })).version];
    const selection = {
      ...cfg,
      kb: target,
      embedder: null,
      dependencies: [lib],
      policy: "auto",
    };
    await write("configure", selection);
    const extra = await write("create_document", {
      kb: target,
      title: "second",
      body: "second",
    });
    refs.push(extra.version);
    await write("synthesize", { kb: target, title: "topic", sources: refs });
    const cross = await wait(
      async () =>
        (await call("search", { kb: target, query: "topic" })).results[0],
    );
    assert.equal((await call("fetch", { id: cross.id })).evidence.length, 2);
    await write("update_document", {
      id: doc.id,
      expected: refs[0],
      title: "测试.md",
      body: "第三次更新",
    });
    await wait(async () =>
      (await call("search", { kb: target, query: "topic" })).results.some(
        (x) => x.id === cross.id && x.version !== cross.version,
      ),
    );
    await write("configure", { ...selection, dependencies: [] });
    await assert.rejects(call("fetch", { id: cross.id }), /stale/);
    await write("configure", { ...cfg, embedder: null, generator: null });
    console.log(
      "mock generation, review, vector retrieval, regeneration passed",
    );
  } finally {
    mock.close();
  }
}
if (process.env.SHIORIUM_VERIFY_FILES) {
  const { verifyFiles } = await import("./verify-files.mjs");
  await verifyFiles({
    origin,
    token,
    call,
    write,
    directory: process.env.SHIORIUM_VERIFY_FILES,
  });
}
