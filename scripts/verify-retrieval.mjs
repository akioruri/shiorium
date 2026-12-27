import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import {
  api,
  mcp,
  library,
  current,
  write,
  configure,
  upload,
  wait,
} from "./personal-test-client.mjs";

const kb = await library("个人检索");
const other = await library("另一个库");
const names = ["planning-v1.md", "fields.md", "configuration.md"];
const docs = {};
for (const name of names) {
  docs[name] = await upload(kb, name, await readFile("fixtures/" + name));
}
const search = (query, args = {}) =>
  mcp("search", { kb, query, kind: "document", ...args });
const cases = JSON.parse(await readFile("fixtures/questions.json", "utf8"));
let first = 0,
  topFive = 0,
  located = 0;
for (const { query, document, section } of cases) {
  const { results, search_mode } = await search(query);
  assert.equal(search_mode, "keyword");
  const r = results[0];
  if (r?.title === document) first++;
  if (results.slice(0, 5).some((x) => x.title === document)) topFive++;
  assert.equal(r?.title, document, query);
  assert(r.excerpt, query);
  assert(r.passage.section.includes(section), query + " " + r.passage.section);
  const fetched = await mcp("fetch", {
    id: r.id,
    version: r.version,
    passage: r.passage.ordinal,
  });
  assert.equal(fetched.url, r.url);
  assert.equal(
    Buffer.from(fetched.text)
      .subarray(r.passage.byte_start, r.passage.byte_end)
      .toString(),
    fetched.passage.text,
  );
  assert(fetched.passage.text.includes(r.excerpt));
  located++;
}
console.log("Personal keyword search", {
  first,
  topFive,
  located,
  total: cases.length,
});
assert.equal(
  (await search("请问怎样启用审批通知呢？")).results[0]?.title,
  "configuration.md",
);
assert.equal(
  (await search("ITEM_CODE 的字段是什么")).results[0]?.title,
  "fields.md",
);
assert.equal((await search("如何申请火星船票")).results.length, 0);
assert.equal((await search("ITEM_CODE_BACKUP")).results.length, 0);
assert.equal((await search("ITEM_CODE", { kb: other })).results.length, 0);
const similar = await write("create_document", {
  kb,
  title: "相近字段.txt",
  body: "字段 ITEM_CODE_EXT 只能用于扩展系统。",
  tag_mode: "manual",
  tags: [],
});
assert(!(await search("ITEM_CODE")).results.some((r) => r.id === similar.id));
assert(
  (await search("item_code_ext")).results.some((r) => r.id === similar.id),
);
for (const q of ["%", "_", "\\", "' | & :", "采购", "审", "ITEM_CODE_EXT"]) {
  const results = (await search(q)).results;
  const literal = q.toLowerCase();
  for (const row of results) {
    const r = await api("fetch", { id: row.id });
    assert(
      r.text.toLowerCase().includes(literal) ||
        r.title.toLowerCase().includes(literal),
      q,
    );
  }
}
const marked = await write("create_document", {
  kb,
  title: "特殊字符.txt",
  body: "50% 反斜线\\ 和下划线_ 前后对照",
  tags: ["独立标签"],
});
for (const q of ["%", "_", "\\", "独立标签", "特殊字符"])
  assert(
    (await search(q)).results.some((r) => r.id === marked.id),
    q,
  );
const pinned = docs["configuration.md"];
await assert.rejects(
  mcp("fetch", { id: pinned.id, version: pinned.version, passage: 99999 }),
  /引用段落/,
);
await write("update_document", {
  id: pinned.id,
  expected: pinned.version,
  title: "configuration.md",
  body: "已取消该功能。",
});
assert.equal((await search("如何启用审批通知")).results.length, 0);
await assert.rejects(
  mcp("fetch", { id: pinned.id, version: pinned.version, passage: 0 }),
  /stale/,
);
const trash = await current(other);
await write("delete_library", {
  kb: other,
  expected: trash.management_version,
});
assert.equal((await search("ITEM_CODE", { kb: other })).results.length, 0);
console.log(
  "Question variations, exact identifiers, literal wildcards, no-answer, version and library isolation passed",
);

const dispute = await library("裁定跟踪");
await configure(dispute, { policy: "auto" });
const tag = "发布周期";
const create = (title, body) =>
  write("create_document", { kb: dispute, title, body, tags: [tag] });
const a = await create("正式规定.md", "发布周期为 30 天。");
const b = await create("补充说明.md", "发布周期为 60 天。");
await write("authority", {
  kb: dispute,
  id: a.id,
  expected: a.version,
  weight: 5,
});
const report = await write("report_conflict", {
  kb: dispute,
  expected: a.version,
  version: b.version,
  reason: "发布周期冲突",
});
assert.equal(report.winner, a.version);
const hit = await search(tag, { kb: dispute });
assert.equal(hit.results[0].id, a.id);
assert.equal(hit.results.length, 2);
assert(
  hit.results.every(
    (r) => r.decided && !r.disputed && r.conflicts[0].winner === a.version,
  ),
);
const wiki = async () => {
  const { id } = await api("tag_page", { kb: dispute, tag });
  return id && api("fetch", { id });
};
const existing = await wait(wiki);
assert(existing.decided);
await configure(dispute, { rebuild: true });
const page = await wait(async () => {
  const p = await wiki();
  return p && p.version !== existing.version && p;
});
assert.match(page.text, /裁定/);
assert(page.text.indexOf("30 天") < page.text.indexOf("60 天"));
assert.equal(page.conflicts[0].first_version, a.version);
await write("update_document", {
  id: b.id,
  expected: b.version,
  title: "补充说明.md",
  body: "发布周期现统一为 30 天。",
  tags: [tag],
});
assert(
  (await search(tag, { kb: dispute })).results.every(
    (r) => !r.decided && !r.disputed,
  ),
);
assert(!(await api("fetch", { id: a.id })).decided);
const next = await wait(wiki);
assert(!next.decided && !next.text.includes("按来源权威等级自动裁定"));
const c = await create("临时办法.md", "发布周期为 14 天。");
const d = await create("试用办法.md", "发布周期为 15 天。");
const manual = await write("report_conflict", {
  kb: dispute,
  expected: c.version,
  version: d.version,
  reason: "试用规则冲突",
});
assert.equal(manual.winner, null);
await write("resolve_conflict", {
  kb: dispute,
  id: manual.id,
  decision: "按实际生效日期核对",
});
const decision = (await api("fetch", { id: c.id })).conflicts.find(
  (r) => r.id === manual.id,
);
assert.equal(decision.decision, "按实际生效日期核对");
assert.equal(decision.winner, null);
console.log(
  "Decision order, Wiki evidence, manual rulings and retirement on new version passed",
);
