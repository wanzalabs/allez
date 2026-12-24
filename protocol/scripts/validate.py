#!/usr/bin/env python3
"""Zero-dependency checks for the v0 protocol schemas.

1. Builds the bundle (bundle.py) and checks every $ref resolves.
2. Rejects schema keywords outside the supported subset (catches typos such as
   "requried", and keeps the schemas codegen-friendly for typify/quicktype).
3. Checks registry.json names only existing definitions and has unique types.
4. Validates every example in protocol/examples/v0/*.json. Examples marked
   "expect": "invalid" must FAIL, which proves the validator catches errors.

Usage: python3 protocol/scripts/validate.py
"""
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from bundle import ROOT, build  # noqa: E402

KEYWORDS = {
    "$schema", "$id", "$ref", "title", "description", "definitions", "type", "properties", "required",
    "additionalProperties", "propertyNames", "minProperties", "enum", "const", "items", "minItems",
    "maxItems", "minLength", "maxLength", "pattern", "minimum", "maximum", "oneOf", "anyOf",
}
# Keys whose values are maps of name -> schema (their keys are names, not keywords).
SCHEMA_MAPS = {"properties", "definitions"}


class Validator:
    def __init__(self, bundle):
        self.defs = bundle["definitions"]

    def resolve(self, ref):
        return self.defs[ref.split("/")[-1]]

    def errors(self, schema, value, path="$"):
        errs = []
        if "$ref" in schema:
            errs += self.errors(self.resolve(schema["$ref"]), value, path)
        if "const" in schema and value != schema["const"]:
            errs.append(f"{path}: expected const {schema['const']!r}")
        if "enum" in schema and value not in schema["enum"]:
            errs.append(f"{path}: {value!r} not in {schema['enum']}")
        if "type" in schema and not self.type_ok(schema["type"], value):
            return errs + [f"{path}: expected {schema['type']}, got {type(value).__name__}"]
        if isinstance(value, str):
            if len(value) < schema.get("minLength", 0):
                errs.append(f"{path}: shorter than {schema['minLength']}")
            if "maxLength" in schema and len(value) > schema["maxLength"]:
                errs.append(f"{path}: longer than {schema['maxLength']}")
            if "pattern" in schema and not re.search(schema["pattern"], value):
                errs.append(f"{path}: {value!r} does not match {schema['pattern']}")
        if isinstance(value, (int, float)) and not isinstance(value, bool):
            if "minimum" in schema and value < schema["minimum"]:
                errs.append(f"{path}: {value} < {schema['minimum']}")
            if "maximum" in schema and value > schema["maximum"]:
                errs.append(f"{path}: {value} > {schema['maximum']}")
        if isinstance(value, list):
            if len(value) < schema.get("minItems", 0):
                errs.append(f"{path}: fewer than {schema['minItems']} items")
            if "maxItems" in schema and len(value) > schema["maxItems"]:
                errs.append(f"{path}: more than {schema['maxItems']} items")
            if "items" in schema:
                for i, item in enumerate(value):
                    errs += self.errors(schema["items"], item, f"{path}[{i}]")
        if isinstance(value, dict):
            errs += self.object_errors(schema, value, path)
        for key in ("oneOf", "anyOf"):
            if key in schema:
                passing = sum(1 for sub in schema[key] if not self.errors(sub, value, path))
                if (key == "oneOf" and passing != 1) or (key == "anyOf" and passing == 0):
                    errs.append(f"{path}: {passing} of {len(schema[key])} {key} branches match")
        return errs

    def object_errors(self, schema, value, path):
        errs = []
        props = schema.get("properties", {})
        for name in schema.get("required", []):
            if name not in value:
                errs.append(f"{path}: missing required {name!r}")
        if len(value) < schema.get("minProperties", 0):
            errs.append(f"{path}: fewer than {schema['minProperties']} properties")
        extra = schema.get("additionalProperties", True)
        for name, item in value.items():
            if "propertyNames" in schema:
                errs += self.errors(schema["propertyNames"], name, f"{path}<key {name}>")
            if name in props:
                errs += self.errors(props[name], item, f"{path}.{name}")
            elif extra is False:
                errs.append(f"{path}: unexpected property {name!r}")
            elif isinstance(extra, dict):
                errs += self.errors(extra, item, f"{path}.{name}")
        return errs

    @staticmethod
    def type_ok(expected, value):
        kinds = expected if isinstance(expected, list) else [expected]
        checks = {
            "object": lambda v: isinstance(v, dict),
            "array": lambda v: isinstance(v, list),
            "string": lambda v: isinstance(v, str),
            "boolean": lambda v: isinstance(v, bool),
            "null": lambda v: v is None,
            "integer": lambda v: isinstance(v, int) and not isinstance(v, bool),
            "number": lambda v: isinstance(v, (int, float)) and not isinstance(v, bool),
        }
        return any(checks[k](value) for k in kinds)


