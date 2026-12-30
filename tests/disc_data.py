"""Generators and decoders for disc data that the containers rebuild instead of storing."""

SYNC = b"\0" + b"\xff" * 10 + b"\0"
PADDING_BLOCK = 0x8000


def _gf_tables():
    forward, back = [0] * 256, [0] * 256
    for i in range(256):
        doubled = (i << 1) ^ (0x11D if i & 0x80 else 0)
        forward[i], back[i ^ doubled] = doubled, i
    return forward, back


FORWARD, BACK = _gf_tables()


def _crc_table(polynomial, width):
    top = 1 << (width - 1)
    table = []
    for i in range(256):
        value = i << (width - 8)
        for _ in range(8):
            value = (value << 1 ^ polynomial if value & top else value << 1) & ((1 << width) - 1)
        table.append(value)
    return table


CRC8, CRC16 = _crc_table(0x07, 8), _crc_table(0x8005, 16)


def add_ecc(sector):
    """Fill in the P and Q parity of a 2352-byte bytearray. Mode 2 parity ignores the address."""
    source = bytes(4) + sector[16:2076] if sector[15] == 2 else bytes(sector[12:2076])
    for majors, minors, multiplier, step, target in ((86, 24, 2, 86, 2076), (52, 43, 86, 88, 2248)):
        for major in range(majors):
            index = (major >> 1) * multiplier + (major & 1)
            a = b = 0
            for _ in range(minors):
                a, b = FORWARD[a ^ source[index]], b ^ source[index]
                index = (index + step) % (majors * minors)
            a = BACK[FORWARD[a] ^ b]
            sector[target + major], sector[target + major + majors] = a, a ^ b
        source += bytes(sector[2076:2248])


def restore_sector(sector):
    """Undo CHD's removal of the sync header and parity."""
    sector = bytearray(sector)
    sector[:12] = SYNC
    add_ecc(sector)
    return bytes(sector)


def padding_block(seed):
    """Expand 17 words to one 32 KiB block of GameCube and Wii disc padding."""
    x = list(seed)
    for i in range(17, 521):
        x.append((x[i - 17] << 23 ^ x[i - 16] >> 9 ^ x[i - 1]) & 0xFFFFFFFF)
    x = [(word & 0xFF00FFFF) | (word >> 2 & 0x00FF0000) for word in x]
    for i in range(521, 5 * 521 + PADDING_BLOCK // 4):
        x.append(x[i - 521] ^ x[i - 32])
    return b"".join(word.to_bytes(4, "big") for word in x[4 * 521:4 * 521 + PADDING_BLOCK // 4])


def unpack_rvz(data, disc_offset):
    out, position = bytearray(), 0
    while position < len(data):
        field = int.from_bytes(data[position:position + 4], "big")
        size, position = field & 0x7FFFFFFF, position + 4
        if field & 0x80000000:
            seed = [int.from_bytes(data[position + i:position + i + 4], "big") for i in range(0, 68, 4)]
            start = (disc_offset + len(out)) % PADDING_BLOCK
            assert start + size <= PADDING_BLOCK
            out += padding_block(seed)[start:start + size]
            position += 68
        else:
            out += data[position:position + size]
            position += size
    assert position == len(data)
    return bytes(out)


class _Bits:
    def __init__(self, data):
        self.data, self.position = data, 0

    def read(self, count):
        end = self.position + count
        first, last = self.position // 8, (end + 7) // 8
        value = int.from_bytes(self.data[first:last], "big") >> (last * 8 - end)
        self.position = end
        return value & ((1 << count) - 1)

    def signed(self, count):
        value = self.read(count)
        return value - (1 << count) if count and value >> (count - 1) else value

    def unary(self):
        count = 0
        while not self.read(1):
            count += 1
        return count


def _flac_subframe(bits, size, depth):
    assert bits.read(1) == 0
    kind = bits.read(6)
    wasted = bits.unary() + 1 if bits.read(1) else 0
    depth -= wasted
    if kind == 0:
        samples = [bits.signed(depth)] * size
    elif kind == 1:
        samples = [bits.signed(depth) for _ in range(size)]
    else:
        order = kind - 8 if kind < 32 else kind - 31
        samples = [bits.signed(depth) for _ in range(order)]
        if kind < 32:
            shift, weights = 0, [(), (1,), (2, -1), (3, -3, 1), (4, -6, 4, -1)][order]
        else:
            precision, shift = bits.read(4) + 1, bits.signed(5)
            weights = [bits.signed(precision) for _ in range(order)]
        width = 4 + bits.read(2)
        partitions = 1 << bits.read(4)
        for partition in range(partitions):
            parameter = bits.read(width)
            count = size // partitions - (order if partition == 0 else 0)
            raw = bits.read(5) if parameter == (1 << width) - 1 else None
            for _ in range(count):
                if raw is None:
                    value = bits.unary() << parameter | (bits.read(parameter) if parameter else 0)
                    value = value >> 1 ^ -(value & 1)
                else:
                    value = bits.signed(raw) if raw else 0
                predicted = sum(weight * samples[-1 - i] for i, weight in enumerate(weights)) >> shift
                samples.append(value + predicted)
    return [sample << wasted for sample in samples]


def _crc(table, width, data):
    value = 0
    for byte in data:
        value = (value << 8 & ((1 << width) - 1)) ^ table[(value >> (width - 8)) ^ byte]
    return value


def decode_flac_frames(data, length):
    """Decode headerless 16-bit stereo frames to big-endian samples. Also return the bytes used."""
    bits, out = _Bits(data), bytearray()
    while len(out) < length:
        start = bits.position // 8
        assert bits.read(15) == 0b111111111111100
        bits.read(1)
        size_code, rate_code, channels, depth_code = bits.read(4), bits.read(4), bits.read(4), bits.read(3)
        bits.read(1)
        first = bits.read(8)
        while first & 0x40 and first & 0x80:
            bits.read(8)
            first = (first << 1 & 0x7F) | 0x80
        if size_code in (6, 7):
            size = bits.read(8 if size_code == 6 else 16) + 1
        else:
            size = 192 if size_code == 1 else 576 << size_code - 2 if size_code < 6 else 256 << size_code - 8
        assert depth_code in (0, 4) and rate_code < 12
        header_end = bits.position // 8
        assert bits.read(8) == _crc(CRC8, 8, data[start:header_end])
        left = _flac_subframe(bits, size, 17 if channels == 9 else 16)
        right = _flac_subframe(bits, size, 17 if channels in (8, 10) else 16)
        if channels == 8:
            right = [a - b for a, b in zip(left, right)]
        elif channels == 9:
            left = [a + b for a, b in zip(left, right)]
        elif channels == 10:
            pairs = [((mid << 1 | side & 1), side) for mid, side in zip(left, right)]
            left, right = [(m + s) >> 1 for m, s in pairs], [(m - s) >> 1 for m, s in pairs]
        else:
            assert channels == 1
        bits.position = (bits.position + 7) // 8 * 8
        end = bits.position // 8
        assert bits.read(16) == _crc(CRC16, 16, data[start:end])
        for pair in zip(left, right):
            for sample in pair:
                out += sample.to_bytes(2, "big", signed=True)
    assert len(out) == length
    return bytes(out), bits.position // 8
