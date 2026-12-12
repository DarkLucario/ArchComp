"""Usage: python interoperability.py RUST_PROBE UPSTREAM_DECODER WORK_DIRECTORY
Validates raw LZMA2 using upstream FastLZMA2 and Python's independent liblzma.
"""
import lzma
from pathlib import Path
import random
import subprocess
import sys
import time

probe, decoder, directory = sys.argv[1:]
directory = Path(directory)
directory.mkdir(parents=True, exist_ok=True)
rng = random.Random(481516)
random_data = rng.randbytes(220000)
cases = [b'', b'a', b'aa', b'ab', b'abc', bytes(range(256)),
         b'a'*65536, b'ab'*32769, random_data,
         random_data+b'A'*220000+random_data,
         b'Archbox FastLZMA2 Rust interoperability\n'*60000]
count = 0
begin=time.monotonic()
for i, original in enumerate(cases):
    (directory/'input.bin').write_bytes(original)
    for depth in [6, 14, 26, 42, 64, 128, 254]:
        raw = subprocess.check_output([probe,'encode',str(directory/'input.bin'),str(depth)])
        path=directory/'compressed.lzma2'
        path.write_bytes(raw)
        upstream = subprocess.check_output([decoder,str(path),str(len(original))])
        other = lzma.decompress(raw,format=lzma.FORMAT_RAW,
            filters=[{'id':lzma.FILTER_LZMA2,'dict_size':128<<20}])
        assert upstream == original == other,(i,depth)
        count+=1
    print(f'case {i}: {len(original)} bytes passed',flush=True)
print(f'PASS: {count} streams, two independent decoders, {time.monotonic()-begin:.2f}s')
