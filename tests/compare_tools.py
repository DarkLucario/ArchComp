"""Compare output sizes with the usual tool for each format, and check that every file decodes.

Usage: python tests/compare_tools.py --cli CLI --previous CLI --payload FILE --report CSV [--baseline CSV]

The payload supplies realistic program data. The published table uses the uncompressed
node-v22.11.0-linux-x64.tar from nodejs.org. Needs numpy, chdman, maxcso, dolphin-tool, 7z and zip.
--baseline takes the standard tools' sizes from an earlier report instead of running them again.
"""

import argparse
import csv
import math
import random
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from roundtrip import decode_cso  # noqa: E402

MIB = 1 << 20
SECTOR = 2352


def _tables():
    edc, forward, back = [], [0] * 256, [0] * 256
    for i in range(256):
        j = (i << 1) ^ (0x11D if i & 0x80 else 0)
        forward[i], back[i ^ j] = j, i
        value = i
        for _ in range(8):
            value = (value >> 1) ^ (0xD8018001 if value & 1 else 0)
        edc.append(value)
    return np.array(edc, np.uint32), np.array(forward, np.uint8), np.array(back, np.uint8)


def mode1_sectors(data):
    """Add the sync, address, EDC and ECC of real MODE1/2352 sectors."""
    edc_table, forward, back = _tables()
    user = np.frombuffer(data, np.uint8).reshape(-1, 2048)
    out = np.zeros((len(user), SECTOR), np.uint8)
    out[:, 1:11] = 0xFF
    for i in range(len(user)):
        frame = i + 150
        for column, value in enumerate((frame // 4500, frame // 75 % 60, frame % 75)):
            out[i, 12 + column] = value // 10 << 4 | value % 10
    out[:, 15] = 1
    out[:, 16:2064] = user
    edc = np.zeros(len(user), np.uint32)
    for column in range(2064):
        edc = edc_table[(edc ^ out[:, column]) & 0xFF] ^ (edc >> 8)
    out[:, 2064:2068] = edc.astype("<u4").view(np.uint8).reshape(-1, 4)
    for majors, minors, multiplier, step, target in ((86, 24, 2, 86, 2076), (52, 43, 86, 88, 2248)):
        for major in range(majors):
            index = (major >> 1) * multiplier + (major & 1)
            a = np.zeros(len(user), np.uint8)
            b = np.zeros(len(user), np.uint8)
            for _ in range(minors):
                value = out[:, 12 + index]
                index = (index + step) % (majors * minors)
                a = forward[a ^ value]
                b = b ^ value
            a = back[forward[a] ^ b]
            out[:, target + major] = a
            out[:, target + major + majors] = a ^ b
    return out.tobytes()


def audio_track(seconds):
    """Decaying chords with a little noise, as 16-bit 44.1 kHz stereo."""
    rng = np.random.default_rng(7)
    time = np.arange(44100 * seconds) / 44100
    channels = []
    for pan in (0.9, 1.1):
        wave = np.zeros_like(time)
        for start in range(seconds * 2):
            local = time - start / 2
            envelope = np.where(local >= 0, np.exp(-3 * np.clip(local, 0, None)), 0)
            for ratio in (1, 1.26, 1.5):
                pitch = 220 * 2 ** ((start * 5 % 12) / 12) * ratio * pan
                wave += envelope * np.sin(2 * math.pi * pitch * local)
        channels.append(wave / 6 + rng.normal(0, 0.002, len(time)))
    samples = (np.clip(np.stack(channels, 1), -1, 1) * 32000).astype("<i2").tobytes()
    return samples[:len(samples) // SECTOR * SECTOR]


def disc_padding(size, rng):
    """GameCube and Wii mastering fills unused space from a generator reseeded every 32 KiB."""
    out = bytearray()
    while len(out) < size:
        words = [rng.getrandbits(32) for _ in range(17)]
        for i in range(17, 521):
            words.append((words[i - 17] << 23 ^ words[i - 16] >> 9 ^ words[i - 1]) & 0xFFFFFFFF)
        state = np.array(words, np.uint32)
        state = (state & 0xFF00FFFF) | (state >> 2 & 0x00FF0000)

        def advance(state):
            state = state.copy()
            state[:32] ^= state[489:]
            for i in range(32, 521, 32):
                end = min(i + 32, 521)
                state[i:end] ^= state[i - 32:end - 32]
            return state

        for _ in range(4):
            state = advance(state)
        block = bytearray()
        while len(block) < 0x8000:
            block += state.astype(">u4").tobytes()
            state = advance(state)
        out += block[:0x8000]
    return bytes(out[:size])


def make_fixtures(root, payload):
    rng = random.Random(22)

    def take(start, size):
        assert len(payload) >= (start + size) * MIB, "The payload is too small."
        return payload[start * MIB:(start + size) * MIB]

    (root / "psp.iso").write_bytes(take(8, 3) + bytes(MIB))
    (root / "dvd.iso").write_bytes(take(24, 48) + bytes(16 * MIB))
    (root / "data.bin").write_bytes(mode1_sectors(take(72, 16)))
    (root / "audio.bin").write_bytes(audio_track(60))
    (root / "data.cue").write_text('FILE "data.bin" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n')
    (root / "audio.cue").write_text('FILE "audio.bin" BINARY\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n')
    header = bytearray(0x8000)
    header[:6], header[0x1C:0x20] = b"GTST01", bytes.fromhex("c2339f3d")
    game = bytes(header) + take(24, 32)
    (root / "gc-full.iso").write_bytes(game + bytes(-len(game) % 0x8000))
    (root / "gc-padded.iso").write_bytes(game + disc_padding(16 * MIB, rng))
    (root / "game.rom").write_bytes(take(60, 4))
    (root / "roms").mkdir()
    base = bytearray(take(64, 4))
    for revision in range(4):
        for _ in range(200):
            at = rng.randrange(len(base) - 64)
            base[at:at + 64] = rng.randbytes(64)
        (root / "roms" / f"game-rev{revision}.rom").write_bytes(base)


def cases():
    """Yield format, sample, input, input files, and the usual and strongest commands."""
    chd = ["chdman", "{mode}", "-i", "{i}", "-o", "{o}", "-f"]
    rvz = ["dolphin-tool", "convert", "-u", "{o}.user", "-f", "rvz", "-i", "{i}", "-o", "{o}"]
    rvz_default = [*rvz, "-b", "131072", "-c", "zstd", "-l", "5"]
    rvz_max = [*rvz, "-b", "2097152", "-c", "lzma2", "-l", "9"]
    cd = [part.format(mode="createcd", i="{i}", o="{o}") for part in chd]
    dvd = [part.format(mode="createdvd", i="{i}", o="{o}") for part in chd]
    zopfli = ["maxcso", "--use-zopfli", "{i}", "-o", "{o}"]
    seven = ["7z", "a", "-bso0", "-bsp0"]
    return [
        ("cso", "PSP disc", "psp.iso", ["psp.iso"], ["maxcso", "--fast", "{i}", "-o", "{o}"], zopfli),
        ("chd-cd", "CD data track", "data.cue", ["data.bin"], cd, [*cd, "-hs", "78336"]),
        ("chd-cd", "CD audio track", "audio.cue", ["audio.bin"], cd, [*cd, "-hs", "78336"]),
        ("chd-dvd", "DVD disc", "dvd.iso", ["dvd.iso"], dvd, [*dvd, "-hs", "262144"]),
        ("rvz", "GameCube disc without padding", "gc-full.iso", ["gc-full.iso"], rvz_default, rvz_max),
        ("rvz", "GameCube disc, one third padding", "gc-padded.iso", ["gc-padded.iso"], rvz_default, rvz_max),
        ("zip", "Cartridge ROM", "game.rom", ["game.rom"], ["zip", "-qj", "{o}", "{i}"],
         [*seven, "-tzip", "-mx9", "-mfb258", "-mpass15", "{o}", "{i}"]),
        ("7z", "Four ROM revisions", "roms", ["roms"], [*seven, "{o}", "{i}/."], [*seven, "-mx9", "{o}", "{i}/."]),
    ]


def decodes(mode, output, sources, scratch):
    """Decode with a tool other than the one under test."""
    scratch.mkdir()
    expected = sources[0]
    if mode == "7z":
        subprocess.run(["7z", "x", "-bso0", "-bsp0", f"-o{scratch}", output], check=True)
        found = {path.name: path.read_bytes() for path in scratch.rglob("*") if path.is_file()}
        return found == {path.name: path.read_bytes() for path in expected.iterdir()}
    result = scratch / "decoded"
    if mode == "cso":
        return decode_cso(output.read_bytes()) == expected.read_bytes()
    if mode == "zip":
        result.write_bytes(subprocess.check_output(["7z", "x", "-so", output]))
    elif mode == "rvz":
        subprocess.run(["dolphin-tool", "convert", "-u", scratch / "user", "-f", "iso", "-i", output, "-o", result],
                       check=True, capture_output=True)
    elif mode == "chd-dvd":
        subprocess.run(["chdman", "extractdvd", "-i", output, "-o", result], check=True, capture_output=True)
    else:
        subprocess.run(["chdman", "extractcd", "-i", output, "-o", scratch / "out.cue", "-ob", result],
                       check=True, capture_output=True)
    return result.read_bytes() == expected.read_bytes()


def measure(root, case, column, command):
    """Return the output size and the seconds that the tool took."""
    mode, sample, source, files, *_ = case
    suffix = "chd" if mode.startswith("chd") else mode
    name = f"{source}-{column}"
    output = root / f"{name}.{suffix}"
    command = [part.format(i=root / source, o=output) for part in command]
    start = time.perf_counter()
    run = subprocess.run(command, capture_output=True, text=True)
    seconds = time.perf_counter() - start
    if run.returncode or not output.exists():
        raise RuntimeError(f"{command} failed: {run.stdout[-500:]}{run.stderr[-500:]}")
    if not decodes(mode, output, [root / file for file in files], root / f"{name}.decoded"):
        raise AssertionError(f"{sample}: {column} output does not decode to its input")
    shutil.rmtree(root / f"{name}.decoded")
    return output.stat().st_size, seconds


def size_of(path):
    return sum(file.stat().st_size for file in path.iterdir()) if path.is_dir() else path.stat().st_size


def standard_sizes(root, baseline):
    """Return the usual and strongest sizes for each sample."""
    if baseline:
        with baseline.open(newline="") as file:
            return {row["sample"]: (int(row["uncompressed"]), int(row["standard_default"]),
                                    int(row["standard_strongest"])) for row in csv.DictReader(file)}
    with ThreadPoolExecutor(3) as pool:
        pending = {case[1]: [pool.submit(measure, root, case, column, command)
                             for column, command in zip(("default", "strongest"), case[4:])] for case in cases()}
        return {case[1]: (sum(size_of(root / file) for file in case[3]),
                          *(future.result()[0] for future in pending[case[1]])) for case in cases()}


def main(args):
    table = []
    with tempfile.TemporaryDirectory() as root:
        root = Path(root)
        make_fixtures(root, args.payload.read_bytes())
        standard = standard_sizes(root, args.baseline)
        for case in cases():
            size, default, strongest = standard[case[1]]
            assert size == sum(size_of(root / file) for file in case[3]), "The baseline used another payload."
            row = {"format": case[0], "sample": case[1], "uncompressed": size,
                   "standard_default": default, "standard_strongest": strongest}
            # One at a time, because each build uses every core.
            for column, cli in (("previous", args.previous), ("archcomp", args.cli)):
                command = [str(cli.resolve()), case[0], "{i}", "{o}"]
                row[column], row[f"{column}_seconds"] = measure(root, case, column, command)
            for other in ("default", "strongest"):
                row[f"vs_{other}_percent"] = f"{100 * (row['archcomp'] / row[f'standard_{other}'] - 1):+.2f}"
            row["speedup"] = f"{row['previous_seconds'] / row['archcomp_seconds']:.1f}"
            for column in ("previous_seconds", "archcomp_seconds"):
                row[column] = f"{row[column]:.2f}"
            table.append(row)
            print(row, flush=True)
    with args.report.open("w", newline="") as file:
        writer = csv.DictWriter(file, table[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(table)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--previous", type=Path, required=True)
    parser.add_argument("--payload", type=Path, required=True)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--baseline", type=Path)
    main(parser.parse_args())
