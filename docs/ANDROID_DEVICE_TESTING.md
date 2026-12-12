# Android device testing

Run the launch smoke check against a connected phone or emulator after building an APK:

```powershell
.\scripts\device-smoke.ps1 -ApkPath .\out\ArchComp.apk
```

Choose a specific device with `-DeviceSerial <adb-serial>`. The script installs the APK, starts ArchComp, and checks that its process remains alive. It does not clear app data, so an upgrade run also exercises settings migration and update installation. Use an APK signed with the same key as the installed build when checking upgrades.

## Release device matrix

Run these checks on at least one Android 11+ ARM64 phone before a public release. Include a second vendor/device when available because storage pickers, system bars, and controller input vary by device.

| Area | Steps | Expected result |
| --- | --- | --- |
| Install and upgrade | Install fresh, launch, set a theme and favorite; install the new build over it and launch again. | App opens; saved settings and files remain available. |
| Storage access | Browse internal storage; grant a folder through Android's folder picker; browse and write there. Repeat with removable SD storage when available. | Granted folders reopen after relaunch; denied or revoked access produces a clear error. |
| Copy and move | Copy a nested folder; move a folder on the same volume; move a folder between internal and removable storage. Include a destination name collision. | Contents match, source is retained for copy, source is removed for move, and existing destination files are preserved. |
| Interrupted operation | Start copying a large folder and cancel during a file transfer. | Source stays intact, incomplete destination data is removed, and the UI returns to a usable state. |
| Undo | Copy, move, rename, and delete an item; undo and redo each action; close and reopen the app. | In-session actions reverse correctly; the UI makes the session-only Undo limit clear after restart. |
| Archive workflows | Open and extract ZIP and 7z files, including an encrypted archive; create an archive and open it in another app. | Names and contents are correct; wrong passwords and unsupported methods produce useful errors. |
| Lifecycle and layout | Background and resume during a long operation; rotate or resize the window; test portrait and landscape, touch, and any available controller. | No crash or stuck progress UI; controls remain reachable and the operation reports its final state. |

For failed checks, record device model, Android version, ArchComp version code, storage type, exact steps, and a `adb logcat` capture. Keep test data disposable; do not use a real user's only copy of files for destructive-operation checks.
