# Changelog

## 0.2.1

- Restored the ArchComp name and original black folder icon with a white zipper on a white background.

## 0.2.0

### Added

- MIT license.
- CD CHD leaves out error-correction bytes that a reader can recompute, and compresses audio with FLAC.
- RVZ stores the pseudorandom padding of GameCube and Wii discs as seeds.

### Changed

- CSO and ZIP use a new Deflate encoder in place of Zopfli. It is 7 to 8 times faster, and ZIP uses every core.
- Block sizes are now 156,672 bytes for CD CHD, 512 KiB for DVD CHD and 8 MiB for RVZ.
- DVD CHD needs one pass in place of two, and refers to any earlier identical hunk, not only recent ones.
- 7z is written directly, so the modified copies of `sevenz-rust2` and FastLZMA2 are gone from `vendor/`.
- ZIP entries are dated 1980-01-01, so the same input always gives the same file.

## 0.1.0

First numbered release. The version restarts at 0.1.0 and replaces the earlier 0.4.0 test build.

### Fixed

- A 7z output inside its own input folder is rejected. The archive used to include itself as an empty file.
- A background batch started while another is running is queued. It used to be dropped, and the service then
  kept running after the first batch finished.
- Each background batch keeps its own result notification.
- The app no longer crashes if its screen is closed before a dialog appears, and it deletes a staged
  result that can no longer be saved.
- Resizing the window or changing the system theme no longer interrupts a conversion.
- `build.ps1` no longer packages classes left over from deleted source files.

### Changed

- Encoders, shared infrastructure and app classes are split into separate files. Output bytes are unchanged.
