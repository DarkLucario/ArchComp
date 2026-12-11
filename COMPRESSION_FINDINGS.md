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

- The Zstandard candidate remains at 256 KiB groups. The LZMA2 candidate now uses 16 MiB groups and up to a 16 MiB dictionary, then the encoder keeps whichever complete RVZ is smaller.
- The larger independent groups allow LZMA2 to match repeated content across a wider span. Dolphin's RVZ specification permits chunk sizes above 2 MiB when they are multiples of 2 MiB; 16 MiB follows that rule. See the [Dolphin WIA/RVZ format notes](https://github.com/dolphin-emu/dolphin/blob/master/docs/WiaAndRvz.md).
- Larger groups increase the amount of data a reader may need to decompress for a random read. This trades seek granularity and memory for compression density.

### Formats left as-is

ZIP, 7z, and CSO were not changed in this pass. Existing code already compares ZIP compression settings and stored output, compares 7z settings, and chooses between several Deflate encodings for CSO sectors. The controlled measurements below showed that these formats were already near their respective floors on the sample inputs.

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
- The round-trip suite passed with the system libzstd DLL configured as ZSTD_LIBRARY.
- cargo build --release --locked succeeded.
- The Android arm64-v8a native release build succeeded with NDK 27.2.

No tests with user-provided ROMs or external emulator applications were run. Keep source images until outputs have been checked in the intended emulator or tool.

