"""Local file worker. Input: source.<ext>. Output: text, manifest and passive pages."""
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import re
import xml.etree.ElementTree as ET
import zipfile

ROOT = Path.cwd()
SHEETS = {"xlsx", "xls", "ods"}
SLIDES = {"ppt", "pptx", "odp"}
IMAGES = {"jpg", "jpeg", "png", "webp"}
PAGES = []
EMPTY = []
MAX_TEMP = int(os.getenv("MAX_TEMP_BYTES", 1024**3))
MAX_ARCHIVE = int(os.getenv("MAX_ARCHIVE_BYTES", 512 * 1024**2))
MAX_TEXT = int(os.getenv("MAX_TEXT_BYTES", 32 * 1024**2))
MAX_PAGES = int(os.getenv("MAX_PAGES", 500))


def fail(message):
    Path("error.txt").write_text(message, encoding="utf-8")
    sys.exit(1)


def check_disk():
    used = 0
    for path in ROOT.rglob("*"):
        try:
            if not path.is_symlink() and path.is_file():
                used += path.stat().st_size
        except FileNotFoundError:
            continue  # An Office temporary file may have just been removed.
        if used > MAX_TEMP:
            fail("超出单次转换临时磁盘限额，请拆分文件")


def check_page():
    if len(PAGES) >= MAX_PAGES:
        fail("超出预览页数上限，请拆分文档")


def write_text(output, value):
    if output.tell() + len(value.encode("utf-8")) > MAX_TEXT:
        fail("超出解析文本大小限制，请拆分文件")
    output.write(value)


def check_archive(path):
    # Reject XML bombs and implausibly large expansion before running converters.
    if not zipfile.is_zipfile(path):
        fail("文件已加密、损坏或与扩展名不符")
    with zipfile.ZipFile(path) as archive:
        entries = archive.infolist()
        if len(entries) > 100000 or sum(e.file_size for e in entries) > MAX_ARCHIVE:
            fail("超出压缩包解压限额，请拆分文档")
        for entry in entries:
            if entry.flag_bits & 1:
                fail("请先移除文件密码")
            if entry.filename.lower().endswith((".xml", ".rels")):
                with archive.open(entry) as f:
                    if b"<!DOCTYPE" in f.read(65536).replace(b"\x00", b"").upper():
                        fail("不支持带外部实体声明的文件")


def convert(source, target):
    office = os.getenv("SHIORIUM_SOFFICE") or shutil.which("soffice") or shutil.which("libreoffice")
    if not office:
        fail("此格式需要在服务器上安装 LibreOffice")
    profile = ROOT / "profile"
    (profile / "user/fonts").mkdir(parents=True, exist_ok=True)
    heiti = Path("/System/Library/Fonts/STHeiti Light.ttc")
    if heiti.is_file():
        (profile / "user/fonts/heiti.ttc").symlink_to(heiti)
    (profile / "user/registrymodifications.xcu").write_text(
        '<oor:items xmlns:oor="http://openoffice.org/2001/registry">'
        '<item oor:path="/org.openoffice.Office.Common/Security/Scripting">'
        '<prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop>'
        '</item></oor:items>', encoding="utf-8")
    import time
    args = (
        [office, "-env:UserInstallation=" + profile.as_uri(), "--headless",
         "--norestore", "--nodefault", "--nologo", "--convert-to", target,
         "--outdir", str(ROOT), str(source)])
    deadline = time.monotonic() + 150
    with subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL) as result:
        try:
            while result.poll() is None:
                check_disk()
                if time.monotonic() >= deadline:
                    raise subprocess.TimeoutExpired(args, 150)
                time.sleep(0.15)
        finally:
            if result.poll() is None:
                result.kill()
    check_disk()
    converted = source.with_suffix("." + target)
    if result.returncode or not converted.is_file():
        fail("Office 转换失败，请检查文件格式、密码及 LibreOffice 安装")
    return converted


def clean(text):
    return str(text).replace("\x00", "").replace("\f", " ").replace("\r\n", "\n").strip()


def record(output, label, text):
    if PAGES:
        write_text(output, "\n\f\n")
    write_text(output, "【" + label + "】\n" + clean(text))
    output.flush()
    check_disk()
    PAGES.append(label)


def render(output, image, label, text=""):
    check_page()
    page = len(PAGES)
    image.thumbnail((1900, 1900))
    path = ROOT / str(page)
    image.convert("RGB").save(path, format="JPEG", quality=88, optimize=True)
    if not clean(text):
        EMPTY.append(page)
    record(output, label, text)


