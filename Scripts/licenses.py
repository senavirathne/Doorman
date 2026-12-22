#!/usr/bin/env python3
"""Writes the licenses of all libraries that are built into Doorman. Fails if one of them has no license text.

    Scripts/licenses.py > Libraries.txt
"""
import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

TARGETS = ["--target", "x86_64-apple-darwin", "--target", "aarch64-apple-darwin"]
# These libraries don't bring the text along, so it comes from their repositories.
MISSING = {
    "https://github.com/madsmtm/objc2": "objc2.txt",
    "https://github.com/lambda-fairy/maud": "maud.txt",
}
PUBLIC_SUFFIXES = """\
psl contains the Public Suffix List, which is under the Mozilla Public License 2.0:
https://mozilla.org/MPL/2.0/
Its source is at https://publicsuffix.org/list/public_suffix_list.dat
"""


def cargo(*arguments):
    return subprocess.run(["cargo", *arguments], check=True, stdout=subprocess.PIPE, text=True).stdout


def license_texts(package):
    """The MIT license if there is a choice, or else every license that the library comes with."""
    folder = Path(package["manifest_path"]).parent
    names = re.compile(r"(licen[cs]e|copying|copyright|notice)", re.IGNORECASE)
    texts = [file.read_text().strip() for file in sorted(folder.iterdir()) if file.is_file() and names.match(file.name)]
    if package["repository"] in MISSING:
        texts.append((Path(__file__).parent / "licenses" / MISSING[package["repository"]]).read_text().strip())
    mit = [text for text in texts if "Permission is hereby granted, free of charge" in " ".join(text.split())]
    return mit or texts


tree = cargo("tree", "--edges", "normal,no-proc-macro", *TARGETS, "--prefix", "none", "--format", "{p}")
built_in = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
packages = json.loads(cargo("metadata", "--format-version", "1"))["packages"]
users = defaultdict(list)
for package in sorted(packages, key=lambda package: package["name"]):
    if package["name"] == "doorman" or (package["name"], "v" + package["version"]) not in built_in:
        continue
    texts = license_texts(package)
    if not texts:
        sys.exit(f"{package['name']} has no license text")
    users["\n\n".join(texts)].append(package)

print("These libraries are built into Doorman. Thank you to everyone who wrote them.\n")
for text, libraries in users.items():
    print("=" * 80)
    for library in libraries:
        print(f"{library['name']} {library['version']} ({library['license']}) {library['repository'] or ''}")
    print(f"\n{text}\n")
print("=" * 80)
print(PUBLIC_SUFFIXES)
