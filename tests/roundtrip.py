"""Decode generated images independently. Set ZSTD_LIBRARY on Python < 3.14."""

import binascii
import bz2
import ctypes
import os
import hashlib
import lzma
import random
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path


try:
    from compression.zstd import decompress as zstd_decompress
except ImportError:
    def zstd_decompress(data, size):
        library = ctypes.CDLL(os.environ['ZSTD_LIBRARY'])
        decode = library.ZSTD_decompress
        decode.argtypes = (ctypes.c_void_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t)
        decode.restype = ctypes.c_size_t
        out = ctypes.create_string_buffer(size)
        assert decode(out, size, data, len(data)) == size
        return out.raw
else:
    _decompress = zstd_decompress

    def zstd_decompress(data, size):
        decoded = _decompress(data)
        assert len(decoded) == size
        return decoded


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
    assert struct.unpack_from(">II4s", data, 8) == (124, 5, b"zlib")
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

        if kind == 0:
            decoded = zlib.decompress(encoded, -15)
        elif kind == 1:
            assert data[20:24] == b"lzma"
            decoded = raw_lzma(encoded, hunk)
        elif kind in (2, 3):
            assert data[16 + kind * 4:20 + kind * 4] == (b"cdzl" if kind == 2 else b"cdlz")
            assert unit == 2448 and hunk == 8 * unit and encoded[0] == 0
            base_end = 3 + be(encoded[1:3])
            sectors = zlib.decompress(encoded[3:base_end], -15) if kind == 2 else raw_lzma(encoded[3:base_end], 8 * 2352)
            subcode = zlib.decompress(encoded[base_end:], -15)
            assert len(sectors) == 8 * 2352 and len(subcode) == 8 * 96
            decoded = b"".join(sectors[i * 2352:(i + 1) * 2352] + subcode[i * 96:(i + 1) * 96] for i in range(8))
        else:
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
    assert disc_type in (1, 2) and codec in (2, 4, 5)
    assert be(header[144:148]) == 0
    raw_count, raw_off, raw_len, group_count, group_off, group_len = struct.unpack_from(">IQIIQI", header, 180)
    assert raw_count == 1
    def decompress(payload, expected_size):
        if codec == 5:
            return zstd_decompress(payload, expected_size)
        if codec == 4:
            assert header[212] == 1
            prop = header[213]
            dictionary = (2 | (prop & 1)) << (prop // 2 + 11)
            return lzma.decompress(payload, lzma.FORMAT_RAW, filters=[{"id": lzma.FILTER_LZMA2, "dict_size": dictionary}])
        return bz2.decompress(payload)

    raw = decompress(data[raw_off:raw_off + raw_len], 24)
    assert struct.unpack(">QQII", raw) == (128, size - 128, 0, group_count)
    groups = decompress(data[group_off:group_off + group_len], group_count * 12)
    assert len(groups) == group_count * 12
    result = bytearray()
    for offset, field, packed in struct.iter_unpack(">III", groups):
        remaining = min(chunk, size - len(result))
        length = field & 0x7FFFFFFF
        assert packed == 0
        block = data[offset * 4:offset * 4 + length]
        if not length:
            block = bytes(remaining)
        elif field & 0x80000000:
            block = decompress(block, remaining)
        assert len(block) == remaining
        result.extend(block)
    result[:128] = header[16:144]
    return result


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

        zero = bytes(16 * 1024)
        bank = rng.randbytes(len(zero))
        repeated = bank + bank + zero + bank + zero + zero + b"test" * 512
        iso.write_bytes(repeated)
        repeated_chd = convert("chd-dvd", iso, "repeated.chd")
        assert len(repeated_chd) < len(bank) * 2
        assert decode_chd(repeated_chd)[0] == repeated

        # Repeated, non-adjacent 256 KiB ranges exercise CHD's bounded
        # cross-hunk reference cache and RVZ's larger LZMA2 groups.
        block = rng.randbytes(256 * 1024)
        repeated_disc = bytearray(block * 64)
        repeated_disc[28:32] = bytes.fromhex("c2339f3d")
        iso.write_bytes(repeated_disc)
        repeated_dvd = convert("chd-dvd", iso, "repeated-large-dvd.chd")
        assert decode_chd(repeated_dvd)[0] == repeated_disc
        assert len(repeated_dvd) < len(repeated_disc) // 10
        repeated_rvz = convert("rvz", iso, "repeated-large.rvz")
        assert decode_rvz(repeated_rvz) == repeated_disc
        assert len(repeated_rvz) < len(repeated_disc) // 50

        cd_block = rng.randbytes(8 * 2352)
        repeated_cd = cd_block * 12
        (root / "Repeated.bin").write_bytes(repeated_cd)
        repeated_cue = root / "repeated.cue"
        repeated_cue.write_text('FILE "Repeated.bin" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n')
        packed_cd = convert("chd-cd", repeated_cue, "repeated-cd.chd")
        decoded_cd, _, _ = decode_chd(packed_cd)
        for group in range(12):
            decoded_sectors = b"".join(
                decoded_cd[(group * 8 + frame) * 2448:(group * 8 + frame) * 2448 + 2352]
                for frame in range(8)
            )
            assert decoded_sectors == cd_block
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
