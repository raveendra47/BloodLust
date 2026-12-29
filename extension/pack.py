#!/usr/bin/env python3
"""Build store-ready Chromium and Firefox extension archives from extension/."""

from __future__ import annotations

import copy
import json
import sys
import zipfile
from pathlib import Path

EXT_DIR = Path(__file__).resolve().parent
EXCLUDED_DIRS = {"tests", "dist", "__pycache__"}
EXCLUDED_FILES = {"pack.py", ".DS_Store", "Thumbs.db"}


def manifest_for(base: dict, target: str) -> bytes:
    data = copy.deepcopy(base)
    background = data.get("background", {})
    if target == "chromium":
        data.pop("browser_specific_settings", None)
        background.pop("scripts", None)
    elif target == "firefox":
        data.pop("minimum_chrome_version", None)
        background.pop("service_worker", None)
    else:
        raise ValueError(f"unknown target: {target}")
    data["background"] = background
    return (json.dumps(data, indent="\t") + "\n").encode("utf-8")


def collect_files(root: Path) -> list[Path]:
    files: list[Path] = []
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(root)
        if any(part in EXCLUDED_DIRS for part in rel.parts[:-1]):
            continue
        if rel.name in EXCLUDED_FILES or rel.as_posix() == "manifest.json":
            continue
        files.append(path)
    return files


def build_zip(out_path: Path, base_manifest: dict, target: str, files: list[Path]) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        zf.writestr("manifest.json", manifest_for(base_manifest, target))
        for path in files:
            arcname = path.relative_to(EXT_DIR).as_posix()
            zf.write(path, arcname=arcname)


def main() -> int:
    out_dir = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else EXT_DIR / "dist"
    base_manifest = json.loads((EXT_DIR / "manifest.json").read_text(encoding="utf-8"))
    files = collect_files(EXT_DIR)

    chromium_zip = out_dir / "browser-extension-chromium.zip"
    firefox_zip = out_dir / "browser-extension-firefox.zip"

    build_zip(chromium_zip, base_manifest, "chromium", files)
    build_zip(firefox_zip, base_manifest, "firefox", files)

    print(f"Wrote {chromium_zip}")
    print(f"Wrote {firefox_zip}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())