# Shark File Manager

<img src="assets/icons/shark.png" alt="Shark logo" width="80" height="80">

Shark is a Linux file manager written in Rust with GPUI. It provides a compact desktop interface, incremental directory loading, and background file operations on Wayland and X11.

The current package version is **0.1.3**. Startup time, memory use, and cross-distribution compatibility still need reproducible benchmarks; they are not guaranteed by the design.

## Features

- Virtualized grid and list views, a responsive toolbar/location pill, draggable scrollbars, history, tabs, and split browsing.
- Multiple selection, keyboard navigation, drag previews, folder hover opening, and delayed tab switching while dragging.
- Copy, cut, paste, rename, bulk rename preview, folder creation, Trash, permanent deletion, and session-local undo for supported actions.
- Queued transfers with measured progress, cancellation, conflict choices, and failed-source retry.
- Recursive filename search, extension/size/date expressions, and saved searches without an indexing daemon.
- Fixed XDG standard folders, persistent custom pins, tags, mounted volumes, and desktop-assisted network access.
- Properties, permission editing, thumbnails, Quick Look, archive browsing/actions, folder comparison, SHA-256 verification, and a compatible-application chooser.
- Per-folder view preferences, tab/scroll restoration, system appearance, reduced motion, high contrast, and editable shortcuts.
- A Storage overview with filesystem capacity, cancellable allocated-byte analysis, category review, and cached dither textures with spring-driven widths.

See [feature status](docs/FEATURE_STATUS.md) for limits and [browser tools](docs/BROWSER_TOOLS.md) for usage.

## Build and run

Use Rust **1.95 or newer**, Cargo, a linker/C toolchain, and `pkg-config`. Linux builds need development libraries for the enabled Wayland/X11 backends, including Wayland, XCB and XKB. Font and graphics dependencies must also be available for GPUI rendering. The AppImage workflow lists its [Ubuntu build packages](.github/workflows/appimage.yml); that is a build recipe, not a tested support matrix for every distribution.

The UI uses GPUI rather than GTK widgets. Some optional desktop actions use the `gio` command, independently of the UI framework.

```sh
cargo run --locked
cargo run --locked -- /path/to/folder
cargo build --locked --release
./target/release/shark /path/to/folder
```

A normal launch restores the previous session. Passing a folder starts there instead. Cargo needs network access on the first build to fetch dependencies, including the pinned `dither-core` Git revision.

### Optional desktop tools

| Tool | Used for |
| --- | --- |
| `xdg-open` | Opening files with the default desktop application |
| `xdg-mime`, `gio` | MIME application discovery, launching, and default associations |
| Desktop portal service | The fallback Open With chooser |
| `lsblk`, `udisksctl` | Device discovery and mount/eject requests |
| `gio` and appropriate GVFS backends | SMB/SFTP connections |
| `bsdtar` | ZIP creation, archive listing and supported extraction |
| `pdftoppm`, `ffmpeg`, optional `ffmpegthumbnailer` | PDF/video previews and video thumbnails |
| `xdg-terminal-exec` or a configured/fallback terminal | Opening a shell in the current folder |
| `curl` | AppImage tool download and in-app update download |

Missing helpers affect their associated features. Authentication, desktop services, and compositor capabilities can also affect behavior.

## AppImage

### Local packaging

```sh
./packaging/build-appimage.sh                 # build release binary and package
./packaging/build-appimage.sh --no-build      # package target/release/shark
./packaging/build-appimage.sh --debug         # package an existing debug binary
./packaging/build-appimage.sh --output dist   # choose the output directory
./packaging/build-appimage.sh --help
```

The script produces `dist/Shark-x86_64.AppImage` by default. It assembles `target/Shark.AppDir`, includes the desktop entry and icons, and uses or downloads `appimagetool`. ImageMagick resizes icons when available; `desktop-file-validate` validates the entry when installed. Available XKB runtime libraries are bundled, while graphics drivers and the host C library remain system dependencies.

### GitHub Actions

Run **Actions → Build AppImage → Run workflow**. The workflow uploads the `Shark-linux-x86_64` artifact. It also runs when a release is published; an optional manual `release_tag` attaches the result to an existing release. Ordinary code pushes do not trigger this workflow.

### Updates and desktop integration

In a Linux x86-64 AppImage, use **Settings → Updates → Check for Updates**. The updater compares the latest stable release with the package version, checks the AppImage header, published size and SHA-256 digest, and replaces the writable AppImage file. Reopen Shark to use the installed version. This does not install a system package or automatically register a launcher. Source/debug runs are outside the automatic updater's supported mode.

The bundle includes `packaging/shark.desktop` and the Shark icons. Use your desktop's AppImage integration tool to register a launcher. For a native user install, put the binary on your PATH, the desktop file in `${XDG_DATA_HOME:-$HOME/.local/share}/applications`, and icons in the corresponding `icons/hicolor` application directories, using the filename `shark.svg` or `shark.png`.

## Default shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+L` | Edit the location |
| `Ctrl+F` | Open recursive filename search |
| `Ctrl+Shift+H` | Open search expressions |
| `Ctrl+H` | Toggle hidden files |
| `Ctrl+T` / `Ctrl+W` | Open / close a tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+D` | Toggle split view |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / cut / paste |
| `Ctrl+A` | Select all |
| `Ctrl+Shift+N` | Create a folder |
| `F2` | Rename; bulk rename when multiple items are selected |
| `Delete` / `Shift+Delete` | Trash / confirmed permanent deletion |
| `Ctrl+Z` | Undo a supported completed action |
| `Ctrl+I` / `Space` | Properties / Quick Look |
| `Alt+Left` / `Alt+Right` / `Alt+Up` | Back / forward / parent |
| `Ctrl+R` / `F5` | Refresh |
| Arrow keys / `Enter` | Select / open |

Settings → Shortcuts lists supported browser commands in searchable groups. Click a key binding and press its new combination to save it. Escape or Cancel stops recording; Reset restores an edited command and Reset All restores all defaults. Conflicts and reserved alternate keys are rejected. Text editing retains its own behavior.

## Configuration and checks

Configuration is stored at `${XDG_CONFIG_HOME:-$HOME/.config}/shark/config.json`. It includes preferences, custom pins, tags, saved searches, and session state. Back it up before manually editing it; malformed configuration falls back to defaults. Undo history and pending transfers are not persisted across restarts.

```sh
cargo test --locked
# Once all dependencies are cached:
cargo test --locked --offline
```

Tests cover backend and configuration behavior. They do not certify hardware frame rate, mount authorization, every compositor, or packaged startup performance. Desktop testing should use disposable files, an isolated HOME, and isolated XDG directories.

## Documentation

| Document | Purpose |
| --- | --- |
| [Project overview](docs/PROJECT_OVERVIEW.md) | Scope and product goals |
| [Requirements](docs/REQUIREMENTS.md) | Safety, behavior, and acceptance expectations |
| [Architecture](docs/ARCHITECTURE.md) | Current modules and state flow |
| [Filesystem engine](docs/FILESYSTEM_ENGINE.md) | Scanning, caches, previews, and storage analysis |
| [File operations](docs/FILE_OPERATIONS.md) | Transfer, conflict, cancellation, and undo semantics |
| [UI components](docs/UI_COMPONENTS.md) | Existing renderers and shared controls |
| [UI/UX guidelines](docs/UI_UX_GUIDELINES.md) | Design and interaction rules |
| [Browser tools](docs/BROWSER_TOOLS.md) | User-facing workflows |
| [Feature status](docs/FEATURE_STATUS.md) | Implemented features and verification gaps |
