"""Negative controls for a known-good installer batch; never runs its executables."""
import argparse
import copy
from pathlib import Path
import struct
from check import check_pe, load_catalog, verify_setup, verify_batch


def rejected(description, fn, *args):
    try:
        fn(*args)
    except ValueError:
        return
    raise AssertionError("Unexpectedly accepted " + description)


def main(folder):
    products = load_catalog()
    entries = verify_batch(folder, folder / "release.json")
    for slug, record in entries.items():
        app = products[slug]
        data = (folder / record["file"]).read_bytes()
        pe = struct.unpack_from("<I", data, 0x3c)[0]
        assets = record["assets"]
        exe = assets[slug + ".exe"]
        start, end = exe["offset"], exe["offset"] + exe["size"]
        control = bytearray(data)
        struct.pack_into("<H", control, pe + 4, 0x14C)
        rejected("x86 instead of x64", check_pe, control, 2, slug)
        rejected("wrong subsystem", check_pe, data, 3, slug)
        rejected("truncated section", check_pe, data[:-1024], 2, slug)
        rejected("duplicate EXE", verify_setup, app, data + data[start:end], assets)
        control = bytearray(data)
        control[start + 32] ^= 0x01
        rejected("changed EXE", verify_setup, app, control, assets)
        control = copy.deepcopy(assets)
        control["START.txt"]["offset"] = -1
        rejected("negative guide offset", verify_setup, app, data, control)
        control = copy.deepcopy(assets)
        del control["THIRD_PARTY.txt"]
        rejected("missing notices", verify_setup, app, data, control)
        control = copy.deepcopy(assets)
        control["other.exe"] = control[slug + ".exe"]
        rejected("unexpected file", verify_setup, app, data, control)
        print(f"{slug}: 8 negative controls rejected as expected")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    main(parser.parse_args().folder)
