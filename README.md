# ArchComp

ArchComp losslessly compresses ROMs and disc images into formats that emulators can read directly.
It has an Android app and a command-line tool, both built on the same Rust encoders.

| Input | Output | CLI format |
| --- | --- | --- |
| PSP ISO | CSO | `cso` |
| CD image, CUE + BIN | CHD v5 | `chd-cd` |
| DVD image, ISO | CHD v5 | `chd-dvd` |
| GameCube or Wii ISO | RVZ | `rvz` |
| ROM or ZIP | ZIP | `zip` |
| Up to 128 ROMs | Solid 7z | `7z` |

Source files are never changed. Keep them until you have checked the output in your emulator.

## Command line

Install a recent stable [Rust toolchain](https://rustup.rs), then build:

```bash
cargo build --release --locked
```

The arguments are a format, an input and an output that does not exist yet:

```bash
target/release/rom-compressor-cli chd-dvd game.iso game.chd
```

For `7z`, the input can also be a folder that holds only regular files. The output must be outside it.

## Android

The app supports arm64 devices with Android 8.0 or later. Building needs Windows with PowerShell 7,
Android SDK platform 36, build-tools 36.0.0, NDK 27.2.12479018, a JDK, Python 3,
[`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk) and the Rust target `aarch64-linux-android`.

```powershell
./build.ps1
```

This writes `build/ArchComp.apk`. The script signs it with a debug key that it creates at
`build/debug.keystore`. Android accepts an update only if it is signed with the same key.

The built v0.2.1 app is [`release/v0.2.1/ArchComp-0.2.1.apk`](release/v0.2.1/ArchComp-0.2.1.apk).

**Installation:** v0.2.1 uses a different signing key. Android cannot install it over v0.1 or v0.2. Keep your current installation if you need to preserve app data.

## Compression results

v0.2 against the strongest settings tested of each format's standard tool, on the same samples and machine:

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

Sizes are in bytes. The samples are generated, not real games, and small gaps in the single-run times mean little. The
[v0.2 datasheet](release/v0.2/DATASHEET.md) has the method, and the tools' usual settings, which are often much faster
but give larger files.

## Limits

- CUE sheets need local `BINARY` tracks with a single `INDEX 01` each. Sheets with `INDEX 00`,
  `PREGAP` or `FLAGS` are rejected, so convert those with `chdman`.
- CSO, DVD and RVZ inputs can be up to about 16 GiB. CD images can be up to 2 GiB.
- Wii partitions are stored encrypted, so retail Wii discs compress very little. Dolphin decrypts them first, which
  needs Nintendo's key.
- CHD and RVZ use large blocks to save space. If a game loads slowly, convert it with smaller blocks in `chdman` or
  Dolphin.
- Recompressing a ZIP keeps the names and contents of its entries, but can drop timestamps and comments.

## Project layout

| Path | Contents |
| --- | --- |
| `src/lib.rs` | Public API: picks the encoder for each format |
| `src/formats/` | One module per container: `cso`, `chd/`, `rvz/`, `zip/` and `sevenz` |
| `src/deflate/` | Near-optimal Deflate encoder, used by CSO and ZIP |
| `src/lzma.rs` | LZMA settings, used by CHD, RVZ and 7z |
| `src/output.rs`, `progress.rs`, `workers.rs` | Output files, progress reports and the shared thread pool |
| `src/android.rs` | JNI entry points, matched by `NativeEncoder.java` |
| `android/java/` | App code; `MainActivity` and `RomsBatchService` share `BatchRunner` and `RomCompressor` |
| `tests/` | CLI regression tests, an independent decoder, a comparison with standard tools, and on-device benchmarks in `android/` |
| `release/` | Built app, checksums and datasheet for each release |
| `docs/` | [Compression design and measurements](docs/compression-findings.md) |

## Tests

```bash
cargo test --locked
```

These decode ZIP and 7z output with separate libraries. The round-trip suite decodes every disc format in Python,
without using the Rust code:

```bash
python tests/roundtrip.py target/release/rom-compressor-cli
```

## License

[MIT](LICENSE). The Rust dependencies listed in `Cargo.toml` keep their own licenses.
