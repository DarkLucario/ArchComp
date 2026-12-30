# Compression Findings and Changes

## Summary

The encoder changes target repeated data that the previous CHD and RVZ settings did not capture. They are lossless: the changes affect container grouping, back references, and compression settings, not the decoded bytes.

The tests use generated data because this project contains no real ROM, ISO, BIN, CUE, CHD, CSO, RVZ, ZIP, or 7z files. The reported sizes are controlled examples, not predictions for every game image.

## Changes

### DVD and CD CHD

- DVD CHD now compares the existing 16 KiB Deflate encoding against a 256 KiB hunk using LZMA and other available encodings; the smaller complete CHD is retained.
- CHD now keeps a bounded cache of 32 recent nonzero hunks. It emits a CHD self-reference when a hunk exactly matches one in that cache, even when other hunks occur in between. Zero hunks continue to use the existing zero-reference path.
- Hash matches are checked against the full hunk bytes before reuse, so a hash collision cannot cause different data to be substituted.
- The Deflate output buffer now has room for worst-case expansion on larger hunks. The previous fixed 64-byte margin was insufficient at 256 KiB.

### RVZ

- RVZ now uses a single lossless LZMA2 pass with 16 MiB groups and up to a 16 MiB dictionary. The earlier implementation also encoded a complete Zstandard candidate at 256 KiB groups and kept the smaller file. Removing that pass saves a full encode and may produce a larger RVZ for images where Zstandard previously won. The results below were recorded with the earlier comparison enabled.
- The larger independent groups allow LZMA2 to match repeated content across a wider span. Dolphin's RVZ specification permits chunk sizes above 2 MiB when they are multiples of 2 MiB; 16 MiB follows that rule. See the [Dolphin WIA/RVZ format notes](https://github.com/dolphin-emu/dolphin/blob/master/docs/WiaAndRvz.md).
- Larger groups increase the amount of data a reader may need to decompress for a random read. This trades seek granularity and memory for compression density.

### Parallel compression

- Five workers is the standard limit for all compression formats. Every conversion shares the same pool, which uses fewer workers if the process has fewer than five CPUs available.
- RVZ compresses independent 16 MiB groups in parallel. CSO and CD/DVD CHD process groups of sectors or hunks in parallel, with duplicate detection, checksums, and output ordering preserved.
- ZIP and solid 7z compare their two existing compression candidates concurrently. A single archive uses up to two pool workers. The 7z candidates keep their solid histories, and the fast candidate uses one thread within its worker to respect the shared cap.
- Desktop checks decoded and compared all six formats byte for byte, including multiple batches of CSO sectors and RVZ groups, ZIP recompression, and extraction of the solid 7z.
- In the first device benchmark, the Android CLI encoded a generated 80 MiB GameCube fixture with one worker in 26.34 and 25.44 seconds and with five workers in 9.04 and 8.87 seconds. Five workers averaged about 2.9× the throughput. All four RVZ outputs had the same SHA-256 hash.

## Device benchmark across all six formats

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

## Measurements

All comparisons used the same deterministic 16 MiB input made from one random-like 256 KiB block repeated 64 times, with the GameCube signature bytes set for RVZ. “Before” is the project encoder before these changes. Size changes are specific to this input.

| Format | Before | After | Change |
| --- | ---: | ---: | ---: |
| DVD CHD | 16,778,015 B | 524,491 B | 96.87% smaller; about 32.0× smaller |
| RVZ | 4,198,918 B | 265,141 B | 93.69% smaller; about 15.8× smaller |
| 7z | 264,825 B | 264,825 B | No encoder change; 98.42% smaller than input |
| ZIP | 16,777,334 B | 16,777,334 B | No encoder change; 118 B larger than input |
| CSO | 16,810,012 B | 16,810,012 B | No encoder change; 0.20% larger than input |

For CD CHD, a separate track made by repeating an 18,816-byte group 12 times encoded to 19,095 B, a 91.54% reduction from the 225,792 B track. The round-trip test verifies all track-sector bytes.

The 7z output for the repeated-block input is close to the size of its one unique 256 KiB block plus archive overhead. ZIP's Deflate stream cannot refer to matches farther back than its 32 KiB window, and CSO encodes sectors independently, so neither can exploit this sample's 256 KiB repetition interval.

## Incompressible-data floor

A second generated 16 MiB random-like input measured:

| Format | Output size | Overhead over input |
| --- | ---: | ---: |
| DVD CHD | 16,777,535 B | 319 B |
| RVZ | 16,777,557 B | 341 B |
| ZIP | 16,777,334 B | 118 B |
| 7z | 16,778,135 B | 919 B |
| CSO | 16,810,012 B | 32,796 B (index and container overhead) |

These results show that the encoders store high-entropy data instead of expanding it much. Lossless compression cannot halve every possible input: there are more N-byte inputs than shorter byte strings available to encode all of them uniquely. The measurements are evidence for these generated samples, not a proof that every real ROM is incompressible.

## Data-integrity checks

- tests/roundtrip.py independently decodes generated CSO, CD/DVD CHD, and RVZ output and compares decoded bytes with the original input.
- Added regression cases cover non-adjacent repeated 256 KiB DVD hunks, a repeated CD track group, and the RVZ large-group path.
- cargo build --release --locked succeeded.
- The Android arm64-v8a native release build succeeded with NDK 27.2.

- `chdman` 0.264 verified CD and DVD CHD output and extracted bytes identical to the generated sources. 7-Zip tested the solid 7z output.

No tests with real ROMs or emulators were run. Keep source images until outputs have been checked in the intended emulator or tool.

