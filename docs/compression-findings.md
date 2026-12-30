# Compression design and measurements

All encoders are lossless. The [v0.2 datasheet](../release/v0.2/DATASHEET.md) has the current sizes and times. This page
explains the choices behind them.

## Deflate (CSO and ZIP)

`src/deflate/` finds the shortest distance for every match length once and caches it. It then parses each block along
its cheapest path several times, taking symbol costs from the previous parse. Zopfli works the same way, but repeats much
of the search, which made it about 8 times slower here. When the parse settles, the costs are disturbed to look for a
better result.

- CSO compresses each 2048-byte sector alone and checks every possible match.
- ZIP splits a file into 512 KiB segments, which workers compress in parallel. Each segment can refer to the 32 KiB before
  it, and the segments join at bit level into one normal Deflate stream.
- A run whose match has the maximum length of 258 is taken at once. This keeps zero-filled ROM padding fast.

## CHD

- Hunks are 64 CD frames (156,672 bytes) or 512 KiB for DVD. Growing DVD hunks from 256 KiB to 512 KiB saved 2.8% on the
  datasheet sample, and 1 MiB would save another 2.5%. A reader must decode a whole hunk for any read, so 512 KiB is a
  compromise.
- CD sectors with intact sync and parity bytes are stored without them, as CHD readers rebuild them. A damaged sector is
  stored whole.
- Audio hunks try six FLAC predictor settings for each frame. LZMA is skipped if FLAC is far smaller than Deflate.
- A hunk that equals any earlier hunk becomes a reference to it. Equality is a SHA-1 match, the hash that CHD itself uses.
- CHD fixes the LZMA literal model, so only the match finder can be tuned there.

## RVZ

- Groups are 8 MiB of LZMA2. On the datasheet sample, 16 MiB groups were 1% smaller but took twice as long and twice the
  memory. The [format notes](https://github.com/dolphin-emu/dolphin/blob/master/docs/WiaAndRvz.md) allow sizes above 2 MiB
  in multiples of 2 MiB.
- Unused space on GameCube and Wii discs comes from a lagged Fibonacci generator that restarts every 32 KiB.
  `rvz/padding.rs` recognizes its output, runs it backwards and stores the 68-byte seed.
- Wii partitions stay encrypted. Decrypting them needs Nintendo's key, which this project does not include.

## 7z

One solid LZMA2 stream with a dictionary of up to 32 MiB. Two literal models are tried at the same time, and the smaller
archive is kept.

## LZMA settings

Matches longer than 64 bytes and searches deeper than 32 steps changed sizes by at most 0.4% on the samples, and took
up to 57% more time.

## Parallel work

One pool of at most five workers serves every conversion. Each worker takes the next hunk, sector group or segment when it
is free, and results are written in order. The output does not depend on the number of workers.

## Device benchmark across all six formats

These figures predate v0.1 and its later encoder changes. Nothing has been measured on a device since.

The original release (`f77747c`) and current Android CLIs ran on an arm64 Android handheld with the same generated fixture per format. Both builds used CPU affinity mask `f8` (cores 3–7). The one-worker control used the current binary pinned to core 7 (`80`). Each configuration ran twice per format, with run order reversed on the second trial. The times are mean elapsed seconds for encoding and writing with the input already on the device. Android file picking and staging are excluded. Another compression was running on the device during the benchmark.

| Format | Original release | Current, 1 worker | Current, up to 5 workers | Speed vs. original | Output bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| CSO | 18.85 s | 18.84 s | 9.50 s | 1.99× | 277,810 |
| CD CHD | 1.47 s | 1.46 s | 0.56 s | 2.64× | 1,809,786 |
| DVD CHD | 1.48 s | 1.49 s | 0.63 s | 2.36× | 3,675,751 |
| RVZ | 26.32 s | 25.23 s | 7.87 s | 3.34× | 1,323,882 |
| ZIP | 3.09 s | 3.13 s | 3.11 s | 0.99× | 1,573,880 |
| Solid 7z | 3.50 s | 3.60 s | 3.46 s | 1.01× | 659,746 |

All 36 outputs decoded to bytes identical to their inputs. For each format the six compressed outputs also had identical SHA-256 hashes. ZIP and solid 7z showed no clear speed change in these trials. The repeated RVZ test used the same 80 MiB fixture and produced the same hash as the first benchmark. It was 3.20× faster with five workers than with one in this repeat, compared with about 2.9× in the first benchmark.

The runner is `tests/android/benchmark.py`. It writes the raw trial times, sizes and SHA-256 hashes to the path given by `--report`.

## Direct ISO read experiment

A separate Android probe compared copying an ISO into app storage with handing the Rust RVZ encoder an open, seekable file descriptor. Each path ran twice per fixture, with order reversed on the second trial. The test provider used local files in the probe's storage. The timings include encoding and writing the temporary RVZ, with Android's file picker and final destination export excluded.

| Generated GameCube ISO | Copy preparation | Direct preparation | Copy + encode | Direct + encode |
| --- | ---: | ---: | ---: | ---: |
| 80 MiB, repeated data | 36.93 ms | 0.34 ms | 7.37 s | 7.22 s |
| 256 MiB, sparse | 137.73 ms | 0.26 ms | 4.01 s | 3.82 s |

The direct path saved a temporary input copy of the full ISO size. All staged and direct RVZ files for each fixture had matching SHA-256 hashes, and the independent decoder reproduced the source byte for byte. A pipe and an asset with a nonzero start offset were both rejected for direct access and decoded byte for byte after falling back to the copy path. An invalid ISO failed without leaving an output.

These results cover two generated files and a controlled Android content provider, so they do not measure performance through the system file picker, actual USB or SD storage, or cloud-backed providers. The descriptor entry point is enabled only for the separate probe build. Build it with `./build.ps1 -DirectReadProbe` and run it with `tests/android/direct_read_probe.py`, which writes the device transcript and integrity results to the path given by `--report`.
