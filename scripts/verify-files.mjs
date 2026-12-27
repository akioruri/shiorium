// Called only by verify-personal.mjs on a disposable instance.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
export async function verifyFiles({ origin, token, call, write, directory }) {
  const { kb } = await write("create_library", { title: "解析回归" });
  const headers = () => ({ Authorization: "Bearer " + token() });
  const upload = (name, body, args = {}, auth = headers()) =>
    fetch(
      origin +
        "/files?" +
        new URLSearchParams({ kb, name, request_id: randomUUID(), ...args }),
      { method: "POST", headers: auth, body },
    );
  const get = (version, suffix = "original", auth = headers()) =>
    fetch(origin + "/files/" + version + "/" + suffix, { headers: auth });
  const checked = async (res) => {
    if (!res.ok) throw Error(res.status + " " + (await res.text()));
    return res.json();
  };
  assert.equal((await upload("bad.pdf", "bad")).status, 400);
  assert.equal(
    (
      await upload(
        "test.txt",
        "x",
        {},
        { Authorization: "Bearer " + token("knowledge:read") },
      )
    ).status,
    403,
  );
  const examples = [
    ["研究纪要.docx", "需求文档"],
    ["项目预算.xlsx", "ExcelNeedle"],
    ["建设方案.pptx", "建设路线"],
    ["大文件.pdf", "PdfNeedle"],
    ["大文件.txt", "BigTextNeedle"],
  ];
  if (process.env.SHIORIUM_TEST_LEGACY)
    examples.push(
      ["研究纪要.doc", "WordNeedle"],
      ["项目预算.xls", "ExcelNeedle"],
      ["建设方案.ppt", "SlideNeedle"],
    );
  if (process.env.SHIORIUM_TEST_OCR) examples.push(["扫描件.png", "Aurora"]);
  for (const [name, q] of examples) {
    const bytes = await readFile(join(directory, name));
    const start = Date.now();
    const args = { request_id: randomUUID() };
    const file = await checked(await upload(name, bytes, args));
    const doc = await call("fetch", { id: file.id });
    console.log(
      name,
      bytes.length,
      Date.now() - start,
      "ms",
      doc.file?.pages.length,
      doc.file?.ocr,
    );
    assert(
      doc.text.includes(q),
      name + " missing " + q + " in " + doc.text.slice(0, 200),
    );
    const matches = (await call("search", { kb, query: q }, true)).results;
    assert(matches.some((r) => r.id === file.id && r.bytes === bytes.length));
    if (name.endsWith(".pdf"))
      assert.equal(matches.find((r) => r.id === file.id).passage.page, 1);
    if (name.endsWith(".txt")) {
      await write("update_document", {
        id: file.id,
        expected: file.version,
        title: name,
        body: doc.text + "\nRevisionMarker",
      });
      assert.equal(
        (await call("search", { kb, query: "RevisionMarker" })).results[0].id,
        file.id,
      );
      continue;
    }
    if (name.endsWith(".pdf") && process.env.SHIORIUM_TEST_OCR)
      assert(doc.text.includes("Aurora"));
    assert.equal((await get(file.version, "original", {})).status, 401);
    const original = await get(file.version);
    assert.deepEqual(Buffer.from(await original.arrayBuffer()), bytes);
    const page = await get(file.version, "pages/0");
    assert(page.ok);
    if (doc.file.view === "sheet") assert((await page.json()).length > 0);
    else assert.equal(page.headers.get("content-type"), "image/jpeg");
    if (!name.endsWith(".xlsx")) continue;
    assert.equal(
      (
        await upload("invalid.txt", "text", {
          id: file.id,
          expected: file.version,
        })
      ).status,
      400,
    );
    assert.deepEqual(await checked(await upload(name, bytes, args)), file);
    const batchHeaders = {
      ...headers(),
      "X-Shiorium-Tags": Buffer.from(
        JSON.stringify(["预算草案", "ERP"]),
      ).toString("base64"),
    };
    assert.equal((await upload(name, bytes, args, batchHeaders)).status, 400);
    const batchArgs = { request_id: randomUUID() };
    const labeled = await checked(
      await upload(name, bytes, batchArgs, batchHeaders),
    );
    assert.deepEqual((await call("fetch", { id: labeled.id })).tags, [
      "预算草案",
      "ERP",
    ]);
    assert.deepEqual(
      await checked(await upload(name, bytes, batchArgs, batchHeaders)),
      labeled,
    );
    assert.equal((await upload(name, bytes, batchArgs)).status, 400);
    const next = await write("update_document", {
      id: file.id,
      expected: file.version,
      title: name,
      body: "edited",
      tags: ["已校对"],
    });
    assert.equal((await get(file.version)).status, 404);
    assert.equal((await get(next.version)).status, 200);
    const updated = await checked(
      await upload(name, bytes, { id: file.id, expected: next.version }),
    );
    assert.equal(updated.id, file.id);
    assert.deepEqual((await call("fetch", { id: file.id })).tags, ["已校对"]);
    await write("delete_item", { id: file.id, expected: updated.version });
    assert.equal((await get(updated.version, "pages/0")).status, 404);
    const restored = await write("restore_version", {
      id: file.id,
      expected: updated.version,
      version: file.version,
    });
    assert.deepEqual(
      Buffer.from(await (await get(restored.version)).arrayBuffer()),
      bytes,
    );
  }
  assert.equal(
    (await call("search", { kb, query: "UnknownTerm NotHere" })).results.length,
    0,
  );
  if (process.env.SHIORIUM_TEST_OCR) {
    const hits = (
      await call("search", { kb, kind: "document", query: "Project Aurora" })
    ).results;
    assert.equal(hits.length, 2);
    assert(hits.every((r) => r.excerpt.includes("Aurora")));
    for (const hit of hits) {
      const page = hit.title.endsWith(".pdf") ? 2 : 1;
      assert.equal(hit.passage.page, page);
      const pinned = await call("fetch", {
        id: hit.id,
        version: hit.version,
        passage: hit.passage.ordinal,
      });
      assert.equal(pinned.passage.page, page);
      assert(pinned.passage.text.includes("Aurora"));
      assert.equal(
        Buffer.from(pinned.text)
          .subarray(hit.passage.byte_start, hit.passage.byte_end)
          .toString(),
        pinned.passage.text,
      );
    }
    const expected = join(directory, "ocr-zh.txt");
    if (existsSync(expected)) {
      const query = await readFile(expected, "utf8");
      // OCR checks count originals. A matching tag Wiki also appears in unfiltered search.
      const zh = (await call("search", { kb, kind: "document", query }))
        .results;
      assert.deepEqual(
        zh.map((r) => r.title).sort(),
        ["大文件.pdf", "扫描件.png"].sort(),
      );
      const all = (await call("search", { kb, query })).results;
      assert.deepEqual(
        all
          .filter((r) => r.kind === "document")
          .map((r) => r.id)
          .sort(),
        zh.map((r) => r.id).sort(),
      );
      const pages = all.filter((r) => r.kind === "wiki" && r.title === query);
      assert(pages.length <= 1);
      if (pages.length) {
        const page = await call("fetch", { id: pages[0].id });
        assert(page.tags.includes(query));
        assert(page.evidence.some((e) => zh.some((doc) => doc.id === e.id)));
      }
      assert.equal(zh.length, 2);
      assert(zh.every((r) => r.excerpt.includes(query)));
      console.log("Chinese OCR matches", zh.length);
    }
    if (process.env.SHIORIUM_MOCK_OCR) {
      const { verifyOcr } = await import("./verify-ocr.mjs");
      await verifyOcr({
        origin,
        headers,
        call,
        write,
        directory,
        upload,
        checked,
        kb,
      });
    }
  }
  console.log(
    "Original, preview, edit, search, permissions and history assertions passed",
  );
}
