# ArchComp v0.2 compression datasheet

Every format is smaller than the strongest standard-tool result in the v0.1 datasheet, and none is meaningfully slower than in v0.1.
The output is lossless.

## Size

Sizes in bytes. A negative percentage means that v0.2 is smaller.

| Format | Sample | Uncompressed | Standard tool, usual | Standard tool, strongest | v0.1 | v0.2 | vs. usual | vs. strongest |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| CSO | PSP disc | 4,194,304 | 1,453,518 | 1,435,884 | 1,436,664 | 1,434,123 | −1.33% | −0.12% |
| CHD (CD) | CD data track | 19,267,584 | 5,672,824 | 5,222,727 | 7,987,936 | 5,050,852 | −10.96% | −3.29% |
| CHD (CD) | CD audio track | 10,584,000 | 5,737,570 | 5,728,618 | 8,825,585 | 5,726,886 | −0.19% | −0.03% |
| CHD (DVD) | DVD disc | 67,108,864 | 21,130,758 | 15,162,284 | 15,177,120 | 14,773,071 | −30.09% | −2.57% |
| RVZ | GameCube disc without padding | 33,587,200 | 11,653,220 | 8,944,032 | 8,589,778 | 8,666,466 | −25.63% | −3.10% |
| RVZ | GameCube disc, one third padding | 50,364,416 | 11,690,124 | 8,980,152 | 25,368,750 | 8,702,277 | −25.56% | −3.09% |
| ZIP | Cartridge ROM | 4,194,304 | 1,739,642 | 1,633,075 | 1,622,969 | 1,620,669 | −6.84% | −0.76% |
| 7z | Four ROM revisions | 16,777,216 | 2,063,724 | 2,061,635 | 2,061,246 | 2,055,649 | −0.39% | −0.29% |

The margins for CD audio, CSO and 7z are below 0.3%. All these tools are close to the limit of their formats, so
expect real games to land on either side of the standard tool by a similar amount.

### With equal block sizes

ArchComp uses larger CHD and RVZ blocks than the standard-tool runs above, and larger blocks compress better. These are
the standard tools at ArchComp's block sizes:

| Sample | Block | Standard tool | ArchComp v0.2 | Difference |
| --- | ---: | ---: | ---: | ---: |
| CD data track | 156,672 | 5,035,042 | 5,050,852 | +0.31% |
| CD audio track | 156,672 | 5,727,358 | 5,726,886 | −0.01% |
| DVD disc | 524,288 | 14,738,591 | 14,773,071 | +0.23% |
| GameCube disc without padding | 8,388,608 | 8,708,416 | 8,666,466 | −0.48% |

An emulator has to decode a whole block to read any part of it, so larger blocks can make loading slower on weak
devices.

## Speed

Seconds to compress each sample on a 4-core x86-64 Linux machine, one conversion at a time.

| Format | Sample | v0.1 | v0.2 | Speedup |
| --- | --- | ---: | ---: | ---: |
| CSO | PSP disc | 23.28 s | 2.82 s | 8.3× |
| CHD (CD) | CD data track | 3.39 s | 1.52 s | 2.2× |
| CHD (CD) | CD audio track | 0.81 s | 0.83 s | 1.0× |
| CHD (DVD) | DVD disc | 5.84 s | 3.53 s | 1.7× |
| RVZ | GameCube disc without padding | 11.24 s | 5.02 s | 2.2× |
| RVZ | GameCube disc, one third padding | 11.22 s | 4.78 s | 2.3× |
| ZIP | Cartridge ROM | 33.42 s | 4.66 s | 7.2× |
| 7z | Four ROM revisions | 8.54 s | 5.99 s | 1.4× |

CD audio takes the same time although it now also tries FLAC. RVZ gains less on full-size discs, because v0.1 already
used every core there.

### Against the standard tools

Single runs on the same machine, so treat small gaps as equal. v0.2 beats the strongest settings on four of eight
samples. The usual settings favor speed and are often much faster, but give larger files.

| Format | Sample | Standard tool, usual | Standard tool, strongest | v0.2 |
| --- | --- | ---: | ---: | ---: |
| CSO | PSP disc | 0.07 s | 24.48 s | 2.91 s |
| CHD (CD) | CD data track | 1.88 s | 2.43 s | 1.53 s |
| CHD (CD) | CD audio track | 0.47 s | 0.52 s | 0.93 s |
| CHD (DVD) | DVD disc | 4.89 s | 6.78 s | 4.10 s |
| RVZ | GameCube disc without padding | 0.17 s | 4.46 s | 4.97 s |
| RVZ | GameCube disc, one third padding | 0.15 s | 3.95 s | 5.31 s |
| ZIP | Cartridge ROM | 0.21 s | 7.55 s | 4.68 s |
| 7z | Four ROM revisions | 1.94 s | 2.45 s | 6.79 s |

## Method

| Format | Usual settings | Strongest tested |
| --- | --- | --- |
| CSO | maxcso 1.13.0 `--fast` | maxcso `--use-zopfli` |
| CHD (CD) | chdman 0.264 `createcd` | `createcd -hs 78336` |
| CHD (DVD) | chdman 0.264 `createdvd` | `createdvd -hs 262144` |
| RVZ | dolphin-tool 2409, Zstandard 5, 128 KiB blocks | LZMA2 9, 2 MiB blocks |
| ZIP | Info-ZIP 3.0 | 7-Zip `-tzip -mx9 -mfb258 -mpass15` |
| 7z | 7-Zip defaults | 7-Zip `-mx9` |

The samples are generated, not real games. Their data comes from the uncompressed `node-v22.11.0-linux-x64.tar`, laid
out with real CD sector structure, synthesized audio, or GameCube-style padding. Every output was decoded and matched
its input: CHD with chdman, RVZ with dolphin-tool, ZIP and 7z with 7-Zip, and CSO with the Python decoder in
`tests/roundtrip.py`. No Wii disc was measured. The Android app was built and its signature verified, but it was not
run on a device.

The standard-tool sizes are those of the [v0.1 datasheet](../v0.1/DATASHEET.md). [`datasheet.csv`](datasheet.csv) has
the sizes and the v0.1 and v0.2 times. To reproduce them, run [`tests/compare_tools.py`](../../tests/compare_tools.py).
