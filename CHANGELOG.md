# Changelog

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
