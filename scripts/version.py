#!/usr/bin/env python3
"""The server and every SDK share one version. This is where it is written.

  python3 scripts/version.py          check that all places agree, and print it
  python3 scripts/version.py 0.2.0    write a new one everywhere
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
VERSION = r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?"
PLACES = {
    "server/Cargo.toml": r'(?m)^version = "({v})"$',
    "web/packages/client/package.json": r'"version": "({v})"',
    "web/packages/client/src/version.ts": r'SDK_VERSION = "({v})"',
    "web/packages/react/package.json": r'"version": "({v})"',
    "sdk/pubspec.yaml": r"(?m)^version: ({v})$",
    "sdk/lib/src/connection/supervisor.dart": r"allezSdkVersion = '({v})'",
}
LOCK = r'(name = "allez-[a-z]+"\nversion = ")({v})"'


def main() -> None:
    new = sys.argv[1] if len(sys.argv) > 1 else None
    if new and not re.fullmatch(VERSION, new):
        sys.exit(f"not a version: {new}")
    found: dict[str, str] = {}
    for name, pattern in PLACES.items():
        path = ROOT / name
        text = path.read_text()
        match = re.search(pattern.format(v=VERSION), text)
        if not match:
            sys.exit(f"no version in {name}")
        if new:
            path.write_text(text[: match.start(1)] + new + text[match.end(1) :])
        found[name] = new or match[1]
    lock = ROOT / "server/Cargo.lock"
    text = lock.read_text()
    if new:
        lock.write_text(re.sub(LOCK.format(v=VERSION), rf'\g<1>{new}"', text))
    else:
        for match in re.finditer(LOCK.format(v=VERSION), text):
            found[f"server/Cargo.lock ({match[1].split(chr(34))[1]})"] = match[2]
    if len(set(found.values())) != 1:
        sys.exit("the versions differ:\n" + "\n".join(f"  {v}  {k}" for k, v in found.items()))
    print(next(iter(found.values())))


if __name__ == "__main__":
    main()
