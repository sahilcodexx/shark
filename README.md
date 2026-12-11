# Shark File Manager

A fast, lightweight, modern Linux file manager written in Rust using GPUI. Built with performance, responsiveness, and a compact desktop interface at its core.

![Shark File Manager](/home/sahilcodex/.gemini/antigravity-cli/brain/63edc105-d82c-4fba-bf21-43a0e7393604/shark_window_focused.png)

---

## Key Highlights

- **Resource-conscious design**: Incremental scanning and virtualized views; startup time, RAM use, and release size still need reproducible benchmarks.
- **System appearance**: Follows the system light/dark appearance without forcing a dark theme.
- **Asynchronous, Non-Blocking Engine**: Directory enumeration, recursive file searching, file copying, moving, and trash operations run on background threads with real-time UI batch streaming and cancellation.
- **Virtualized Views**: GPUI uniform lists render the visible rows in grid and list views.
- **Full Standard File Operations**: Copy, Cut, Paste, Rename, Move to Trash, Permanent Delete, New Folder, New File, File Properties, Open With Default App.
- **Interactive Navigation**: Clickable breadcrumb path bar with instant toggle to direct editable path entry (`Ctrl+L`), Back/Forward history stack, and Parent navigation.
- **Places & Bookmarks Sidebar**: Instant access to standard XDG user directories (Home, Documents, Downloads, Music, Pictures, Videos, Desktop, Trash, Root), removable drives, and custom user bookmarks with right-click removal.
- **Search palette**: `Ctrl+F` searches the current folder and its subfolders, streams matching filenames and parent paths, and supports keyboard opening and cancellation. Hidden results follow `Ctrl+H`.
- **Flexible Sorting**: Sort by Name, Size, Modified Date, or Type with directories grouped first and toggleable ascending/descending order.
- **Filesystem Monitoring**: Background directory change polling automatically refreshes open directories upon external filesystem changes.

---

See [feature status and remaining work](docs/FEATURE_STATUS.md) and [browser tools and shortcuts](docs/BROWSER_TOOLS.md).

## AppImage

### Local Build
To package Shark as an AppImage on your local Linux machine:

```bash
# Build binary in release mode and package into dist/Shark-x86_64.AppImage
./packaging/build-appimage.sh

# Or skip cargo build if you already compiled target/release/shark:
./packaging/build-appimage.sh --no-build
```

The script validates the desktop file, prepares standard icon sizes, bundles compatible XKB runtime libraries, and uses or downloads `appimagetool` automatically.

### GitHub Actions Build
In GitHub, open **Actions → Build AppImage → Run workflow**. Download the
`Shark-linux-x86_64` artifact from the run when it finishes. Extract the ZIP
and make `Shark-x86_64.AppImage` executable before launching it.

### Updates
In the Linux x86-64 AppImage, open **Settings → Check for Updates**. Shark
downloads and verifies the latest AppImage, then replaces the current file.
Reopen Shark after installation. The updater uses the system `curl` command
and requires write access to the AppImage’s folder. Download v0.1.1 manually
if you are upgrading from an earlier version.

### Desktop Integration
The AppImage includes Shark’s desktop entry and icons. Use your desktop’s
AppImage integration tool if you want Shark to appear in the application menu.
For a native install, put `shark` on your PATH, install
`packaging/shark.desktop` to `${XDG_DATA_HOME:-$HOME/.local/share}/applications`,
and install `assets/icons/shark.svg` to
`${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps`.

## Architecture Overview

```text
src/app.rs          Application and Linux window setup
src/config.rs       Settings, pinned folders, saved searches and session persistence
src/ui/window.rs    Browser layout, search palette and input handling
src/ui/features.rs  Tabs, selection, transfers and desktop actions
src/ui/advanced.rs  Split panes, bulk rename, search tools and permission controls
src/filesystem/     Scanning, caching, file jobs, archives and duplicate comparison
src/platform/       Desktop and compositor integration
src/models/         File metadata and icon resolution
src/navigation/     Navigation history
src/utils/          Size, date and permission formatting
packaging/          Local AppImage packaging
.github/workflows/  CI AppImage build and release workflow
```

---

## Keyboard Shortcuts

| Shortcut | Action |
|:---|:---|
| `Ctrl+L` | Toggle between breadcrumbs and direct location entry bar |
| `Ctrl+F` | Open recursive file search palette |
| `Ctrl+H` | Toggle hidden files and folders |
| `Ctrl+C` | Copy selected file(s) / folder(s) |
| `Ctrl+X` | Cut selected file(s) / folder(s) |
| `Ctrl+V` | Paste clipboard items into current directory |
| `Ctrl+A` | Select all items in the current directory |
| `Ctrl+Shift+N` | Create a new folder |
| `F2` | Rename selected item |
| `Delete` | Move selected item(s) to system Trash |
| `Shift+Delete` | Permanently delete selected item(s) (with confirmation dialog) |
| `Alt+Left` / `Backspace` | Navigate back in history |
| `Alt+Right` | Navigate forward in history |
| `Alt+Up` | Navigate to parent directory |
| `Ctrl+R` / `F5` | Refresh current directory |
| `Enter` | Open directory or launch file with default system application |

---

## Building and Running

### Prerequisites

- Rust 1.70+ (`cargo`, `rustc`)
- GTK4 and GIO development libraries:
  - **Arch Linux:** `sudo pacman -S gtk4 glib2 pkgconf`
  - **Fedora:** `sudo dnf install gtk4-devel glib2-devel pkg-config`
  - **Ubuntu / Debian:** `sudo apt install libgtk-4-dev libglib2.0-dev pkg-config`

### Build & Run

```bash
# Run in debug mode
cargo run

# Build optimized release binary
cargo build --release

# Run release binary
./target/release/shark
```

### Running Test Suite

```bash
cargo test
```

All 17 integration and unit tests execute in ~0.04s.

---

## License

This project is licensed under the MIT License.

### File management controls

- Ctrl-click toggles items, Shift-click selects a range, Ctrl+A selects all,
  and dragging across empty space draws a selection box.
- Ctrl+T opens a tab, Ctrl+W closes it, and Ctrl+Tab switches tabs. Drop files
  on a tab to transfer them into that folder.
- Ctrl+C/X/V copies, cuts, and pastes selected files. Transfers show measured
  progress and support cancellation. Name conflicts offer Keep Both, Replace,
  Skip, and Cancel.
- Ctrl+Z undoes completed moves, renames, and Trash actions during the current
  session. Changed items and occupied original locations stop undo.
- Space opens Quick Look for images and text, the first PDF page, or a video
  frame. Open File launches the viewer or player for the full document.
- Right-click for Compress to ZIP or Extract Archive. These actions use
  `bsdtar` from libarchive. PDF and video previews use `pdftoppm` and `ffmpeg`.
- Trash offers Restore Selected, original locations in list view and Properties,
  and confirmed permanent emptying.
- Devices & Network discovers volumes with `lsblk`, mounts and unmounts with
  `udisksctl`, and connects to SMB/SFTP using `gio` and the matching GVFS
  backend. Include the username in the server address when using a password.
