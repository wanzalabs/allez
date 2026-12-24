#!/usr/bin/env python3
"""Generate Dart (Flutter SDK), Rust (server) and TypeScript (web SDK) protocol types from the v0 schemas.

  python3 protocol/scripts/codegen.py

Writes:
  sdk/lib/src/protocol/generated/*.dart
  server/crates/protocol/src/generated/*.rs
  web/packages/client/src/protocol/generated/*.ts
Runs validate.py first; refuses to generate from invalid schemas.
"""
import json
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "gen"))

from bundle import ROOT, build  # noqa: E402
from dart import DartEmitter  # noqa: E402
from model import Model  # noqa: E402
from rust import RustEmitter  # noqa: E402
from ts import TsEmitter  # noqa: E402

REPO = ROOT.parent
TARGETS = {
    "dart": REPO / "sdk" / "lib" / "src" / "protocol" / "generated",
    "rust": REPO / "server" / "crates" / "protocol" / "src" / "generated",
    "ts": REPO / "web" / "packages" / "client" / "src" / "protocol" / "generated",
}


def write_all(directory, files):
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    for name, text in files.items():
        (directory / name).write_text(text)


def main():
    subprocess.run([sys.executable, str(HERE / "validate.py")], check=True)
    bundle, owner = build()
    registry = json.loads((ROOT / "schema" / "v0" / "registry.json").read_text())
    model = Model(bundle, owner)

    dart_files = DartEmitter(model).files(registry)
    write_all(TARGETS["dart"], dart_files)
    rust_files = RustEmitter(model).files(registry)
    write_all(TARGETS["rust"], rust_files)
    write_all(TARGETS["ts"], TsEmitter(model).files(registry))

    kinds = {}
    for d in model.decls.values():
        kinds[d.kind] = kinds.get(d.kind, 0) + 1
    summary = ", ".join(f"{n} {k}s" for k, n in sorted(kinds.items()))
    print(f"generated {summary}")
    for lang, directory in TARGETS.items():
        print(f"  {lang}: {len(list(directory.iterdir()))} files -> {directory.relative_to(REPO)}")


if __name__ == "__main__":
    main()
