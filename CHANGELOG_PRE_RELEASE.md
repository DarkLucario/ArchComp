# Pre-release history

Versions formerly labelled 1.x are recorded as 0.x; the first official release is 1.0.0.

## 0.13.0

### Interface and input
Settings toolbar placement, custom controller mappings, editor caret controls, minimized Storage/Favorites, menu routing and input responsiveness.

### Archives and backups
Rust ECM/CRAMFS readers, installed-app package backups, Rust-only ZSTD 7z adapter, PPMd/BZip2 options and APKS adaptive icon loading.

## 0.12.0

### Interface and navigation
Independent toolbar placement, linked file-window/Storage positioning, settings ordering, controller category, folder picker and search focus fixes.

## Changelog

### 0.10.0
- **Settings like ZArchiver:**
  - Title bar at the top with ⋮ (Reset settings, About); compact category list (no scrolling)
  - General: Home folder, External archive opening action, Archive opening action, File opening action, Abort confirmation, Overwrite confirmation, Back button action, Delete after compression, Interactive paste, Use a folder to store archives / Store new archives in (plus ArchBox's own options below)
- **New options that now work:**
  - Archive opening action: tapping an archive can show the menu, view it, extract here or extract to ./name/
  - External archive opening action: what happens when another app opens an archive with ArchBox
  - File opening action: menu, another app, or the built-in viewer
  - Overwrite confirmation: before extracting over existing files, ArchBox asks Replace / Skip / Keep both
  - Back button action: parent folder, parent folder with the folder you left centred, or exit
  - Interactive paste: after Copy/Cut a PASTE / CANCEL bar sits above the toolbar
  - Interface → Toolbar color
- **Menus no longer get cut off:** item menus (A and X), the + menu and the other pop-ups are laid out at full height and only slide into place, and each one opens scrolled to the top
- **APK icons:** when Android returns a blank icon for an APK file, ArchBox reads the launcher picture from the APK itself
- **Controller:**
  - Left stick works like the D-pad; only the right stick fast-scrolls
  - X in the side panel removes the selected favorite
  - Y in multi-select selects or unselects the current item (B leaves multi-select)
  - The multi-select button in the bar moves the cursor to the top of the list
  - Search: the type chips can be picked with the D-pad (Left/Right, A); Down goes to the search box, A opens the keyboard; Up/Down/A leave the keyboard
  - View/Sort box: the D-pad moves up, down, left and right
- **Look:** selected items are highlighted instead of ticked; the current folder in the drop-down uses the normal text colour

### 0.9.0
- **New formats you can open** (read-only):
  - ISO 9660 with Joliet and Rock Ridge names
  - CAB (MSZIP and LZX), ARJ (methods 0–4), LZH/LHA
  - CPIO (newc, odc and binary), AR / DEB, RPM
  - XAR / PKG, WIM (none, XPRESS and LZX)
  - CHM, DMG (zlib, bzip2, ADC, LZFSE, LZMA and raw chunks), ALZ, EGG
  - .Z / .tar.Z, .lz / .tar.lz, .lzma, ZIPX
  - Disk images: MBR/GPT partitions with FAT12/16/32 or NTFS
- **New formats you can create:** zstd, tar.zst, lzip and tar.lz
- **Split volumes:** the Compress dialog can split the archive into `.001`, `.002`, … files (10 MB up to 4.7 GB)
- **Edit archives:** add files (Copy, then Paste inside the archive), delete entries and rename entries in ZIP, 7z and tar archives
  - ZIP entries are copied without recompressing; 7z and tar archives are rebuilt
- **Text editor** for text files: save, controller scrolling, read-only for binary or very large files
- **Image viewer:** PNG, JPEG, GIF, WebP, BMP
  - Pinch or double-tap to zoom, swipe for the next or previous picture
  - Controller: Left/Right to change picture, A/X to zoom in, Y to zoom out
- **Image thumbnails** in the file list (can be turned off in File list settings)
- **Root mode** (Settings → Root, rooted devices only): list, copy, move, delete, rename and create in protected folders, and open archives there, through `su`
- **Remembered passwords:** passwords that opened an archive are saved privately and tried automatically next time (Settings → General); the saved list can be cleared there
- **Icons:**
  - Your own icons for Internal storage and SD card, and for ZIP, RAR and 7z files
  - Both sets follow the Storage icon color and Archive icon color settings; archives are green by default now
- Open source list: added delharc, cab, lzxd, fatfs, ntfs, lzfse_rust and image
- Tests: every new format is checked against archives made by the real tools (genisoimage, gcab, arj, cpio, ar/dpkg-deb, rpmbuild, compress, lzip, mkfs.vfat/mtools, mkntfs/ntfscp, wimcapture, 7z), plus hand-built LZH, XAR, DMG, ALZ and EGG files

### 0.8.0
- New app icon (ArchBox logo)
- All pop-ups (item menus, toolbar menus, folder drop-down, View/Sort box) sit directly on the bottom bar and slide up from behind it; the item menu shows every action that fits (about half the screen wide in landscape, like ZArchiver) and scrolls for the rest
- Hold A fixed: opens the full menu after 1 second while still held. Cause: Android repeats a held button as new presses, which kept restarting the timer
- D-pad Left no longer backs out of folders
- Side panel: STORAGE / FAVORITES titles removed; new Internal storage (device) and SD card icons
- About moved to the Start / ⋮ menu as its own page (logo, version, formats, open source licenses); removed from Settings
- Status bar spacing is now an on/off switch (on = default)
- Settings menus: the controller cursor now moves into the option dialog instead of staying on the page behind it
- Themes: Dark, Light, Black, ZArchive (ZArchiver's dark colour set), Nord, Ocean, Forest, Grape, Sunset, Light Blue, Sepia
- Interface → Archive icon color and Storage icon color

### 0.7.0
- Renamed to **ArchBox** (package id unchanged, so it installs over ArcBox)
- Thumbsticks: both sticks move the cursor; holding a stick scrolls fast and speeds up with deflection and time
- A on a file opens the short menu (Install, View, Extract to ./name/, Test, Compress…); X and hold A (2 s) open the full menu (Compress…, Properties, Copy, Cut, Delete, Rename, Share)
- After Copy / Cut, X pastes into the current folder
- D-pad Left backs out of the folder; Right no longer opens folders
- Undo / Redo on L3 / R3 (also in the ⋮ menu): rename, move, copy, delete, new folder/file, compress, extract to a new folder
- Delete keeps files in a hidden trash on the same storage until restart, so it can be undone (can be turned off)
- Status bar fix: system bar sizes now also come from the NativeActivity content rect; new Settings → Interface → Status bar spacing (Automatic / Off / 24 / 32 / 40 dp) as a manual override
- Folder drop-down now drops up from its arrow in the bottom bar instead of over the side panel
- Side panel width matches ZArchiver (30% of the screen)
- Archive icons are blue
- Settings split into categories: General, Interface, File list, Compression, Root, Plugins, About
- About → Open source: every library and font ArchBox ships, with author, license and site
- ZIP file name encoding setting (encoding_rs)

### 0.6.0
- Split APK install for `.apks`, `.xapk` and `.apkm` (Install is the first item in their menu)
- Only the split matching this device's CPU is installed; bundles with no matching native code are refused with a clear message
- Language, screen-density and feature splits are always included; the base APK is written first
- Progress bar while the parts are written; Cancel abandons the session
- After confirming, ArcBox checks the installed version code and shows "App installed" or "Install cancelled or failed"
- XAPK `Android/obb/…` data is copied to `/storage/emulated/0/Android/obb/` after a successful install
- If installs from ArcBox aren't allowed yet, the "Install unknown apps" setting opens first
- `.apkm` files are now recognised (APK icon, opens as an archive)
- New `src/bundle.rs` with unit tests for split selection

### 0.5.0
- Toolbar (back arrow, folder title with drop-down, search, create, view/sort, multi-select, ⋮) moved to the bottom of the screen; its menus open upward; search filter chips sit just above it
- App now reliably sits below the status bar and above the navigation bar (system bar insets read from the window and reserved with spacer panels; the 1.4 safe-area approach was ignored by the root UI)
- Colors matched to the reference: toolbar/status bar #2B3041, list #18181B, side panel #1B1B1F, accent/+ button #7E8FC3, dividers #2E2E32, folders #F2AB47, secondary text #BBBBBB, navigation bar #131315
- Sizes matched to the reference: 48dp toolbar in landscape, 256dp side panel, 50dp rows with 44dp file icons, 56dp + button, 263×200dp view/sort box
- View/sort is now a hamburger button that opens a box with two icon rows — View: Detailed, Compact, Grid, Hidden; Sort: Name, Size, Date, Type, Desc — with the active choices underlined
- Side panel: STORAGE / FAVORITES titles left-aligned; current-folder highlight removed; new Internal storage (house) and SD card icons
- Folders show their item count ("1 item", "12 items", "Empty"); files show a short date (10/31/26)
- APK files: app icon and version in the list; Install and Uninstall; reordered APK/archive menu with View, Extract here, Extract to ./name/, Extract…, Test, Compress to .zip, Compress to .7z, Compress…
- New one-tap "Compress to name.zip" and "Compress to name.7z" for any file or folder
- Controller can now use the toolbar buttons (D-pad Down past the last item)
- Holding A now opens the item menu after a moment while still held (a timer wakes the UI; previously it only appeared on release)
- About: removed the "no ads, no tracking" line
- New permissions: REQUEST_DELETE_PACKAGES (uninstall), QUERY_ALL_PACKAGES (detect installed apps)

### 0.4.0
- Side panel: removed "Root folder" (no access on Android) and the Add/Remove Favorites row
- Side panel: "Places" renamed STORAGE; headers STORAGE and FAVORITES centered and in capitals
- Side panel: each entry shows its name with the folder path underneath (e.g. "SD Card" / `/storage/1234-ABCD`); SD cards labelled "SD Card"
- Folder icons with identifying glyphs (internal storage = house, SD card, Download = down arrow, Music = note, Documents, Pictures/DCIM, Movies/Videos, Android, plain for others) in the side panel, favorites and the file list
- Controller highlight changed to a borderless gray fill everywhere
- New search: search box in the toolbar plus filter chips (folders, APK, Archive, Audio, Document, PDF, Image, Video); recursive, by name and/or type; results show their location
- App now fits below the status bar and above the navigation bar (Android safe-area insets)
- Back arrow added left of the folder title
- View menu split into two sections: VIEW (Compact, Detailed, Grid, Hidden) and SORT (Name, Size, Date, Type, Ascending, Descending)
- Toolbar icons: multi-select is now a double check; create (new file/folder/archive) is now a circled plus; search icon added
- Holding A on an item opens its menu (Compress, Copy, Cut, Extract, Delete, Rename, Share…); short press still opens it
- Item menu: Add to / Remove from Favorites for folders; Share for files
- Rename hidden for search results that live in sub-folders

### 0.3.0
- Fixed: backing out of internal storage to `/storage/emulated` showed an empty folder (Android hides its contents); ArcBox now shows `0` there, and the storage folders in `/storage`
- Going up a folder keeps the cursor on the folder you came from
- Landscape side panel with storage locations and Favorites
- Two file panels side by side in landscape; tap a panel (or D-pad Left/Right) to make it active
- Item menu in two-panel mode: Copy to other panel, Move to other panel, Extract to other panel
- Settings → Interface: "Side panel" and "Two file panels" switches
- Full controller support: list cursor, page/top/bottom, item menu, multi-select, main and tools menus, and navigation of every menu, dialog and the Settings screen
- D-pad auto-repeat when held
- Vendored winit with a patch: gamepad buttons (A/B/X/Y, L1/R1, L2/R2, Start/Select) are mapped instead of dropped; D-pad HAT and left stick become arrow keys instead of being treated as touches

### 0.2.0
- Multi-part RAR archives: `name.part1.rar, part2…` (any zero padding) and old style `name.rar` + `.r00, .r01…`
- Numbered split archives: `.7z.001`, `.zip.001`, `.tar.gz.001`, etc. (parts read as one continuous file)
- Tap any part of a set to open the whole set; files spanning parts extract correctly
- Clear errors for missing parts ("found 2 part(s), but part 3 is missing"), plus a hint for truncated split sets
- "Extract to ./name/" uses the set name (`Movie/`, not `Movie.part1/`)
- Properties shows the number of parts and their total size
- New `tests/multipart.rs` suite

### 0.1.0
- RAR support (extract only) via the pure-Rust, Apache-2.0 `rars` library: RAR4 and RAR5, solid archives, encrypted data and encrypted headers
- RAR works with browsing, Extract…, Extract here, Extract to ./name/, Test, copy-out, progress and cancel
- `.rar` and `.cbr` recognised by name and by file signature
- "Open with ArcBox" for `application/vnd.rar`, `application/x-rar-compressed`, `application/x-rar`
- New `tests/rar.rs` (7 RAR variants, wrong/missing password, partial extract, cancel, corrupt file) and `tests/rar_bench.rs`

### 0.0.0
- First release: ZArchiver-style file manager and archive tool in Rust
- Archive engine for 7z, zip, tar (+gz/bz2/xz/zst/lz4) and single-stream gz/bz2/xz/zst/lz4, all pure Rust
- Compress dialog (format, level, password, solid, delete source, separate archives), Extract dialog (destination, password, overwrite policy), folder picker
- Bottom-sheet item menus, popup menus, multi-select, copy/cut/paste, delete, rename, new folder/file/archive
- Properties dialog with MD5 and archive statistics
- Settings screen (theme, list mode, font size, hidden files, "..", size/date, sorting, home folder, overwrite policy, cancel confirmation, compression defaults, archive folder)
- "All files access" permission screen
- Open and share files through MediaStore content URIs; install APKs
- Floating + button, path title with navigation menu, Favorites
- Desktop UI preview build and the `tests/roundtrip.rs` suite covering every format

### Project / build changes
- Built without the Android SDK: `pack/build_apk.py` writes the binary manifest and resources, aligns native libraries (16 KB pages) and signs with APK Signature Scheme v2
- Project moved from `<local project directory>` to `<local project directory>`
- `build.ps1` added for one-command build + install
- `build.ps1` fixed to skip incomplete NDK installs (it picked a partial NDK 30 and failed with "Error detecting NDK version"); it now uses the newest NDK that has `source.properties`

---

## Known limitations
- RAR archives can be opened but not created (proprietary format)
- WinZip-style spanned zips (`.z01`, `.z02` + `.zip`) are not supported (split output uses 7-Zip style `.001` volumes)
- RAR, single-stream (gz, xz…) and read-only formats can't be edited; edits of 7z/tar rebuild the whole archive
- Not supported: HFS+/APFS inside DMG (the partition is offered as a raw .img), UDF-only ISOs, LZMS/ESD WIMs, encrypted ARJ/EGG, AZO-compressed EGG
- CHM, ALZ and EGG were only tested with hand-made files
- Root mode was tested with a stand-in `su` on desktop, not on a rooted device
- No video thumbnails; HEIC/TIFF images open in other apps
- Encrypted `.apkm` files (older APKMirror format) can't be installed; current unencrypted ones work
- Reinstalling the exact same version reports success even if the prompt was cancelled
- Overwrite policy is chosen once per extraction, not per file
- Controller layout assumes a standard Android gamepad; report any button that doesn't respond

## 1.11 update
- Open traditional split ZIP sets (`.z01`, `.z02`, final `.zip`) from any part, including ZIP64 offsets beyond 4 GB. All volumes must be together. Source volumes are never rewritten.
- Compression dialog and defaults offer AES-256 or legacy ZipCrypto for ZIP, plus an independent Encrypt file names option for password-protected 7z.
- Settings > General > Add folder access (SAF) opens Android's folder picker. Grants survive app restarts. Selected folders can be browsed, opened with installed apps, copied to local storage, renamed or deleted; local clipboard files can be copied into a selected folder. New folders are supported. Provider permissions and Android directory restrictions still apply.
- Passwords use a non-exportable Android Keystore AES-GCM key. Existing cleartext passwords are migrated at startup only after the encrypted vault has been verified. A failed migration preserves the originals and reports an error; there is no new cleartext-saving fallback.
- 34 offline language catalogs match the locales in the official ZArchiver 0.0.10 APK. Menus, actions and setting labels are translated. New/advanced help text without a catalog entry falls back to English. RTL display shaping is Rust-based. Native-speaker review and device layout checks are still needed.
- Google Drive is deferred to an optional separate plugin; this APK has no INTERNET permission.

The packaging helper remains Python; all app features, Android callbacks, text handling and the activity-adapter generator are implemented in Rust. The generated DEX contains only the platform superclass constructor and a native callback declaration.
