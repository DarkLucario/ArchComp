# ArchComp v0.2 compression datasheet

v0.2 makes smaller files than the standard tools on every sample, at both their usual and their strongest settings
tested. It is faster than the strongest settings on four of the eight samples. The output is lossless.

Sizes are in bytes, and a negative size change means that v0.2 is smaller. Times are single runs on a 4-core x86-64
Linux machine, one conversion at a time, so treat small gaps as equal.

## v0.2 against the strongest standard-tool settings

| Format | Sample | Tool | Standard size | v0.2 size | Size change | Standard time | v0.2 time | Speed | Decoded correctly |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| CSO | PSP disc | maxcso | 1,435,884 | 1,434,123 | −0.12% | 23.45 s | 2.87 s | 8.2× faster | Both |
| CHD (CD) | CD data track | chdman | 5,222,727 | 5,050,852 | −3.29% | 2.19 s | 1.45 s | 1.5× faster | Both |
| CHD (CD) | CD audio track | chdman | 5,728,618 | 5,726,886 | −0.03% | 0.60 s | 0.87 s | 1.4× slower | Both |
| CHD (DVD) | DVD disc | chdman | 15,162,284 | 14,773,071 | −2.57% | 6.30 s | 3.48 s | 1.8× faster | Both |
| RVZ | GameCube disc without padding | Dolphin | 8,944,032 | 8,666,466 | −3.10% | 3.45 s | 4.62 s | 1.3× slower | Both |
| RVZ | GameCube disc, one third padding | Dolphin | 8,980,152 | 8,702,277 | −3.09% | 3.65 s | 4.67 s | 1.3× slower | Both |
| ZIP | Cartridge ROM | 7-Zip | 1,633,075 | 1,620,669 | −0.76% | 7.59 s | 4.64 s | 1.6× faster | Both |
| 7z | Four ROM revisions | 7-Zip | 2,061,636 | 2,055,649 | −0.29% | 2.29 s | 5.98 s | 2.6× slower | Both |

The margins for CD audio, CSO and 7z are below 0.3%, so expect real games to land on either side of the standard tool
by a similar amount.

## v0.2 against the usual standard-tool settings

These settings favor speed. Info-ZIP is the usual ZIP tool here.

| Format | Sample | Standard size | v0.2 size | Size change | Standard time | v0.2 time | Speed | Decoded correctly |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| CSO | PSP disc | 1,453,518 | 1,434,123 | −1.33% | 0.08 s | 2.87 s | 35.9× slower | Both |
| CHD (CD) | CD data track | 5,672,824 | 5,050,852 | −10.96% | 1.89 s | 1.45 s | 1.3× faster | Both |
| CHD (CD) | CD audio track | 5,737,570 | 5,726,886 | −0.19% | 0.46 s | 0.87 s | 1.9× slower | Both |
| CHD (DVD) | DVD disc | 21,130,758 | 14,773,071 | −30.09% | 4.76 s | 3.48 s | 1.4× faster | Both |
| RVZ | GameCube disc without padding | 11,653,220 | 8,666,466 | −25.63% | 0.18 s | 4.62 s | 25.7× slower | Both |
| RVZ | GameCube disc, one third padding | 11,690,124 | 8,702,277 | −25.56% | 0.14 s | 4.67 s | 33.4× slower | Both |
| ZIP | Cartridge ROM | 1,739,642 | 1,620,669 | −6.84% | 0.21 s | 4.64 s | 22.1× slower | Both |
| 7z | Four ROM revisions | 2,063,725 | 2,055,649 | −0.39% | 1.83 s | 5.98 s | 3.3× slower | Both |

## With equal block sizes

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

## v0.2 against v0.1

| Format | Sample | v0.1 size | v0.2 size | Size change | v0.1 time | v0.2 time |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| CSO | PSP disc | 1,436,664 | 1,434,123 | −0.18% | 23.65 s | 2.87 s |
| CHD (CD) | CD data track | 7,987,936 | 5,050,852 | −36.77% | 3.26 s | 1.45 s |
| CHD (CD) | CD audio track | 8,825,585 | 5,726,886 | −35.11% | 0.85 s | 0.87 s |
| CHD (DVD) | DVD disc | 15,177,120 | 14,773,071 | −2.66% | 5.36 s | 3.48 s |
| RVZ | GameCube disc without padding | 8,589,778 | 8,666,466 | +0.89% | 10.75 s | 4.62 s |
| RVZ | GameCube disc, one third padding | 25,368,750 | 8,702,277 | −65.70% | 10.85 s | 4.67 s |
| ZIP | Cartridge ROM | 1,622,969 | 1,620,669 | −0.14% | 35.33 s | 4.64 s |
| 7z | Four ROM revisions | 2,061,256 | 2,055,649 | −0.27% | 8.06 s | 5.98 s |

RVZ without padding is slightly larger than in v0.1, because its blocks are half as big. That halves the memory it needs.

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

[`datasheet.csv`](datasheet.csv) has the
figures of every table except the equal-block one, along with the uncompressed sizes. To reproduce them, run
[`tests/compare_tools.py`](../../tests/compare_tools.py).
