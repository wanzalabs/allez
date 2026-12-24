"""Schema bundle -> small intermediate representation (IR) for the emitters.

Only the keyword subset enforced by validate.py is understood. Shapes:

  TypeRef kinds
    ("prim", "string" | "int" | "double" | "bool" | "any" | "map_any")
    ("named", Name)        reference to a top-level or inline declaration
    ("list", TypeRef) / ("map", TypeRef) / ("nullable", TypeRef)

  Declarations (in self.decls, keyed by name, insertion-ordered)
    Alias(name, target)    e.g. Id = string, RoomCountsEvent = RoomCounts
    Enum(name, values)     string enums
    Struct(name, fields)   objects with properties
    Union(name, variants)  oneOf of several object types (untagged)
"""
from dataclasses import dataclass, field
import re


@dataclass
class Field:
    wire: str
    type: tuple
    required: bool
    doc: str = ""


@dataclass
class Decl:
    kind: str  # alias | enum | struct | union
    name: str
    doc: str = ""
    target: tuple = None
    values: list = field(default_factory=list)
    fields: list = field(default_factory=list)
    variants: list = field(default_factory=list)
    source: str = ""


def pascal(text):
    parts = re.split(r"[^A-Za-z0-9]+", text)
    out = "".join(p[:1].upper() + p[1:] for p in parts if p)
    return out if out and not out[0].isdigit() else "V" + out


class Model:
    def __init__(self, bundle, owner):
        self.defs = bundle["definitions"]
        self.owner = owner  # def name -> source file name
        self.decls = {}
        for name in self.defs:
            self.add_top(name)

    # ---- public helpers -------------------------------------------------
    def decl(self, name):
        return self.decls[name]

    def unalias(self, tref):
        """Follow named aliases to the underlying TypeRef."""
        while tref[0] == "named" and self.decls[tref[1]].kind == "alias":
            tref = self.decls[tref[1]].target
        return tref

    # ---- building -------------------------------------------------------
    def add_top(self, name):
        schema = self.defs[name]
        source = self.owner[name]
        doc = schema.get("description", "")
        tref = self.resolve(schema, name, source, top=True)
        if tref == ("named", name):
            self.decls[name].doc = self.decls[name].doc or doc
            return
        self.decls[name] = Decl("alias", name, doc=doc, target=tref, source=source)

    def register(self, decl):
        if decl.name in self.decls:
            raise ValueError(f"name clash in codegen: {decl.name}")
        self.decls[decl.name] = decl
        return ("named", decl.name)

    def resolve(self, s, ctx, source, top=False):
        if "$ref" in s:
            return ("named", s["$ref"].split("/")[-1])
        if "const" in s:
            c = s["const"]
            return ("prim", "string" if isinstance(c, str) else "bool" if isinstance(c, bool) else "int")
        if "enum" in s:
            return self.register(Decl("enum", ctx, doc=s.get("description", ""), values=list(s["enum"]), source=source))
        if "oneOf" in s or "anyOf" in s:
            return self.resolve_union(s.get("oneOf") or s.get("anyOf"), ctx, source, s.get("description", ""))
        t = s.get("type")
        if t is None:
            return ("prim", "any")
        if t == "object":
            return self.resolve_object(s, ctx, source)
        if t == "array":
            return ("list", self.resolve(s.get("items", {}), ctx + "Item", source))
        return ("prim", {"string": "string", "integer": "int", "number": "double", "boolean": "bool"}[t])

    def resolve_object(self, s, ctx, source):
        props = s.get("properties")
        extra = s.get("additionalProperties", True)
        if props is None or (not props and extra is not False):
            if isinstance(extra, dict):
                return ("map", self.resolve(extra, ctx + "Value", source))
            return ("prim", "map_any")
        required = set(s.get("required", []))
        fields = []
        for wire, ps in props.items():
            tref = self.resolve(ps, ctx + pascal(wire), source)
            fields.append(Field(wire, tref, wire in required, ps.get("description", "")))
        return self.register(Decl("struct", ctx, doc=s.get("description", ""), fields=fields, source=source))

    def resolve_union(self, branches, ctx, source, doc):
        has_null = any(b.get("type") == "null" for b in branches)
        rest = [b for b in branches if b.get("type") != "null"]
        if len(rest) == 1:
            inner = self.resolve(rest[0], ctx, source)
            return ("nullable", inner) if has_null else inner
        if all(self.is_stringish(b) for b in rest):
            base = ("prim", "string")
            return ("nullable", base) if has_null else base
        if all("$ref" in b for b in rest):
            variants = [b["$ref"].split("/")[-1] for b in rest]
            tref = self.register(Decl("union", ctx, doc=doc, variants=variants, source=source))
            return ("nullable", tref) if has_null else tref
        raise ValueError(f"unsupported oneOf shape at {ctx}")

    def is_stringish(self, s):
        if "$ref" in s:
            return self.is_stringish(self.defs[s["$ref"].split("/")[-1]])
        if "const" in s:
            return isinstance(s["const"], str)
        return s.get("type") == "string" and "enum" not in s
