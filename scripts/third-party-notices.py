#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.txt for the crates linked into godri.exe. Stdlib only.

Reads `cargo metadata --offline --locked` for the godri package on
x86_64-pc-windows-msvc (normal dependencies; dev and build ones do not ship) and
copies the LICENSE/COPYING/NOTICE files found in each crate, including vendored
subfolders. Identical texts appear once.

A crate that ships no text gets, for each license it needs (all of an AND, one of
an OR), the text published by another crate of the same repository, or else the
standard text in spdx-licenses/<ID>.txt with its placeholders untouched and the
manifest authors listed as such. An identifier without any text is an error.
The spdx-licenses files were copied from crates.io packages (the wording shared by
most copies; MIT and BSD-3-Clause got the SPDX copyright placeholder).
"""
import argparse
import json
import pathlib
import re
import subprocess

TARGET = "x86_64-pc-windows-msvc"
NAMES = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)([-._].*)?$", re.I)
CODE = {".rs", ".py", ".js", ".c", ".cc", ".cpp", ".h", ".hpp", ".sh", ".json", ".toml", ".in"}
STANDARD = pathlib.Path(__file__).resolve().parent / "spdx-licenses"
# Copyright lines read from each crate's public repository, plus extra notices (SDKs linked in).
HOLDERS_DIR = pathlib.Path(__file__).resolve().parent / "crate-licenses"
HOLDERS = json.loads((HOLDERS_DIR / "holders.json").read_text(encoding="utf-8"))
HOLDER_LINE = re.compile(r"^Copyright \(c\) <year> <copyright holders?>$", re.M)
# Which license of an OR we take: first the texts that need no copyright line.
PREFERENCE = ["Apache-2.0", "BSL-1.0", "MIT", "BSD-3-Clause", "MPL-2.0", "Unicode-3.0"]
# Recognises a license file by wording (lower case, single spaces).
WORDING = {
    "Apache-2.0": lambda t: "apache license version 2.0, january 2004" in t and "terms and conditions" in t,
    "BSD-3-Clause": lambda t: "redistribution and use in source and binary" in t and "neither the name" in t,
    "BSL-1.0": lambda t: "boost software license - version 1.0" in t,
    "MIT": lambda t: "permission is hereby granted, free of charge" in t
    and "the above copyright notice and this permission notice" in t,
    "MPL-2.0": lambda t: t.startswith("mozilla public license") and "version 2.0" in t[:80],
    "Unicode-3.0": lambda t: "unicode license v3" in t,
}


def metadata(manifest):
    cmd = ["cargo", "metadata", "--offline", "--locked", "--format-version", "1",
           "--filter-platform", TARGET, "--manifest-path", str(manifest)]
    run = subprocess.run(cmd, capture_output=True, encoding="utf-8",
                         creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    if run.returncode:
        raise SystemExit(f"cargo metadata failed:\n{run.stderr}")
    return json.loads(run.stdout)


def shipped(meta, root_name):
    """Third-party packages reachable from `root_name` through normal dependencies."""
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo = [i for i in meta["workspace_members"] if packages[i]["name"] == root_name]
    if not todo:
        raise SystemExit(f"package {root_name} not found in the workspace")
    seen = set()
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in nodes[current]["deps"]:
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    own = set(meta["workspace_members"])
    return sorted((packages[i] for i in seen - own), key=lambda p: (p["name"], p["version"]))


def texts(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    found = {p for p in folder.rglob("*")
             if p.is_file() and p.suffix.lower() not in CODE
             and (NAMES.match(p.name) or p.parent.name.lower() == "licenses")}
    if package.get("license_file"):
        declared = folder / package["license_file"]
        if declared.is_file():
            found.add(declared)
    for path in sorted(found):
        text = path.read_text(encoding="utf-8", errors="replace")
        text = "\n".join(line.rstrip() for line in text.splitlines()).strip()
        if text:
            yield path.relative_to(folder).as_posix() if path.is_relative_to(folder) else path.name, text


def source(package):
    if (package.get("source") or "").startswith("registry+"):
        return f"https://crates.io/crates/{package['name']}/{package['version']}"
    origin = package.get("source") or package.get("repository")
    return origin or "source location not declared"


def required(expression):
    """License ids to reproduce for an SPDX expression ("/" is the old form of OR)."""
    tokens = re.findall(r"[()]|[^\s()/]+|/", expression)

    def rank(ids):
        return max(PREFERENCE.index(i) if i in PREFERENCE else len(PREFERENCE) for i in ids)

    def either():
        options = [both()]
        while tokens and tokens[0] in ("OR", "/"):
            tokens.pop(0)
            options.append(both())
        return min(options, key=rank)

    def both():
        ids = one()
        while tokens and tokens[0] == "AND":
            tokens.pop(0)
            ids += [i for i in one() if i not in ids]
        return ids

    def one():
        token = tokens.pop(0)
        if token != "(":
            return [token]
        ids = either()
        tokens.pop(0)
        return ids

    ids = either()
    if tokens:
        raise SystemExit(f"unsupported license expression: {expression}")
    return ids


def repository(package):
    return (package.get("repository") or "").rstrip("/").removesuffix(".git").lower()


def substitute(package, license_id, siblings):
    """(origin, text) for a license the crate declares but does not ship."""
    entry = HOLDERS["crates"].get(f"{package['name']} {package['version']}")
    if entry and license_id in ("MIT", "BSD-3-Clause"):
        standard = (STANDARD / f"{license_id}.txt").read_text(encoding="utf-8").rstrip()
        text, count = HOLDER_LINE.subn("\n".join(entry["copyright"]), standard, count=1)
        if count != 1:
            raise SystemExit(f"{package['name']}: no copyright placeholder in {license_id} text")
        return f"copyright line from {entry['source']}", text
    for other in siblings.get(repository(package), []):
        for name, text in texts(other):
            if WORDING.get(license_id, lambda _: False)(" ".join(text.split()).lower()):
                return f"text published by {other['name']} {other['version']}, same repository ({name})", text
    standard = STANDARD / f"{license_id}.txt"
    if not standard.is_file():
        raise SystemExit(f"{package['name']} {package['version']}: no text for license {license_id}; "
                         f"add {standard.name} to scripts/{STANDARD.name}")
    return f"standard {license_id} text", standard.read_text(encoding="utf-8").rstrip()


def authors(package):
    names = (re.sub(r"\s*<[^>]*>|\S+@\S+", "", a).strip(" ,()") for a in package.get("authors") or [])
    return ", ".join(n for n in names if n) or "none declared"


def render(packages, everything):
    blocks = {}  # text -> list of "crate version (file)"
    missing, mpl = [], []
    siblings = {}
    for other in sorted(everything, key=lambda p: (p["name"], p["version"])):
        if repository(other) and other.get("source"):
            siblings.setdefault(repository(other), []).append(other)
    out = ["THIRD-PARTY NOTICES", "",
           f"Godri for Windows links the {len(packages)} third-party Rust crates below.", ""]
    for p in packages:
        label = f"{p['name']} {p['version']}"
        license_name = p.get("license") or "see license file"
        out.append(f"- {label}: {license_name}")
        if "MPL" in license_name.upper():
            mpl.append(f"- {label}: {source(p)}")
        files = list(texts(p))
        if not files:
            if not p.get("license"):
                raise SystemExit(f"{label}: no license text and no declared license")
            used = []
            for license_id in required(p["license"]):
                origin, text = substitute(p, license_id, siblings)
                blocks.setdefault(text, []).append(f"{label} ({license_id}, not shipped by the crate)")
                used.append(f"{license_id}: {origin}")
            note = HOLDERS["crates"].get(label, {}).get("note", "")
            missing.append(f"- {label}: declared {license_name}; {'; '.join(used)}; "
                           f"authors declared in the manifest: {authors(p)}; {source(p)}"
                           + (f"; {note}" if note else ""))
        for name, text in files:
            blocks.setdefault(text, []).append(f"{label} ({name})")
    if mpl:
        out += ["", "SOURCE CODE OF MPL-LICENSED CRATES", "",
                "These crates are covered by the Mozilla Public License 2.0 (text below).",
                "Their Source Code Form, in the exact version used, is available at:", *mpl]
    if missing:
        out += ["", "CRATES THAT SHIP NO LICENSE TEXT IN THEIR PACKAGE", "",
                "The license applied to each one, and where its text below comes from.",
                "Placeholders in a standard text are left as published; authors are not",
                "asserted to be the copyright holders.", "", *missing]
    for extra in HOLDERS["extra"]:
        blocks.setdefault((HOLDERS_DIR / extra["file"]).read_text(encoding="utf-8").rstrip(), []).append(extra["applies"])
    out += ["", "LICENSE TEXTS"]
    for text, users in blocks.items():
        out += ["", "=" * 78, "Applies to: " + ", ".join(users), "=" * 78, "", text]
    return "\n".join(out) + "\n", len(missing), len(mpl), len(blocks)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", default=pathlib.Path(__file__).resolve().parent.parent / "Cargo.toml")
    parser.add_argument("--output", required=True)
    parser.add_argument("--package", default="godri")
    args = parser.parse_args()
    meta = metadata(args.manifest)
    packages = shipped(meta, args.package)
    text, missing, mpl, unique = render(packages, meta["packages"])
    pathlib.Path(args.output).write_text(text, encoding="utf-8", newline="\r\n")
    print(f"crates={len(packages)} unique_texts={unique} mpl={mpl} texts_supplied_for={missing}")


if __name__ == "__main__":
    main()
