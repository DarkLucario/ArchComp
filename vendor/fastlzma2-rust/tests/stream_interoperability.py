"""Independently decode the safe streaming prototype with Python's liblzma.

Usage: python tests/stream_interoperability.py PATH_TO_STREAM_PROBE
Temporary input/output files are removed automatically.
"""
import lzma
import random
import subprocess
import sys
import tempfile
from pathlib import Path

probe = Path(sys.argv[1]).resolve()
rng = random.Random(0xF12)
corpora = [b'', b'a', bytes(range(256))*400, b'archive data\0'*10000,
           rng.randbytes(100003), rng.randbytes(70000)+b'x'*130000]
count = 0
scratch = Path(__file__).resolve().parents[1]/'target'/'interop'
scratch.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(prefix='fl2-safe-', dir=scratch) as tmp:
    root = Path(tmp)
    for data in corpora:
        (root/'input').write_bytes(data)
        for block in [4096, 16384, 65536]:
            baseline = None
            for workers in [1, 2, 4, 6, 8, 16]:
                subprocess.run([str(probe), str(root/'input'), str(root/'output'),
                                str(block), str(workers)], check=True)
                encoded = (root/'output').read_bytes()
                decoder = lzma.LZMADecompressor(format=lzma.FORMAT_RAW,
                    filters=[{'id': lzma.FILTER_LZMA2, 'dict_size': block}])
                decoded = decoder.decompress(encoded)
                assert decoded == data and decoder.eof and not decoder.unused_data
                if baseline is None:
                    baseline = encoded
                else:
                    assert encoded == baseline
                count += 1
print(f'{count} safe streaming outputs independently decoded; deterministic across all worker counts')
