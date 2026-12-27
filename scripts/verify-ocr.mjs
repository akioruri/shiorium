// Invoked on a disposable instance via verify-files. Only loopback receives synthetic pages.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";

export async function verifyOcr({
  origin,
  headers,
  call,
  write,
  directory,
  upload,
  checked,
  kb: localKb,
}) {
  const requests = [];
  let fail = false;
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const payload = JSON.parse(Buffer.concat(chunks));
    requests.push({ path: req.url, auth: req.headers.authorization, payload });
    if (fail) return res.writeHead(503).end();
    const result =
      req.url === "/v1/ocr"
        ? { pages: [{ markdown: "RemoteScanText" }] }
        : req.url === "/ocr"
          ? {
              result: {
                ocrResults: [{ prunedResult: { rec_texts: ["PaddleResult"] } }],
              },
            }
          : {
              result: {
                layoutParsingResults: [{ markdown: { text: "LayoutResult" } }],
              },
            };
    res
      .writeHead(200, { "Content-Type": "application/json" })
      .end(JSON.stringify(result));
  });
  await new Promise((resolve, reject) =>
    server.once("error", reject).listen(0, "127.0.0.1", resolve),
  );
  const post = async (path, body) =>
    checked(
      await fetch(origin + path, {
        method: "POST",
        headers: { ...headers(), "Content-Type": "application/json" },
        body: JSON.stringify(body),
      }),
    );
  const system = (args) => post("/system", args);
  const { kb } = await write("create_library", { title: "增强解析回归" });
  const policy = async (id = kb) =>
    (await call("list_knowledge_bases")).results.find((l) => l.id === id);
  const configs = [];
  try {
    const secret = randomUUID();
    for (const [engine, path, auth] of [
      ["mistral", "/v1/ocr", "bearer"],
      ["paddle", "/ocr", "none"],
      ["paddle_vl", "/layout-parsing", "token"],
    ]) {
      const config = {
        kind: "ocr",
        name: engine + randomUUID(),
        engine,
        auth,
        model: "ocr-test",
        secret: auth === "none" ? "" : secret,
        endpoint: "http://127.0.0.1:" + server.address().port + path,
      };
      await system({ ...config, action: "test" });
      const req = requests.at(-1);
      assert.equal(req.path, path);
      assert.equal(
        req.auth,
        auth === "none"
          ? undefined
          : (auth === "token" ? "token " : "Bearer ") + secret,
      );
      if (engine === "mistral") {
        assert.equal(req.payload.document.type, "image_url");
        assert.match(
          req.payload.document.image_url,
          /^data:image\/jpeg;base64,/,
        );
      } else {
        assert.equal(req.payload.fileType, 1);
        assert(req.payload.file.startsWith("/9j/"));
      }
      const snapshot = await system({ ...config, action: "save" });
      assert(!JSON.stringify(snapshot).includes(secret));
      configs.push(snapshot.items.find((s) => s.name === config.name));
    }
    requests.length = 0;
    const [mistral, paddle, vl] = configs;
    const old = (await policy()).ocr_revision;
    const args = {
      kb,
      mode: "priority",
      service: mistral.name,
      service_revision: mistral.revision,
      expected: old,
    };
    await assert.rejects(write("configure_ocr", args), /确认/);
    await assert.rejects(
      write("configure_ocr", {
        ...args,
        consent: true,
        service_revision: randomUUID(),
      }),
      /连接已变更/,
    );
    await write("configure_ocr", { ...args, consent: true });
    await assert.rejects(
      write("configure_ocr", { kb, mode: "native", expected: old }),
      /策略已变更/,
    );
    await assert.rejects(system({ ...mistral, action: "remove" }), /解除绑定/);
    assert.equal((await policy(localKb)).ocr_service, null);
    const pdf = await readFile(join(directory, "大文件.pdf"));
    await checked(await upload("独立.pdf", pdf));
    await assert.rejects(
      checked(await upload("过期.pdf", pdf, { kb, ocr_revision: old })),
      /策略已变更/,
    );
    assert.equal(requests.length, 0);
    const uploadArgs = {
      kb,
      request_id: randomUUID(),
      ocr_revision: (await policy()).ocr_revision,
    };
    const concurrent = await Promise.all(
      [0, 1].map(async () =>
        checked(await upload("增强.pdf", pdf, uploadArgs)),
      ),
    );
    let doc = concurrent[0];
    assert.deepEqual(concurrent[1], doc);
    await assert.rejects(
      checked(
        await upload(
          "增强.pdf",
          Buffer.concat([pdf, Buffer.from("different")]),
          uploadArgs,
        ),
      ),
      /request ID reused/,
    );
    assert.deepEqual(
      await checked(await upload("增强.pdf", pdf, uploadArgs)),
      doc,
    );
    assert.equal(requests.length, 1);
    const fetchDoc = () => call("fetch", { id: doc.id });
    assert.match((await fetchDoc()).text, /PdfNeedle[\s\S]+RemoteScanText/);
    const reparse = async (mode, svc) => {
      await write("configure_ocr", {
        kb,
        mode,
        expected: (await policy()).ocr_revision,
        service: svc?.name,
        service_revision: svc?.revision,
        consent: !!svc,
      });
      const previous = doc;
      const url = "/files/" + previous.version + "/reparse";
      const args = {
        request_id: randomUUID(),
        ocr_revision: (await policy()).ocr_revision,
      };
      const pair = await Promise.all([post(url, args), post(url, args)]);
      doc = pair[0];
      assert.deepEqual(pair[1], doc);
      assert.deepEqual(await post(url, args), doc);
      await assert.rejects(post(url, { ...args, ocr_revision: randomUUID() }));
      assert.equal(doc.id, previous.id);
      assert.notEqual(doc.version, previous.version);
      return fetchDoc();
    };
    assert.deepEqual((await reparse("force", paddle)).file.ocr, [0, 1]);
    assert.deepEqual(
      requests.map((r) => r.path),
      ["/v1/ocr", "/ocr", "/ocr"],
    );
    fail = true;
    const retry = await reparse("priority", vl);
    assert.match(retry.text, /Project Aurora/);
    assert.deepEqual(retry.file.fallback, [1]);
    assert.equal(requests.at(-1).path, "/layout-parsing");
    assert.deepEqual((await reparse("native")).file.ocr, []);
    assert.equal(requests.length, 4);
    for (const config of configs) await system({ ...config, action: "remove" });
    console.log(
      "OCR consent, isolation, retries, engine protocols, fallback and revisions passed",
    );
  } finally {
    server.close();
  }
}
