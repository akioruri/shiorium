// Disposable instance with intentionally small budgets. See scripts/regression.sh.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { execFileSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import {
  api,
  write,
  upload,
  library,
  origin,
  token,
} from "./personal-test-client.mjs";
const MIB = 1024 * 1024;
const limits = (await (await fetch(origin + "/config")).json()).limits;
assert.equal(limits.editor, MIB);
assert.equal(limits.text, MIB);
assert.equal(limits.upload, 5 * MIB);
assert.equal(limits.pages, 1);
assert.equal(limits.archive, MIB);
assert.equal(limits.temp, 8 * MIB);
execFileSync(process.env.SHIORIUM_PYTHON || "python3", [
  "-c",
  `
import os, subprocess, sys, tempfile
from pathlib import Path
with tempfile.TemporaryDirectory() as work:
    Path(work, "source.pdf").write_bytes(bytes(2048))
    proc = subprocess.run([sys.executable, "-I", str(Path("scripts/extract_files.py").resolve()), "pdf"],
                          cwd=work, env={**os.environ, "MAX_TEMP_BYTES":"1024"})
    assert proc.returncode == 1
    assert "临时磁盘限额" in Path(work, "error.txt").read_text(encoding="utf-8")
`,
]);
const kb = await library("资源限额");
const body = "x".repeat(MIB + 1);
await assert.rejects(
  write("create_document", { kb, title: "编辑器", body }),
  /413/,
);
await assert.rejects(upload(kb, "正文.txt", body), /413/);
await assert.rejects(upload(kb, "过大.pdf", Buffer.alloc(5 * MIB + 1)), /413/);
const chunks = async function* () {
  for (let i = 0; i < 6; i++) yield Buffer.alloc(MIB);
};
const streamed = await fetch(
  origin +
    "/files?" +
    new URLSearchParams({ kb, name: "chunked.pdf", request_id: randomUUID() }),
  {
    method: "POST",
    headers: { Authorization: "Bearer " + token() },
    body: chunks(),
    duplex: "half",
  },
);
assert.equal(streamed.status, 413);
const archive = execFileSync(process.env.SHIORIUM_PYTHON || "python3", [
  "-c",
  'import sys,zipfile;z=zipfile.ZipFile(sys.stdout.buffer,"w",zipfile.ZIP_DEFLATED);z.writestr("data",bytes(2*1024*1024));z.close()',
]);
await assert.rejects(upload(kb, "压缩包.docx", archive), /413.+解压限额/);
const pdf = await readFile(
  join(process.env.SHIORIUM_VERIFY_FILES, "大文件.pdf"),
);
await assert.rejects(upload(kb, "多页.pdf", pdf), /413.+页数上限/);
assert.equal((await api("catalog", { kb })).results.length, 0);
await upload(kb, "正常.txt", "小文件仍可使用");
assert.equal(
  (await api("catalog", { kb, kind: "document" })).results.length,
  1,
);
console.log(
  "Budget checks passed for editor, source, streamed bytes, text, ZIP expansion, page count, temporary space and recovery",
);
