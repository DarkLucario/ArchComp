"""Benchmark two Android AutoComp CLI builds and independently decode every result."""

import argparse
import hashlib
import json
import random
import re
import shlex
import subprocess
import sys
import tempfile
import uuid
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from roundtrip import decode_chd, decode_cso, decode_rvz  # noqa: E402


def fixtures(root):
    rng = random.Random(1287)
    cso_blocks = [rng.randbytes(1408) + bytes(640) for _ in range(96)]
    cso = b"".join(cso_blocks + [bytes(2048)] * 160 + cso_blocks)
    (root / "psp.iso").write_bytes(cso)

    dvd_blocks = [rng.randbytes(128 << 10) + bytes(128 << 10) for _ in range(24)]
    dvd = b"".join(dvd_blocks + dvd_blocks[::2] + [bytes(256 << 10)] * 4)
    (root / "dvd.iso").write_bytes(dvd)

    sectors = [rng.randbytes(1400) + bytes(952) for _ in range(8 * 160)]
    cd = b"".join(sectors)
    (root / "Track.bin").write_bytes(cd)
    (root / "disc.cue").write_text('FILE "Track.bin" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n')

    # Recreate the exact input used in the earlier one-worker versus five-worker RVZ test.
    pattern = random.Random(953).randbytes(256 << 10)
    first = bytearray(pattern)
    first[28:32] = bytes.fromhex("c2339f3d")
    rvz = bytes(first) + pattern * 319
    (root / "gamecube.iso").write_bytes(rvz)

    rom = b"".join(rng.randbytes(96 << 10) + bytes(32 << 10) for _ in range(16))
    (root / "single.rom").write_bytes(rom)

    roms = {}
    (root / "roms").mkdir()
    for number in range(4):
        block = rng.randbytes(160 << 10) + bytes(96 << 10)
        name = f"rom-{number}.bin"
        roms[name] = block * 12
        (root / "roms" / name).write_bytes(roms[name])

    return {
        "cso": ("psp.iso", "cso", cso),
        "chd-cd": ("disc.cue", "chd", cd),
        "chd-dvd": ("dvd.iso", "chd", dvd),
        "rvz": ("gamecube.iso", "rvz", rvz),
        "zip": ("single.rom", "zip", rom),
        "7z": ("roms", "7z", roms),
    }


def verify(mode, output, decoded_input):
    if mode == "7z":
        names = subprocess.check_output(["tar", "-tf", str(output)], text=True).splitlines()
        assert set(names) == set(decoded_input)
        for name, contents in decoded_input.items():
            assert subprocess.check_output(["tar", "-xOf", str(output), name]) == contents
    elif mode == "zip":
        with zipfile.ZipFile(output) as archive:
            assert archive.namelist() == ["single.rom"]
            assert archive.read("single.rom") == decoded_input
    else:
        data = output.read_bytes()
        if mode == "cso":
            assert decode_cso(data) == decoded_input
        elif mode == "rvz":
            assert decode_rvz(data) == decoded_input
        else:
            image, _, unit = decode_chd(data)
            if mode == "chd-cd":
                assert unit == 2448
                frames = range(0, len(image), unit)
                assert all(image[i + 2352:i + unit] == bytes(96) for i in frames)
                image = b"".join(image[i:i + 2352] for i in frames)
            else:
                assert unit == 2048
            assert image == decoded_input


def benchmark(args):
    def adb(*command):
        return subprocess.run(["adb", "-s", args.serial, *map(str, command)], check=True,
                              capture_output=True, text=True)

    remote = "/data/local/tmp/autocomp-compare-" + uuid.uuid4().hex
    with tempfile.TemporaryDirectory() as work:
        work = Path(work)
        source = work / "fixtures"
        source.mkdir()
        cases = fixtures(source)
        adb("shell", "mkdir " + shlex.quote(remote))
        try:
            adb("push", source, f"{remote}/fixtures")
            adb("push", args.previous, f"{remote}/previous")
            adb("push", args.current, f"{remote}/current")
            adb("shell", f"chmod 700 {remote}/previous {remote}/current")
            report = {}
            variants = ["previous", "current", "one-worker"]
            for mode, (src, ext, expected) in cases.items():
                record = {version: [] for version in variants}
                # Alternate which build runs first to reduce order and cache effects.
                for trial, order in enumerate((variants, reversed(variants)), 1):
                    for version in order:
                        dest = f"{mode}-{version}-{trial}.{ext}"
                        mask = args.single_mask if version == "one-worker" else args.mask
                        binary = "previous" if version == "previous" else "current"
                        command = ["toybox", "time", "-p", "taskset", mask,
                                   f"{remote}/{binary}", mode, f"{remote}/fixtures/{src}", f"{remote}/{dest}"]
                        outcome = adb("shell", shlex.join(command))
                        match = re.search(r"^real\s+(\d+(?:\.\d+)?)", outcome.stderr + outcome.stdout, re.M)
                        if not match:
                            raise RuntimeError(f"Missing elapsed time for {mode} {version}: {outcome.stderr}")
                        output = work / dest
                        adb("pull", f"{remote}/{dest}", output)
                        verify(mode, output, expected)
                        with output.open("rb") as file:
                            checksum = hashlib.file_digest(file, "sha256").hexdigest()
                        run = {"seconds": float(match[1]), "bytes": output.stat().st_size,
                               "sha256": checksum}
                        record[version].append(run)
                        print(f"{mode:7} {version:10} run {trial}: {run['seconds']:6.2f} s, "
                              f"{run['bytes']:,} bytes, decoded match", flush=True)
                report[mode] = record
                args.report.write_text(json.dumps(report, indent=2) + "\n")
        finally:
            # Only remove the unique scratch directory created above.
            adb("shell", "rm -rf -- " + shlex.quote(remote))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--previous", type=Path, required=True)
    parser.add_argument("--current", type=Path, required=True)
    parser.add_argument("--mask", default="f8", help="taskset mask for both builds")
    parser.add_argument("--single-mask", default="80", help="taskset mask for the current build's one-worker control")
    parser.add_argument("--report", type=Path, required=True)
    benchmark(parser.parse_args())
