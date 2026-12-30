"""Encode generated images with the CLI and decode them independently of its Rust code.

Usage: python tests/roundtrip.py path/to/rom-compressor-cli
"""

import binascii
import hashlib
import lzma
import random
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

from disc_data import SYNC, add_ecc, decode_flac_frames, padding_block, restore_sector, unpack_rvz


def be(data):
    return int.from_bytes(data, "big")


def sha(data):
    return hashlib.sha1(data).digest()


def decode_cso(data):
    magic, header, total, unit, version, shift = struct.unpack_from("<4sIQIBB", data)
    assert (magic, header, unit, version) == (b"CISO", 24, 2048, 1)
    offsets = struct.unpack_from(f"<{total // unit + 1}I", data, header)
    result = bytearray()
    for start, end in zip(offsets, offsets[1:]):
        pos = (start & 0x7FFFFFFF) << shift
        chunk = data[pos:(end & 0x7FFFFFFF) << shift]
        result.extend(chunk[:unit] if start & 0x80000000 else zlib.decompress(chunk, -15))
    return result


def decode_chd(data):
    assert data[:8] == b"MComprHD"
    assert struct.unpack_from(">II", data, 8) == (124, 5)
    codecs = [data[i:i + 4] for i in range(16, 32, 4)]
    size, table, meta, hunk, unit = struct.unpack_from(">QQQII", data, 32)
    count = (size + hunk - 1) // hunk
    map_size = be(data[table:table + 4])
    assert table + 16 + map_size == len(data)
    bits = iter(f"{byte:08b}"[i] for byte in data[table + 16:] for i in range(8))

    def read(width):
        return int("".join(next(bits) for _ in range(width)), 2)

    lengths = []
    while len(lengths) < 16:
        value = read(4)
        repeat = 1
        if value == 1:
            value = read(4)
            if value != 1:
                repeat = read(4) + 3
        lengths.extend([value] * repeat)
    assert lengths == [4] * 16
    kinds = [read(4) for _ in range(count)]
    offset = be(data[table + 4:table + 10])
    width = data[table + 12]
    reference_width = data[table + 13]
    result = bytearray()
    entries = bytearray()
    for kind in kinds:
        if kind == 5:
            reference = read(reference_width) if reference_width else 0
            assert reference < len(result) // hunk and kinds[reference] != 5
            result.extend(result[reference * hunk:(reference + 1) * hunk])
            entries.extend(bytes([kind]) + bytes(3) + reference.to_bytes(6, "big") + bytes(2))
            continue
        assert kind in (0, 1, 2, 3, 4)
        stored = read(width) if kind < 4 else hunk
        crc = read(16)
        encoded = data[offset:offset + stored]
        def raw_lzma(payload, length):
            dictionary = max(4096, 1 << (length - 1).bit_length())
            decoder = lzma.LZMADecompressor(lzma.FORMAT_RAW, filters=[{
                "id": lzma.FILTER_LZMA1, "dict_size": dictionary, "lc": 3, "lp": 0, "pb": 2,
            }])
            return decoder.decompress(payload, max_length=length)

        codec = codecs[kind] if kind < 4 else None
        if codec == b"zlib":
            decoded = zlib.decompress(encoded, -15)
        elif codec == b"lzma":
            decoded = raw_lzma(encoded, hunk)
        elif codec in (b"cdzl", b"cdlz", b"cdfl"):
            frames, rest = divmod(hunk, 2448)
            assert unit == 2448 and rest == 0
            if codec == b"cdfl":
                sectors, base_end = decode_flac_frames(encoded, frames * 2352)
                rebuilt = 0
            else:
                flags = (frames + 7) // 8
                base_start = flags + (2 if hunk < 65536 else 3)
                rebuilt = int.from_bytes(encoded[:flags], "little")
                base_end = base_start + be(encoded[flags:base_start])
                base = encoded[base_start:base_end]
                sectors = zlib.decompress(base, -15) if codec == b"cdzl" else raw_lzma(base, frames * 2352)
            subcode = zlib.decompress(encoded[base_end:], -15)
            assert len(sectors) == frames * 2352 and len(subcode) == frames * 96
            decoded = b""
            for i in range(frames):
                sector = sectors[i * 2352:(i + 1) * 2352]
                decoded += (restore_sector(sector) if rebuilt >> i & 1 else sector) + subcode[i * 96:(i + 1) * 96]
        else:
            assert codec is None
            decoded = encoded
        assert len(decoded) == hunk and binascii.crc_hqx(decoded, 0xFFFF) == crc
        entries.extend(bytes([kind]) + stored.to_bytes(3, "big") + offset.to_bytes(6, "big") + crc.to_bytes(2, "big"))
        offset += stored
        result.extend(decoded)
    assert offset == table
    assert binascii.crc_hqx(entries, 0xFFFF) == be(data[table + 10:table + 12])
    result = result[:size]
    assert sha(result) == data[64:84]
    metadata = []
    combined = []
    while meta:
        tag = data[meta:meta + 4]
        length = be(data[meta + 5:meta + 8])
        payload = data[meta + 16:meta + 16 + length]
        metadata.append((tag, payload))
        if data[meta + 4] & 1:
            combined.append(tag + sha(payload))
        meta = be(data[meta + 8:meta + 16])
    assert sha(sha(result) + b"".join(sorted(combined))) == data[84:104]
    return result, metadata, unit


