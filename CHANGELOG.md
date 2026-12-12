# ArchComp 1.0.0

## Build 31 (2026-12-11)

### AutoComp ROM compression

- Add AutoComp ZIP candidate comparison, plus lossless CSO, CD/DVD CHD, and GameCube/Wii RVZ creation.
- Keep the smaller ZIP candidate, report progress, honor cancellation, and support the existing separate-output workflow.
- Require one input per job; CD CHD takes a CUE file and its referenced tracks. ROM image outputs are not browseable in Archbox yet.
- Add the Zopfli Apache 2.0 notice.

## Build 30 (2026-11-16)

### Storage and Favorites

- Added independent Storage and Favorites window color and File explorer window color preferences below Toolbar color in Interface settings, with theme defaults and automatic readable foreground colors.
- Top- and bottom-docked panels round the configured height to whole rows in portrait and landscape. The panel stops growing when all items fit and scrolls when space is limited.
- Keep scroll positions separate for each dock position. A regression test at the Thor’s landscape dimensions checks that the full Download row fits at both edges.

### FastLZMA2

- Reduced matcher setup for small inputs with a bounded four-byte lookup that falls back to radix partitioning for long chains. Added a compact lookup for larger fast and optimal blocks, a single-pass four-byte radix partition, and a uniform-input path.
- Extend matches in machine-word increments. Reuse optimal-parser price caches and reset only the graph nodes reached. Streamline plain-literal encoding and pricing.
- Check incompressible samples in one pass, emit raw prefixes and tails where appropriate, and retain raw bytes as dictionary history. Grow staging buffers on demand, avoid copying the first block, and let the caller encode blocks in one- and two-worker streams while preserving output order.
- Accept farther four-byte matches in fast presets. Tune optimal parse thresholds at levels 3–5 and use shorter hash-chain searches at levels 6–10. Sample for competing matches before enabling deeper radix searches.
- On six Windows inputs, including Archbox source and assets, all ten presets produced smaller output than the previous Rust build. Levels 1–2 saved 1.6–1.7% with time within 1%. Levels 3–5 saved 0.3–0.9% and took 10–16% longer. Levels 6–10 saved 1.0–1.5% and took 36–45% less time.

### Thor benchmark

Four passes over 240 cases with alternating run order and a 1 MiB dictionary. Time includes process startup and file I/O and is summed from the per-case medians. Sizes are compressed bytes.

| Level | Rust time | Upstream C time | Rust bytes | Upstream C bytes |
|---:|---:|---:|---:|---:|
| 1 | 0.594 s | 0.860 s | 1,044,478 | 1,248,322 |
| 2 | 0.582 s | 0.940 s | 1,044,478 | 1,442,372 |
| 3 | 0.615 s | 0.938 s | 1,044,438 | 1,442,545 |
| 4 | 0.597 s | 1.193 s | 1,044,432 | 1,442,504 |
| 5 | 0.597 s | 1.414 s | 1,044,438 | 1,442,549 |
| 6 | 0.765 s | 1.398 s | 1,044,432 | 1,442,549 |
| 7 | 0.760 s | 1.292 s | 1,044,432 | 1,442,505 |
| 8 | 0.772 s | 1.296 s | 1,044,432 | 1,442,505 |
| 9 | 0.751 s | 1.303 s | 1,044,432 | 1,049,033 |
| 10 | 0.768 s | 1.460 s | 1,044,432 | 1,442,503 |
| **Total** | **6.801 s** | **12.093 s** | **10,444,424** | **13,837,387** |

- Rust used about 44% less time and produced 24.5% less compressed data. Rust won 240 of 240 cases by median paired difference and 239 of 240 by comparing each build’s medians separately. The exception was the 264 KB input at level 3 with four threads, where Rust was 0.42 ms slower by separate medians.
- All 480 benchmark streams decompressed correctly. All 25 FastLZMA2 release tests and all 32 Archbox library tests passed during validation.

## Build 29
- In portrait, bottom-docked Storage and Favorites now fits its rows up to the configured height.

## Build 28
- Place Add storage location directly below Home folder in General settings.
- In portrait, top-docked Storage and Favorites fits its rows up to the configured height.
- Disable Google Drive in the public APK while OAuth verification is pending.

## Google Drive development build
- Browse My Drive in the main file pane using the standard toolbar, location dropdown, selection controls, and file menus.
- Preload My Drive, cache folder listings for the session, and update affected folders through the Drive change feed. Show file sizes, folder counts, and storage quota as data becomes available.
- Copy files between local storage and Drive. View archives from a temporary local copy, rename items, create files and folders, move items between Drive folders, and send items to Drive Trash.
- Report live transfer progress and verify the uploaded file when Drive does not return a conclusive response.

## Safe FastLZMA2 conversion (2026-11-08)
### Encoder
- Replaced the pointer-based production core with safe radix matching, fast/optimal/hybrid parsing, probability pricing and a hybrid short-match chain. Both encoder crates forbid unsafe code.
- Added retained dictionary history, bounded ordered parallel workers, cancellation/cleanup, output-error handling and memory-based worker/block limits.
- Removed the old unsafe modules and the Experimental label. This is a compatible reimplementation, not a bit-identical translation; performance tuning remains.
### Verification
- Passed 22 Rust tests, 240 independently decoded streams and 24 solid/encrypted/Unicode 7z combinations, also checked by official 7-Zip.
- Documented differences and measured performance in docs/FASTLZMA2_PORT.md; replaced stale byte-identity validation claims.
### Android
- Incremented version code to 27, retaining release name 1.0.0 and the existing Drive feature.

