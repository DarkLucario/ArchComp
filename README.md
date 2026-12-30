# AutoComp

AutoComp losslessly compresses ROMs and disc images into formats that emulators can read directly.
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

This writes `build/AutoComp.apk`. The script signs it with a debug key that it creates at
`build/debug.keystore`. Android accepts an update only if it is signed with the same key.

The built v0.1 app is [`release/v0.1/AutoComp-0.1.0.apk`](release/v0.1/AutoComp-0.1.0.apk).

## Compression results

The [v0.1 datasheet](release/v0.1/DATASHEET.md) compares each format with its usual tool. ArchComp makes smaller
DVD CHD, unpadded RVZ and ZIP files. CD CHD files, and RVZ files of discs with padding, are larger than those from
`chdman` and Dolphin.

## Limits

- CUE sheets need local `BINARY` tracks with a single `INDEX 01` each. Sheets with `INDEX 00`,
  `PREGAP` or `FLAGS` are rejected, so convert those with `chdman`.
- CSO, DVD and RVZ inputs can be up to about 16 GiB. CD images can be up to 2 GiB.
- Recompressing a ZIP keeps the names and contents of its entries, but can drop timestamps and comments.

## Project layout

| Path | Contents |
| --- | --- |
| `src/lib.rs` | Public API and the encoding passes for each format |
| `src/formats/` | One encoder per container: CSO, CHD, RVZ, ZIP and 7z |
| `src/output.rs`, `progress.rs`, `workers.rs`, `deflate.rs` | Infrastructure shared by the encoders |
| `src/android.rs` | JNI entry points, matched by `NativeEncoder.java` |
| `android/java/` | App code; `MainActivity` and `RomsBatchService` share `BatchRunner` and `RomCompressor` |
| `tests/` | CLI regression tests, an independent decoder, a comparison with standard tools, and on-device benchmarks in `android/` |
| `release/` | Built app, checksums and datasheet for each release |
| `vendor/` | Vendored crates and [how they differ from upstream](vendor/README.md) |
| `docs/` | [Compression design and measurements](docs/compression-findings.md) |

## Tests

```bash
cargo test --locked
```

The round-trip suite decodes every disc format in Python, without using the Rust code:

```bash
python tests/roundtrip.py target/release/rom-compressor-cli
```
