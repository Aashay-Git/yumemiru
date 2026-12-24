"""Writes licences/rust-crates.txt: every Rust library that's built into YumeMiru.exe, with its licence.
Run it after changing a dependency: python tools/licences.py"""
import json, os, re, subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = "x86_64-pc-windows-msvc"

# Cargo doesn't list the standard library, so its licence stands here.
STANDARD = """Rust's standard library (MIT OR Apache-2.0)
  https://github.com/rust-lang/rust
  The text of Apache-2.0 is in Apache-2.0.txt, next to this file."""
STANDARD_MIT = """Copyright (c) The Rust Project Contributors

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE."""


def cargo(*args):
    return subprocess.run(["cargo", *args], capture_output=True, cwd=ROOT, check=True).stdout.decode("utf-8")


# Libraries that only run while building aren't in the program.
tree = cargo("tree", "--package", "yumemiru", "--edges", "normal,no-proc-macro", "--target", TARGET, "--prefix", "none", "--format", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
packages = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", TARGET))["packages"]
texts = {}
for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
    if (p["name"], "v" + p["version"]) not in used or not p["source"]:
        continue
    folder = os.path.dirname(p["manifest_path"])
    files = [f for f in os.listdir(folder) if re.match(r"(licen[sc]e|copying|unlicense)", f, re.I)]
    # Where there's a choice, it's the MIT licence.
    best = next((f for f in files if "mit" in f.lower()), None) or next((f for f in files if "apache" not in f.lower()), files[0])
    text = open(os.path.join(folder, best), encoding="utf-8").read().replace("\r\n", "\n").strip()
    texts.setdefault(text, []).append(f"{p['name']} {p['version']} ({p['license']})\n  {p['repository']}")

out = [
    "Libraries that are built into YumeMiru.exe, with their licences. Written by tools/licences.py.",
    "The program also holds SQLite (https://sqlite.org), which is in the public domain, and Rust's standard library.",
]
for text, names in [(STANDARD_MIT, [STANDARD]), *sorted(texts.items(), key=lambda t: t[1])]:
    out.append("\n".join(["=" * 100, *names, "-" * 100, text]))
with open(os.path.join(ROOT, "licences", "rust-crates.txt"), "w", encoding="utf-8", newline="\n") as f:
    f.write("\n\n".join(out) + "\n")
print(sum(len(n) for n in texts.values()), "libraries,", len(texts), "different texts")
