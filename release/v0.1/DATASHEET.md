# ArchComp v0.1 compression datasheet

Sizes in bytes. A negative percentage means ArchComp's file is smaller than the standard tool's.

| Format | Sample | Uncompressed | Standard tool, usual settings | Standard tool, strongest tested | ArchComp v0.1 | vs. usual | vs. strongest |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| CSO | PSP disc | 4,194,304 | 1,453,518 | 1,435,884 | 1,436,664 | −1.16% | +0.05% |
| CHD (CD) | CD data track | 19,267,584 | 5,672,824 | 5,222,727 | 7,987,936 | +40.81% | +52.95% |
| CHD (CD) | CD audio track | 10,584,000 | 5,737,570 | 5,728,618 | 8,825,585 | +53.82% | +54.06% |
| CHD (DVD) | DVD disc | 67,108,864 | 21,130,758 | 15,162,284 | 15,177,120 | −28.18% | +0.10% |
| RVZ | GameCube disc without padding | 33,587,200 | 11,653,220 | 8,944,032 | 8,589,778 | −26.29% | −3.96% |
| RVZ | GameCube disc, one third padding | 50,364,416 | 11,690,124 | 8,980,152 | 25,368,750 | +117.01% | +182.50% |
| ZIP | Cartridge ROM | 4,194,304 | 1,739,642 | 1,633,075 | 1,622,969 | −6.71% | −0.62% |
| 7z | Four ROM revisions | 16,777,216 | 2,063,724 | 2,061,635 | 2,061,257 | −0.12% | −0.02% |

## What the results show

- **DVD CHD, RVZ without padding, and ZIP** are smaller than the usual settings give. RVZ and ZIP also beat the
  strongest settings tested.
- **CSO and 7z** are about 1% and 0.1% smaller than the usual settings, and level with the strongest.
- **CD CHD is larger than `chdman`.** ArchComp stores the error-correction bytes of data sectors, which `chdman`
  leaves out and regenerates. It also has no FLAC codec for audio tracks.
- **RVZ is much larger when a disc contains padding.** Dolphin recognizes the pseudorandom padding on GameCube and
  Wii discs and stores only its seed. ArchComp stores the padding itself. It also does not decrypt Wii partitions,
  so expect little compression on retail Wii discs. No Wii disc was measured.

The first published build of the encoders (`f77747c`) produced the same sizes for every sample.

## Method

| Format | Usual settings | Strongest tested |
| --- | --- | --- |
| CSO | maxcso 1.13.0 `--fast` | maxcso `--use-zopfli` |
| CHD (CD) | chdman 0.264 `createcd` | `createcd -hs 78336` |
| CHD (DVD) | chdman 0.264 `createdvd` | `createdvd -hs 262144` |
| RVZ | dolphin-tool 2409, Zstandard 5, 128 KiB blocks | LZMA2 9, 2 MiB blocks |
| ZIP | Info-ZIP 3.0 | 7-Zip `-tzip -mx9 -mfb258 -mpass15` |
| 7z | 7-Zip defaults | 7-Zip `-mx9` |

The samples are generated, not real games. Their data comes from the uncompressed `node-v22.11.0-linux-x64.tar`,
laid out with real CD sector structure, synthesized audio, or GameCube-style padding. Real games will give
different sizes. Every output was decoded and matched its input: CHD with chdman, RVZ with dolphin-tool,
ZIP and 7z with 7-Zip, and CSO with the Python decoder in `tests/roundtrip.py`.

[`datasheet.csv`](datasheet.csv) has the same figures. To reproduce them, run
[`tests/compare_tools.py`](../../tests/compare_tools.py).
