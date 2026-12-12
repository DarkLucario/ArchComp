# ArchComp 1.0.0

Rust Android file and archive manager for touch, mouse and controllers. Android 11+, arm64-v8a. No ads, tracking or INTERNET permission.

Build and install: see [BUILD.md](BUILD.md). Release changes are grouped in [CHANGELOG.md](CHANGELOG.md); earlier development versions are recorded in [CHANGELOG_PRE_RELEASE.md](CHANGELOG_PRE_RELEASE.md).

## Main features

- File browsing, search, copy/move/delete/rename, favorites, two file panes and session Undo/Redo.
- ZIP/7z/TAR and compression-stream creation, plus AutoComp ZIP and lossless CSO, CD/DVD CHD, and GameCube/Wii RVZ output.
- ZIP AES/ZipCrypto and independent 7z filename encryption.
- Configurable controller mappings, including separate left and right sticks; text editor caret controls.
- Top/bottom/left/right toolbar and Storage/Favorites placement, with an optional icon-only panel.
- App package backups, off by default, under Settings overflow → Back up. Private app data is excluded.
- Settings export and restore, Android folder permissions and cross-app file drag-and-drop.
- Offline language catalogs, custom icons and colors; advanced labels may fall back to English.

## Release limitations

FastLZMA2 is available through a safe Rust implementation. Both owned encoder crates forbid unsafe code. The safe rewrite passes compatibility checks but currently runs slower than the original on the validation corpus. See docs/FASTLZMA2_PORT.md for implementation and verification details. Other 7z methods include LZMA, LZMA2, ZSTD, PPMd and BZip2.

Recycle Bin Undo is session-only. Filesystem permissions and cross-app drag-and-drop depend on the Android version and the other app. Cloud integration is deferred.

AutoComp ROM outputs are write-only in ArchComp; browse and extract CSO, CHD, and RVZ with a compatible tool. CD CHD creation needs a CUE file with its referenced track files beside it.

This source distribution uses the Android application identifier `org.archcomp.archbox`. Signing credentials, local screenshots, build caches and machine-specific paths are excluded from the distributable source.
