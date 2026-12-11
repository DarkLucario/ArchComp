"""Usage: python differential_streams.py RUST_PROBE C_ENCODER C_DECODER WORK_DIR [--require-identical]

The safe rewrite deliberately changes parse tie-breaking and worker boundaries.
Decode equality is mandatory; bitstream identity is an optional legacy check.
"""
import lzma
from pathlib import Path
import random
import subprocess
import sys
import time

rust, reference, decoder, directory=sys.argv[1:5]
directory=Path(directory);directory.mkdir(parents=True,exist_ok=True)
rng=random.Random(89234)
random_data=rng.randbytes(80000)
cases=[b'',b'a',b'aa',bytes(range(256))*32,b'A'*70000,
       random_data,random_data+b'archive data\n'*8000+random_data,
       (b'Archbox FastLZMA2 port\n'*8192+rng.randbytes(65536))*10]
started=time.monotonic();count=0;different=0;rust_seconds=0.;c_seconds=0.;rust_bytes=0;c_bytes=0
for i,data in enumerate(cases):
    source=directory/'input.bin';source.write_bytes(data)
    for level in range(1,11):
        for threads in ([1,2,4,6,8,16] if i in [5,7] else [1,4]):
            args=[str(source),str(level),str(threads),str(1<<20)]
            begin=time.monotonic();expected=subprocess.check_output([reference,*args]);c_seconds+=time.monotonic()-begin
            begin=time.monotonic();actual=subprocess.check_output([rust,*args]);rust_seconds+=time.monotonic()-begin
            rust_bytes+=len(actual);c_bytes+=len(expected)
            raw=directory/'compressed.lzma2';raw.write_bytes(actual)
            decoded=subprocess.check_output([decoder,str(raw),str(len(data))])
            other=lzma.decompress(actual,format=lzma.FORMAT_RAW,
                filters=[{'id':lzma.FILTER_LZMA2,'dict_size':1<<20}])
            assert decoded==data==other,(i,level,threads,'decode mismatch')
            if actual!=expected:
                different+=1
            count+=1
    print(f'case {i}: {len(data)} bytes passed',flush=True)
print(f'{count} streams decoded by two independent implementations; {different} byte differences versus upstream; {time.monotonic()-started:.2f}s')
print(f'Encoded bytes: Rust {rust_bytes}, C {c_bytes}; probe elapsed seconds: Rust {rust_seconds:.2f}, C {c_seconds:.2f}')
if different and '--require-identical' in sys.argv:raise SystemExit(1)
