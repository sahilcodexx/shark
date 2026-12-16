# Architecture

Shark is a Rust/GPUI application. The current repository uses the modules below; the older proposed `src/gui`, GObject models, GIO operation manager, and SQLite index are not its implementation.

## Module map

| Module | Responsibility |
| --- | --- |
| [`main.rs`](../src/main.rs) | Logging and optional starting-directory argument |
| [`app.rs`](../src/app.rs) | GPUI platform, configuration, window identity/icon, prompt builder and blur setup |
| [`config.rs`](../src/config.rs) | JSON settings, tags, pins, saved searches, folder views and session records |
| [`ui/window.rs`](../src/ui/window.rs) | Main window state, navigation, layout, search palette, sorting and input dispatch |
| [`ui/features.rs`](../src/ui/features.rs) | Selection, tabs, transfers, undo, previews, devices and network actions |
| [`ui/advanced.rs`](../src/ui/advanced.rs) | Secondary pane, session persistence, fixed/custom pins and advanced tools |
| [`ui/comfort.rs`](../src/ui/comfort.rs) | App chooser, shortcut editor, accessibility settings and transfer queue state |
| [`ui/inspect.rs`](../src/ui/inspect.rs) | Archive browser, folder comparison and checksum panels with virtual result rows |
| [`filesystem/inspect.rs`](../src/filesystem/inspect.rs) | Bounded directory comparison and streamed SHA-256 validation |
| [`ui/scrollbar.rs`](../src/ui/scrollbar.rs) | Shared scroll-handle rails, thumb geometry and mouse dragging |
| [`ui/storage.rs`](../src/ui/storage.rs) | Storage panel, cached texture tiles and spring-driven segment widths |
| [`ui/prompt.rs`](../src/ui/prompt.rs) | Shared themed desktop prompts |
| [`ui/updater.rs`](../src/ui/updater.rs) | Supported AppImage update checking, verification and replacement |
| [`ui/spring.rs`](../src/ui/spring.rs) | Existing spring easing parameters for UI transitions |
| [`filesystem/`](../src/filesystem) | Filesystem work; see the engine and operation guides |
| [`models/file_entry.rs`](../src/models/file_entry.rs) | File metadata, display names and content/icon classification |
| [`navigation/history.rs`](../src/navigation/history.rs) | Back, forward and parent navigation state |
| [`thumbnails.rs`](../src/thumbnails.rs) | Thumbnail request queue and lookup cache |
| [`theme.rs`](../src/theme.rs), [`assets.rs`](../src/assets.rs) | Shared control styling, theme colors and embedded icons |
| [`platform/`](../src/platform) | Wayland/compositor blur integration and status |
| [`appimage_icon.rs`](../src/appimage_icon.rs) | Embedded AppImage icon lookup |
| [`utils/`](../src/utils) | Formatting, thumbnail and disk-space helpers |

The `features`, `advanced`, `comfort`, and `storage` modules extend `MainWindow`; they are not independent windows or separate UI runtimes.

## Navigation and directory data

1. A navigation action cancels the obsolete scanner and folder-size work.
2. The window updates its path/history and loads supported per-folder settings.
3. A fresh cached snapshot may supply entries immediately; otherwise a background scanner streams batches.
4. Scan messages update the entry vector, totals and filtered/sorted index vector.
5. GPUI uniform lists render visible grid/list rows, rather than allocating one UI object per entry.

An explicit starting folder bypasses session restoration. A normal launch restores valid saved tabs, active pane and supported scroll state. Tab histories and selections are live session state, not persisted navigation history.

The UI retains file-entry data for active browsing and cached directories. Virtualization reduces rendered elements; it does not mean all metadata has constant memory use.

## Background work and updates

Directory scanners use worker threads, cancellation flags and scan messages. Desktop tools and other jobs use background tasks with results delivered back to the window. File transfers report `jobs::Event` progress and completion; storage analysis uses a bounded update channel and rejects results from replaced scans using cancellation-token identity.

UI state is changed through GPUI contexts. Keep worker results separate from render elements, preserve errors, and check cancellation before publishing obsolete work. Some metadata and navigation checks remain synchronous; profiling is needed before claiming that no filesystem access can delay input.

## Configuration

The configuration file lives at `${XDG_CONFIG_HOME:-$HOME/.config}/shark/config.json`.

It stores global appearance/filter preferences, per-path folder views, custom shortcuts, custom bookmarks, path-keyed tags, saved search roots/expressions, and supported tab/split/scroll state. Standard XDG folders are resolved separately and shown as fixed entries when present.

New fields have Serde defaults for older configurations. Loading malformed/unreadable JSON falls back to defaults. Saving writes a temporary file, syncs it and persists it over the destination; the current API is best effort and does not return save failures to the UI. This is not a transactional store or a crash-recovery journal.

## Rendering and animation

Theme resolution follows GPUI window appearance or an explicit theme choice. Native blur is conditional on supported compositor protocols; fallback translucency must not be described as native blur.

Storage uses `dither-core` through the existing renderer. Fixed Bayer texture tiles are prepared on a worker, reused as GPU images and clipped to segment bounds. Stable GPUI spring identities preserve width/velocity across scan updates. Reduced motion selects final values; settled springs stop requesting animation frames. Capacity and scan counts remain real backend values, not animated estimates.

## Desktop boundaries

External commands and portal requests provide optional integrations. Missing programs, authentication failures and unavailable services are runtime errors, not proof that an operation completed. Mount requests are bounded and mounted system storage is opened directly. The updater supports the Linux x86-64 AppImage, not generic native package installation.

The local packaging script and GitHub workflow build AppImages; normal code pushes do not themselves publish releases. See the [README](../README.md) for supported invocation paths.

## Related documents

- [Filesystem engine](FILESYSTEM_ENGINE.md)
- [Operation semantics](FILE_OPERATIONS.md)
- [UI components](UI_COMPONENTS.md)
- [Requirements and acceptance expectations](REQUIREMENTS.md)