## Interface and navigation
- Pressing Search focuses and highlights the search field and requests the Android keyboard.
- Bottom toolbars reverse both Storage and Favorites and the location dropdown, keeping Internal Storage closest to the toolbar.
- Storage and Favorites stacks vertically at Top and Bottom; Bottom reverses the order and anchors Internal Storage at its lower edge. Highlights and dropdown rows are flush with the toolbar.
- Location dropdown opens toward the content from its configured toolbar edge, including upward from Bottom.
- Side toolbars put Settings, Multiselect, View/Sort, New, and Search at the top, rotated location information between controls, and Back at the bottom. Settings sidebars follow the same Back placement.
- Added Toolbar and Window Sizes sliders (toolbar thickness, storage panel width/height, corresponding file area and two-tab split), with a layout reset button.
- Fresh defaults: Toolbar Top, Storage and Favorites Left, Files Right, ZArchive theme, Theme Default toolbar color, Default folder color. Saved choices are retained. Windows adds a classic navy and gray theme.
- Color cycles run from darkest to lightest without changing stored IDs; Original and Default choices remain available at the start.
- Added custom ZIP/RAR/7z archive, Storage and SD Card PNG controls and individual reset actions.
- Keep Minimized Panel Open on Tap is an optional persisted toggle, on by default. First tap expands without opening a folder; tapping outside collapses.
- Hardened settings rendering against blue flashes: removed full-page opacity fades, use the page background as the render clear color, and paint an opaque themed base every frame. Hovered and active controls follow the chosen theme.
- Generic folded-page color follows Document Icon Color, with its duplicate color row removed. Text and Document labels omit file-type suffixes. UI headings, settings and actions use consistent title capitalization while paths and rename filenames remain unchanged.
- Location dropdown aligns with Storage and Favorites as a square, edge-to-edge translucent extension over files.
- Both internal storage and SD card capacities use binary GiB, matching the quantities shown by ZArchiver.
- File PNGs and custom replacements share ZIP icon dimensions and visible footprint (128 px canvas, 98 x 127 px solid artwork). Detached padding specks are ignored. Sizing follows the ZIP solid alpha edge rather than its faint antialiased fringe. Storage and SD artwork remain unchanged.
- Generic folded-page and Document share one color and custom PNG control. Generic files use blank document.png; text files use supplied TXT.png with independent Text preferences.
- Every color list includes Black, AMOLED black and White. Existing Original/Default icon choices preserve their saved indices.
- Launcher artwork uses a rounded square tile with smaller corner radii.
- Settings toolbar follows the configured edge.
- Fixed static, bounded toolbar popups; removed persistent slide transforms and clipping offsets. Popup containers have explicit height and separate identities for different menu sizes, preventing cached short clips from truncating longer menus.
- Centered minimized Storage/Favorites icons across all docking arrangements.
- Storage and SD Card have separate color previews, color preferences and custom PNG options. Existing shared colors migrate to the same initial values.
- General no longer shows Add folder access; the archive directory remains changeable even while its use is disabled.
- Settings overflow contains Back up and Restore settings. About remains available from the main menu.
- D-pad navigation reaches both Settings toolbar buttons. Up through the toolbar wraps to the last option; Down wraps to the first option on every settings page. Left/Right selects Back or overflow.
- Minimize Storage and Favorites defaults to off; existing user choices are retained.
- Find an app uses a normal settings row and an input dialog.

- Expanded location dropdown: full folder addresses and available/total drive capacities, refreshed in the background.

## Controllers
- Separate, persistent D-pad, left-stick and right-stick mappings, with migration of existing mappings.
- Second B/Back exits after the exit prompt, regardless of stale toolbar/keyboard focus. Android closes the app task on its main thread.

## Backups and settings
- App package backups default to off and are enabled explicitly on the Back up page.
- Settings export excludes the password vault. Restore validates the file header and size and retains a recovery copy of the previous settings.

## Archive support
- Label FastLZMA2 as Experimental until the planned safe-Rust conversion is complete.
- Existing ECM/CRAMFS, split ZIP, encryption, ZSTD/PPMd/BZip2 and archive functionality retained.
- Completed the FastLZMA2 encoder port to Rust, including all compression strategies, streaming and parallel workers. Enabled its 7z method and made it the fresh-install default; existing choices are preserved.
- Added bounded memory, cancellation and output-error handling. Preserved BSD attribution and documented the translated unsafe core in docs/FASTLZMA2_PORT.md.

## Android Activity lifetime
- Activity-only calls use AndroidApp.activity_as_ptr rather than the application Context. This fixes the device NoSuchMethodError behind failed quit/system-bar requests.
- The active Activity reference and drag UI context are refreshed on Activity recreation.
- Android Destroy exits the native event loop and releases the loop creation guard before reopening.

## Privacy and release packaging
- Removed machine-specific paths from release documentation and remapped profile paths during compilation.
- Moved signing credentials outside the source; excluded caches, local screenshots, credentials and old source bundles from the release archive.
- Preserved public dependency attribution and the update-compatible application identifier.
- Official version 1.0.0; earlier application releases are recorded as 0.x prereleases. Android versionCode remains monotonic for installation updates.

## Validation
Automated tests, desktop rendering checks, Android release compilation and signature verification are recorded in the delivered release test notes. Physical controller and cross-app behavior still require testing on the target device.

## Privacy recheck (2026-11-04)
- Replaced the real SD volume ID with a dummy test value; removed obsolete machine-specific linker configuration and isolated historical artifacts/caches outside distributable projects. Refreshed release source and documented retained public identities.