def document(path, output, slides):
    import pypdfium2 as pdfium
    with pdfium.PdfDocument(path) as doc:
        if len(doc) > MAX_PAGES:
            fail("超出预览页数上限，请拆分文档")
        for i in range(len(doc)):
            page = doc[i]
            width, height = page.get_size()
            if not all(math.isfinite(n) and n > 0 for n in (width, height)):
                fail("PDF 页面尺寸无效")
            layer = page.get_textpage()
            text = layer.get_text_bounded()
            bitmap = page.render(scale=min(4, 1900 / max(width, height)))
            render(output, bitmap.to_pil(), f"第 {i+1} 张幻灯片" if slides else f"第 {i+1} 页", text)
            bitmap.close()
            layer.close()
            page.close()


def sheets(path, output):
    from openpyxl import load_workbook
    book = load_workbook(path, read_only=True, data_only=False, keep_links=False)
    for sheet in book.worksheets:
        # Actual rows, not the (sometimes stale) dimension tag.
        sheet.reset_dimensions()
        rows = []
        name = clean(sheet.title)

        def flush():
            check_page()
            label = name
            if rows:
                label += f" · 第 {rows[0][0]}–{rows[-1][0]} 行"
            Path(str(len(PAGES))).write_text(json.dumps(rows, ensure_ascii=False), encoding="utf-8")
            record(output, label, "\n".join("\t".join(row) for _, row in rows))
            rows.clear()

        begin = len(PAGES)
        cells = 0
        for index, values in enumerate(sheet.iter_rows(values_only=True), 1):
            row = [clean(v) if v is not None else "" for v in values]
            while row and not row[-1]:
                row.pop()
            if not row:
                continue
            if rows and (len(rows) >= 100 or cells + len(row) > 10000):
                flush()
                cells = 0
            cells += len(row)
            rows.append([index, row])
        if rows or len(PAGES) == begin:
            flush()
    book.close()


def supplement(source):
    # Conversion can drop glyphs or introduce line breaks inside Chinese terms.
    # Read paragraphs directly as well, adding only missing text to the index.
    with zipfile.ZipFile(source) as archive:
        paths = [p for p in archive.namelist()
                 if p == "word/document.xml" or re.fullmatch(r"ppt/slides/slide\d+\.xml", p)]
        if not paths:
            return
        body = Path("body.txt")
        known = "".join(body.read_text(encoding="utf-8").split())
        added = set()
        with body.open("a", encoding="utf-8", newline="\n") as out:
            for path in sorted(paths, key=lambda p: (len(p), p)):
                with archive.open(path) as xml:
                    for _, node in ET.iterparse(xml):
                        if node.tag.endswith("}p"):
                            line = clean("".join(n.text or "" for n in node.iter() if n.tag.endswith("}t")))
                            node.clear()
                            key = "".join(line.split())
                            if key and key not in added and key not in known:
                                if not added:
                                    write_text(out, "\n\n【原文补充】")
                                added.add(key)
                                write_text(out, "\n" + line)


def main(ext):
    if os.name == "posix":
        import resource
        # Also constrain individual files created by the Office subprocess.
        soft, hard = resource.getrlimit(resource.RLIMIT_FSIZE)
        limit = MAX_TEMP if soft == resource.RLIM_INFINITY else min(soft, MAX_TEMP)
        resource.setrlimit(resource.RLIMIT_FSIZE, (limit, hard))
    check_disk()
    source = ROOT / ("source." + ext)
    if ext not in IMAGES | {"pdf", "doc", "xls", "ppt", "rtf"}:
        check_archive(source)
    if ext in {"doc", "xls", "ppt"}:
        with source.open("rb") as f:
            if f.read(8) != bytes.fromhex("D0CF11E0A1B11AE1"):
                fail("旧版 Office 文件格式无效，请另存为新版格式")
    with Path("body.txt").open("w", encoding="utf-8", newline="\n") as output:
        if ext in SHEETS:
            if ext != "xlsx":
                source = convert(source, "xlsx")
                check_archive(source)
            sheets(source, output)
        elif ext in IMAGES:
            from PIL import Image, ImageOps
            with Image.open(source, formats=["JPEG", "PNG", "WEBP"]) as image:
                render(output, ImageOps.exif_transpose(image), "图片")
        else:
            document(source if ext == "pdf" else convert(source, "pdf"), output, ext in SLIDES)
    if not PAGES:
        fail("没有可预览的页面")
    if ext in {"docx", "pptx"}:
        supplement(source)
    info = dict(format=ext, view="sheet" if ext in SHEETS else "page",
                pages=PAGES, ocr=[], blank=EMPTY)
    Path("info.json").write_text(json.dumps(info, ensure_ascii=False), encoding="utf-8")
    check_disk()


if __name__ == "__main__":
    try:
        main(sys.argv[1])
    except ImportError as e:
        fail("文件解析环境缺少组件 " + str(e.name))
    except subprocess.TimeoutExpired:
        fail("文档转换超时，请拆分后重试")
    except Exception:
        fail("无法解析，请检查文件是否损坏、加密或格式不符")
