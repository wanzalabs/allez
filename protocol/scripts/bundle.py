#!/usr/bin/env python3
"""Merge protocol/schema/v0/*.schema.json into one self-contained bundle.

Every source file keeps its types under `definitions`. Cross-file refs look like
`common.schema.json#/definitions/Id`; in the bundle they become `#/definitions/Id`.
Definition names must be unique across files (checked here).

Usage: python3 protocol/scripts/bundle.py  ->  protocol/dist/v0/protocol.bundle.json
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "schema" / "v0"
OUT = ROOT / "dist" / "v0" / "protocol.bundle.json"
REF = re.compile(r"^(?:([a-z_]+\.schema\.json))?#/definitions/([A-Za-z0-9]+)$")


def rewrite(node, src_name, errors):
    if isinstance(node, dict):
        out = {}
        for key, value in node.items():
            if key == "$ref":
                match = REF.match(value)
                if not match:
                    errors.append(f"{src_name}: unsupported $ref {value!r}")
                    out[key] = value
                else:
                    out[key] = f"#/definitions/{match.group(2)}"
            else:
                out[key] = rewrite(value, src_name, errors)
        return out
    if isinstance(node, list):
        return [rewrite(item, src_name, errors) for item in node]
    return node


def build():
    definitions, owner, errors = {}, {}, []
    files = sorted(SRC.glob("*.schema.json"))
    if not files:
        sys.exit(f"no schema files in {SRC}")
    for path in files:
        doc = json.loads(path.read_text())
        for name, schema in doc.get("definitions", {}).items():
            if name in definitions:
                errors.append(f"duplicate definition {name!r} in {path.name} and {owner[name]}")
                continue
            owner[name] = path.name
            definitions[name] = rewrite(schema, path.name, errors)
    if errors:
        sys.exit("bundle failed:\n  " + "\n  ".join(errors))
    bundle = {
        "$schema": "http://json-schema.org/draft-07/schema#",
        "$id": "https://github.com/wanzalabs/allez/schema/v0/protocol.bundle.json",
        "title": "Allez protocol v0 (bundled; generated, do not edit)",
        "definitions": dict(sorted(definitions.items())),
    }
    return bundle, owner


def main():
    bundle, owner = build()
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(bundle, indent=2) + "\n")
    files = len(set(owner.values()))
    print(f"bundled {len(bundle['definitions'])} definitions from {files} files -> {OUT.relative_to(ROOT.parent)}")


if __name__ == "__main__":
    main()
