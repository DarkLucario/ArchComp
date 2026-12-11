"""Usage: python differential.py C_REFERENCE RUST_PROBE WORK_DIRECTORY"""
from pathlib import Path
import random
import subprocess
import sys

reference, probe, folder = sys.argv[1:]
folder = Path(folder)
folder.mkdir(parents=True, exist_ok=True)
rng = random.Random(74219)
cases = [b'', b'a', b'aa', b'ab', b'aaa', b'abab', b'a'*8192,
         bytes(range(256))*32, b'abacabadabacaba'*512]
for n in [3, 17, 255, 1023, 65535]:
    for alphabet in [2, 17, 256]:
        cases.append(bytes(rng.randrange(alphabet) for _ in range(n)))
count = 0
for i, data in enumerate(cases):
    source = folder / 'input.bin'
    source.write_bytes(data)
    for mode in ['range', 'radix']:
        for depth in ([4, 8, 16, 32, 64, 128, 254] if mode == 'radix' else [4]):
            args = [mode, str(source), str(depth)]
            expected = subprocess.check_output([reference, *args])
            actual = subprocess.check_output([probe, *args])
            if expected != actual:
                (folder/'expected.bin').write_bytes(expected)
                (folder/'actual.bin').write_bytes(actual)
                raise SystemExit(f'MISMATCH case={i} length={len(data)} {mode=} {depth=}')
            count += 1
print(f'PASS: {count} upstream C / Rust comparisons, {len(cases)} corpora')
