"""Install verified native libraries and model assets, without installing Python OCR."""
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import tempfile
from urllib.request import urlopen
import zipfile

ROOT = Path(os.getenv("SHIORIUM_OCR_DIR", Path(__file__).resolve().parents[1] / "data/ocr"))
# The native library packaged alongside the CPython bindings has a standalone C ABI.
ORT = {
    ("Darwin", "arm64"): "cad1c2b3f455c55678ab2a8caa51fb420c25e6e3cf10f4c23653cdabedc8de78",
    ("Linux", "x86_64"): "0d640eb9f3782689b55cfa715094474cd5662f2f137be6a6f847a594b6e9705c",
    ("Linux", "aarch64"): "1a5c5a544b22f90859c88617ecb30e161ee3349fcc73878854f43d77f00558b5",
    ("Windows", "amd64"): "535b29475ca42b593c45fbb2152fbf1cdf3f287315bf650e6a724a0a1d065cdb",
    ("Windows", "arm64"): "e6214096e14b7b52e3bee1903dc12dc7ca09cb65e26664668a4620cc5e6f9a90",
}
RAPID = "2ee479ab844a802aaffb22b8dd3ae05b5a5f73094578cfdd533c16bf8431a31d"
DICT = "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d"


def fetch(url):
    with urlopen(url, timeout=120) as response:
        return response.read()


def checked(data, expected):
    if hashlib.sha256(data).hexdigest() != expected:
        raise RuntimeError("OCR asset checksum mismatch")
    return data


def wheel(project, version, digest):
    metadata = json.loads(fetch(f"https://pypi.org/pypi/{project}/{version}/json"))
    url = next(f["url"] for f in metadata["urls"] if f["digests"]["sha256"] == digest)
    return zipfile.ZipFile(io.BytesIO(checked(fetch(url), digest)))


def install():
    files = {}
    if not os.getenv("SHIORIUM_ORT_LIB"):
        digest = ORT.get((platform.system(), platform.machine().lower()))
        if not digest:
            raise SystemExit("Provide an ONNX Runtime 1.24+ library via SHIORIUM_ORT_LIB")
        with wheel("onnxruntime", "1.24.4", digest) as z:
            lib = next(p for p in z.namelist() if p.startswith("onnxruntime/capi/") and
                       Path(p).name.startswith(("libonnxruntime.so.", "libonnxruntime.1.", "onnxruntime.dll")))
            name = {"Darwin":"libonnxruntime.dylib","Windows":"onnxruntime.dll","Linux":"libonnxruntime.so"}
            files[name[platform.system()]] = z.read(lib)
            files["LICENSE-onnxruntime"] = z.read("onnxruntime/LICENSE")
    with wheel("rapidocr", "3.10.1", RAPID) as z:
        for path in z.namelist():
            if path.endswith(".onnx"):
                files[Path(path).name] = z.read(path)
            elif "/licenses/" in path:
                files["RapidOCR-" + Path(path).name] = z.read(path)
    url = ("https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/master/"
           "paddle/PP-OCRv6/rec/PP-OCRv6_rec_small/ppocrv6_dict.txt")
    files["ppocrv6_dict.txt"] = checked(fetch(url), DICT)
    ROOT.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
        for name, data in files.items():
            path = Path(tmp) / name
            path.write_bytes(data)
            path.replace(ROOT / name)
    print("Installed RapidOCR assets in", ROOT)


if __name__ == "__main__":
    install()
