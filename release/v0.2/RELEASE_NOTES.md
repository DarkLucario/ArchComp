AutoComp compresses ROMs and disc images losslessly to CSO, CHD, RVZ, ZIP and 7z, on Android and from the command line.

**New in v0.2**
- Smaller files than the strongest standard-tool settings tested, on all eight datasheet samples (0.03% to 3.3% smaller).
- CD images drop rebuildable error-correction data and compress audio with FLAC.
- GameCube and Wii disc padding is stored as seeds, so padded discs are about a third of their v0.1 size.
- CSO and ZIP compress 7 to 8 times faster than in v0.1.
- MIT license.

**v0.2 against the strongest standard-tool settings tested** (sizes in bytes)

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

**Before you install**
- Needs an arm64 device with Android 8.0 or later. The app has not been tested on a device yet.
- The results come from generated samples, not real games. Keep your originals until you have checked the output in your emulator.
- Wii partitions stay encrypted, so retail Wii discs compress very little.
- The app is signed with a debug key.

See the [datasheet](https://github.com/DarkLucario/ArchComp/blob/main/release/v0.2/DATASHEET.md) for the method and the tools' faster usual settings, and the [changelog](https://github.com/DarkLucario/ArchComp/blob/main/CHANGELOG.md).
