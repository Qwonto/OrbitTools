"""Nonexecuting verifier for an Orbit Tools setup batch (Python 3.11+)."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import struct
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-pc-windows-gnu"
LIMIT = 64 * 1024 * 1024


def require(condition, why):
    if not condition:
        raise ValueError(why)


def read(path, limit=LIMIT):
    require(not path.is_symlink() and path.is_file() and 0 < path.stat().st_size <= limit,
            f"Missing, redirected, or oversized file: {path.name}")
    return path.read_bytes()


def sha(data):
    return hashlib.sha256(data).hexdigest()


@dataclass(frozen=True)
class App:
    slug: str
    title: str
    version: str
    accent: str
    description: str

    @property
    def stem(self):
        return "Orbit" + "".join(x.capitalize() for x in self.slug.split("-"))

    @property
    def filename(self):
        return f"{self.stem}-{self.version}-Setup.exe"

    def catalog_row(self, digest):
        return "\t".join((self.stem.lower(), self.title, self.version, self.filename,
                          digest, "app", self.description))


def load_catalog():
    products = {}
    stems = set()
    for line in read(ROOT / "assets" / "apps.tsv", 65536).decode().splitlines():
        if line.startswith("#") or not line:
            continue
        app = App(*line.split("\t"))
        require(re.fullmatch(r"[a-z0-9]+(?:-[a-z0-9]+)*", app.slug)
                and len(app.slug) < 30 and app.slug not in products
                and app.stem.lower() not in stems, "Invalid or duplicate slug")
        require(re.fullmatch(r"[A-Za-z0-9 ]{2,22}", app.title)
                and re.fullmatch(r"[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}", app.version)
                and re.fullmatch(r"[a-fA-F0-9]{6}", app.accent)
                and 0 < len(app.description) <= 55, f"Bad row for {app.slug}")
        stems.add(app.stem.lower())
        products[app.slug] = app
    require(1 <= len(products) <= 60, "Catalog missing or too large")
    return products


def check_pe(data, subsystem, label):
    require(1024 <= len(data) <= LIMIT and data.startswith(b"MZ"), f"{label}: expected PE")
    pe = struct.unpack_from("<I", data, 0x3c)[0]
    require(64 <= pe <= len(data) - 24 - 0xf0 and data[pe:pe+4] == b"PE\0\0",
            f"{label}: PE signature")
    machine, sections = struct.unpack_from("<HH", data, pe+4)
    optional, flags, magic = struct.unpack_from("<HHH", data, pe+20)
    require(machine == 0x8664 and 0 < sections <= 96 and optional >= 0xf0
            and magic == 0x20b and flags & 2 and not flags & 0x2000, f"{label}: expected x64 EXE")
    table = pe + 24 + optional
    require(table + sections * 40 <= len(data), f"{label}: truncated section table")
    for idx in range(sections):
        length, start = struct.unpack_from("<II", data, table + idx*40 + 16)
        require(not length or 0 < start <= len(data) - length,
                f"{label}: truncated section")
    sub, characteristics = struct.unpack_from("<HH", data, pe + 24 + 68)
    require(sub == subsystem, f"{label}: expected Windows subsystem {subsystem}")
    require(characteristics & 0x140 == 0x140, f"{label}: missing ASLR or DEP")


def verify_setup(app, data, parts):
    """Check a released or locally built EXE. The supplied parts are its pinned receipts."""
    check_pe(data, 2, app.filename)
    require(read(ROOT / "assets" / "installer.manifest") in data, "asInvoker manifest missing")
    for key in (app.title, app.filename, app.version):
        require((key + "\0").encode("utf-16le") in data, f"Missing PE resource: {key}")
    exe = app.slug + ".exe"
    require(set(parts) == {exe, "START.txt", "THIRD_PARTY.txt"}, "Wrong payload set")
    for name, info in parts.items():
        position, length = info["offset"], info["size"]
        require(type(position) is int and type(length) is int
                and position > 0 and length > 0 and position <= len(data) - length,
                f"Bad record for {name}")
        piece = data[position:position+length]
        require(sha(piece) == info["sha256"] and info["sha256"].encode("ascii") in data
                and data.count(piece) == 1, f"Missing, duplicated or changed {name}")
        if name == exe:
            check_pe(piece, 3, name)
        else:
            body = piece.decode("utf-8-sig")
            require(exe in body if name == "START.txt" else "Installer component notices" in body,
                    f"Wrong {name}")
    require(b"/workspace/" not in data and b"/home/" not in data,
            "Build machine prefix exposed in release")


def receipt(app, data, payload):
    parts = {name: {"offset": data.find(buf), "size": len(buf), "sha256": sha(buf)}
             for name, buf in payload.items()}
    verify_setup(app, data, parts)
    return {"file": app.filename, "size": len(data), "sha256": sha(data), "assets": parts}


def summaries(entries):
    apps = load_catalog()
    sums, rows = [], []
    for slug, record in entries.items():
        require(slug in apps and record["file"] == apps[slug].filename, "Unexpected product")
        sums.append(record["sha256"] + "  " + record["file"] + "\n")
        rows.append(apps[slug].catalog_row(record["sha256"]) + "\n")
    return {"SHA256SUMS.txt": "".join(sums).encode(), "catalog.tsv": "".join(rows).encode(),
            "release.json": (json.dumps(entries, indent=2, ensure_ascii=False) + "\n").encode()}


def verify_batch(folder, manifest, selected=None):
    entries = json.loads(read(manifest, 1024*1024))
    apps = load_catalog()
    if selected is None:
        selected = list(entries)
        for file, text in summaries(entries).items():
            if file != "release.json" and (folder / file).exists():
                require(read(folder / file, 1024*1024) == text, f"Inconsistent {file}")
    require(selected and set(selected) <= set(entries) <= set(apps), "Unexpected selection")
    known_ids = set()
    for slug in selected:
        app, record = apps[slug], entries[slug]
        require(record["file"] == app.filename, "Unexpected file name")
        data = read(folder / app.filename)
        require(len(data) == record["size"] and sha(data) == record["sha256"],
                "Setup SHA-256 mismatch: " + app.filename)
        verify_setup(app, data, record["assets"])
        inner_hash = record["assets"][slug+".exe"]["sha256"]
        require(inner_hash not in known_ids, "Two apps share one binary")
        known_ids.add(inner_hash)
        print(f"OK {app.filename}  {len(data):,} B  {record['sha256']}")
    return entries


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--manifest", type=Path, help="trusted release.json (default: in folder)")
    parser.add_argument("--app", action="append", choices=load_catalog())
    args = parser.parse_args()
    verify_batch(args.folder, args.manifest or args.folder / "release.json", args.app)
