# Source from the repository root. User-configured runtimes always take priority.
runtime="$HOME/.cache/codex-runtimes/codex-primary-runtime/dependencies"
if [ -z "${SHIORIUM_PYTHON:-}" ]; then
  if [ -x "$PWD/.venv/bin/python3" ]; then
    export SHIORIUM_PYTHON="$PWD/.venv/bin/python3"
  elif [ -x "$runtime/python/bin/python3" ]; then
    export SHIORIUM_PYTHON="$runtime/python/bin/python3"
  fi
fi
if [ -z "${SHIORIUM_SOFFICE:-}" ] && ! command -v soffice >/dev/null; then
  for bin in /Applications/LibreOffice.app/Contents/MacOS/soffice "$runtime/bin/override/soffice"; do
    if [ -x "$bin" ]; then export SHIORIUM_SOFFICE="$bin"; break; fi
  done
fi
export SHIORIUM_OCR_DIR="${SHIORIUM_OCR_DIR:-$PWD/data/ocr}"