def check_schema_tree(node, path, defs, problems, in_map=False):
    if isinstance(node, dict):
        for key, value in node.items():
            if in_map:
                check_schema_tree(value, f"{path}.{key}", defs, problems)
                continue
            if key not in KEYWORDS:
                problems.append(f"{path}: unsupported keyword {key!r}")
            if key == "$ref" and value.split("/")[-1] not in defs:
                problems.append(f"{path}: unresolved $ref {value}")
            if key in SCHEMA_MAPS:
                check_schema_tree(value, f"{path}.{key}", defs, problems, in_map=True)
            elif key in ("enum", "const", "required"):
                continue
            else:
                check_schema_tree(value, f"{path}.{key}", defs, problems)
    elif isinstance(node, list):
        for i, item in enumerate(node):
            check_schema_tree(item, f"{path}[{i}]", defs, problems)


def check_registry(defs, problems):
    registry = json.loads((ROOT / "schema" / "v0" / "registry.json").read_text())
    seen = set()
    for msg in registry["messages"]:
        if msg["t"] in seen:
            problems.append(f"registry: duplicate type {msg['t']}")
        seen.add(msg["t"])
        for field in ("payload", "result"):
            if field in msg and msg[field] not in defs:
                problems.append(f"registry {msg['t']}: unknown {field} {msg[field]!r}")
        if msg["kind"] in ("request", "command") and "result" not in msg:
            problems.append(f"registry {msg['t']}: {msg['kind']} without result")
    return {m["t"]: m for m in registry["messages"]}


def example_errors(v, registry, example):
    if "def" in example:
        return v.errors({"$ref": f"#/definitions/{example['def']}"}, example["value"])
    env = example["envelope"]
    errs = v.errors({"$ref": "#/definitions/Envelope"}, env)
    if errs:
        return errs
    t = env["t"]
    if t == "error":
        name = "ErrorPayload"
    elif t in ("ok", "pong"):
        req = registry.get(example.get("reply_to_t", ""))
        if not req or "result" not in req:
            return [f"reply example needs a valid reply_to_t (got {example.get('reply_to_t')!r})"]
        name = req["result"]
    elif t in registry:
        name = registry[t]["payload"]
    else:
        return [f"unknown message type {t!r}"]
    return v.errors({"$ref": f"#/definitions/{name}"}, env["d"], "$.d")


def main():
    bundle, _ = build()
    defs = bundle["definitions"]
    problems = []
    check_schema_tree(defs, "definitions", defs, problems, in_map=True)
    registry = check_registry(defs, problems)

    v = Validator(bundle)
    files = sorted((ROOT / "examples" / "v0").glob("*.json"))
    passed = 0
    for path in files:
        for i, example in enumerate(json.loads(path.read_text())):
            label = f"{path.name}#{i} ({example.get('name', '?')})"
            errs = example_errors(v, registry, example)
            if example.get("expect") == "invalid":
                if not errs:
                    problems.append(f"{label}: expected INVALID but it passed")
                else:
                    passed += 1
            elif errs:
                problems.append(f"{label}:\n      " + "\n      ".join(errs))
            else:
                passed += 1

    if problems:
        print("FAIL")
        for p in problems:
            print("  -", p)
        sys.exit(1)
    print(f"OK: {len(defs)} definitions, {len(registry)} message types, {passed} examples from {len(files)} files")


if __name__ == "__main__":
    main()