def decode_rvz(data):
    assert data[:4] == b"RVZ\x01"
    assert len(data) == be(data[44:52]) and sha(data[:52]) == data[52:72]
    header = data[72:72 + be(data[12:16])]
    assert sha(header) == data[16:36]
    size = be(data[36:44])
    disc_type, codec, _, chunk = struct.unpack_from(">IIII", header)
    assert disc_type in (1, 2) and codec == 4
    assert be(header[144:148]) == 0
    raw_count, raw_off, raw_len, group_count, group_off, group_len = struct.unpack_from(">IQIIQI", header, 180)
    assert raw_count == 1
    def decompress(payload):
        assert header[212] == 1
        prop = header[213]
        dictionary = (2 | (prop & 1)) << (prop // 2 + 11)
        return lzma.decompress(payload, lzma.FORMAT_RAW, filters=[{"id": lzma.FILTER_LZMA2, "dict_size": dictionary}])

    raw = decompress(data[raw_off:raw_off + raw_len])
    assert struct.unpack(">QQII", raw) == (128, size - 128, 0, group_count)
    groups = decompress(data[group_off:group_off + group_len])
    assert len(groups) == group_count * 12
    result = bytearray()
    for offset, field, packed in struct.iter_unpack(">III", groups):
        remaining = min(chunk, size - len(result))
        length = field & 0x7FFFFFFF
        block = data[offset * 4:offset * 4 + length]
        if not length:
            block = bytes(remaining)
        elif field & 0x80000000:
            block = decompress(block)
        if packed:
            assert len(block) == packed
            block = unpack_rvz(block, len(result))
        assert len(block) == remaining
        result.extend(block)
    result[:128] = header[16:144]
    return result


def check_cd_reconstruction(root, convert, rng):
    """Data sectors must drop their parity, and audio must use FLAC."""
    sectors = []
    for mode in (1, 2, 2, 1) * 16:
        sector = bytearray(SYNC + bytes([0, 2, len(sectors), mode]) + rng.randbytes(2060) + bytes(276))
        add_ecc(sector)
        sectors.append(bytes(sector))
    damaged = bytearray(sectors[9])
    damaged[2100] ^= 1
    sectors[9] = bytes(damaged)
    wave = bytearray()
    left = right = 0
    for i in range(588 * 64):
        left = max(-32768, min(32767, left + rng.randrange(-90, 91)))
        right = max(-32768, min(32767, left + rng.randrange(-20, 21))) if i % 5000 else -32768
        wave += struct.pack("<hh", left, right)
    (root / "data.bin").write_bytes(b"".join(sectors))
    (root / "audio.bin").write_bytes(wave)
    cue = root / "mixed.cue"
    cue.write_text('FILE "data.bin" BINARY\n TRACK 01 MODE2/2352\n INDEX 01 00:00:00\n'
                   'FILE "audio.bin" BINARY\n TRACK 02 AUDIO\n INDEX 01 00:00:00\n')
    packed = convert("chd-cd", cue, "mixed.chd")
    image, _, unit = decode_chd(packed)
    decoded = b"".join(image[i:i + 2352] for i in range(0, len(image), unit))
    swapped = bytearray(wave)
    swapped[::2], swapped[1::2] = wave[1::2], wave[::2]
    assert decoded == b"".join(sectors) + swapped
    assert len(packed) < 64 * 2080 + len(wave) * 6 // 10, "parity or audio was not reduced"


def check_padding(iso, convert, rng):
    """Generator padding must shrink to its seed wherever a file leaves off."""
    def block():
        return padding_block([rng.getrandbits(32) for _ in range(17)])

    disc = bytearray(rng.randbytes(65536))
    disc[28:32] = bytes.fromhex("c2339f3d")
    disc += block() * 2
    for file_size in (5, 4096, 0x8000 - 2100, 0x8000 - 40):
        disc += rng.randbytes(file_size) + block()[file_size:]
    ends_inside = bytearray(block())
    ends_inside[12000:20000] = rng.randbytes(8000)
    changed = bytearray(block())
    changed[16000] ^= 1
    disc += ends_inside + changed + bytes(0x8000) + block()[:9999]
    iso.write_bytes(disc)
    packed = convert("rvz", iso, "padding.rvz")
    assert decode_rvz(packed) == disc
    literal = 65536 + 5 + 4096 + (0x8000 - 2100) + 0x8000 + 8000
    assert len(packed) < literal + 4096, "padding was stored"


def main(binary):
    binary = Path(binary).resolve()
    rng = random.Random(29)
    with tempfile.TemporaryDirectory() as root:
        root = Path(root)

        def convert(mode, source, name):
            out = root / name
            subprocess.run([binary, mode, source, out], check=True)
            return out.read_bytes()

        iso = root / "image.iso"
        original = bytes(4096) + rng.randbytes(4096) + b"PSP!" * 512
        iso.write_bytes(original)
        assert decode_cso(convert("cso", iso, "image.cso")) == original
        dvd, metadata, unit = decode_chd(convert("chd-dvd", iso, "dvd.chd"))
        assert dvd == original and unit == 2048 and metadata == [(b"DVD ", b"\x00")]

        # Hunks that repeat an earlier hunk must refer to it, however far back it is.
        hunk = 512 * 1024
        zero = bytes(hunk)
        bank = rng.randbytes(hunk)
        far = [rng.randbytes(hunk) for _ in range(40)]
        repeated = bank + bank + zero + bank + zero + b"".join(far) + bank + far[0] + b"test" * 512
        iso.write_bytes(repeated)
        repeated_chd = convert("chd-dvd", iso, "repeated.chd")
        assert len(repeated_chd) < hunk * 41 + hunk // 8
        assert decode_chd(repeated_chd)[0] == repeated

        # Repeats inside one RVZ group must be found across its whole width.
        block = rng.randbytes(256 * 1024)
        repeated_disc = bytearray(block * 64)
        repeated_disc[28:32] = bytes.fromhex("c2339f3d")
        iso.write_bytes(repeated_disc)
        repeated_rvz = convert("rvz", iso, "repeated-large.rvz")
        assert decode_rvz(repeated_rvz) == repeated_disc
        assert len(repeated_rvz) < len(repeated_disc) // 25

        cd_block = rng.randbytes(64 * 2352)
        repeated_cd = cd_block * 4
        (root / "Repeated.bin").write_bytes(repeated_cd)
        repeated_cue = root / "repeated.cue"
        repeated_cue.write_text('FILE "Repeated.bin" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n')
        packed_cd = convert("chd-cd", repeated_cue, "repeated-cd.chd")
        decoded_cd, _, _ = decode_chd(packed_cd)
        assert repeated_cd == b"".join(decoded_cd[i:i + 2352] for i in range(0, len(decoded_cd), 2448))
        assert len(packed_cd) < len(repeated_cd) // 3

        raw_track = rng.randbytes(3 * 2352)
        audio = rng.randbytes(2 * 2352)
        (root / "Track 01.bin").write_bytes(raw_track)
        (root / "Track 02.bin").write_bytes(audio)
        cue = root / "game.cue"
        cue.write_text('FILE "Track 01.bin" BINARY\n TRACK 01 MODE2/2352\n INDEX 01 00:00:00\n'
                       'FILE "Track 02.bin" BINARY\n TRACK 02 AUDIO\n INDEX 01 00:00:00\n')
        cd, metadata, unit = decode_chd(convert("chd-cd", cue, "cd.chd"))
        assert unit == 2448 and len(cd) == 8 * unit
        assert metadata[0][0] == b"CHT2" and b"TYPE:MODE2_RAW" in metadata[0][1]
        assert metadata[1][0] == b"CHT2" and b"TYPE:AUDIO" in metadata[1][1]
        for i in range(3):
            assert cd[i * unit:i * unit + 2352] == raw_track[i * 2352:(i + 1) * 2352]
        for i in range(2):
            sector = bytearray(cd[(4 + i) * unit:(4 + i) * unit + 2352])
            sector[::2], sector[1::2] = sector[1::2], sector[::2]
            assert sector == audio[i * 2352:(i + 1) * 2352]

        for name, offset, magic in (("gc", 28, "c2339f3d"), ("wii", 24, "5d1c9ea3")):
            data = bytearray(b"ABCD" * 32768 + bytes(131072) + rng.randbytes(131072) + b"tail")
            data[offset:offset + 4] = bytes.fromhex(magic)
            iso.write_bytes(data)
            assert decode_rvz(convert("rvz", iso, f"{name}.rvz")) == data
        check_cd_reconstruction(root, convert, rng)
        check_padding(iso, convert, rng)

        iso.write_bytes(b"not a disc")
        bad = root / "bad.rvz"
        result = subprocess.run([binary, "rvz", iso, bad], capture_output=True)
        assert result.returncode and not bad.exists()
        bad.write_bytes(b"existing")
        result = subprocess.run([binary, "rvz", iso, bad], capture_output=True)
        assert result.returncode and bad.read_bytes() == b"existing"
        print("Verified byte-for-byte CSO, CD and DVD CHD, GameCube and Wii RVZ, and failed-output handling.")


if __name__ == "__main__":
    main(sys.argv[1])
