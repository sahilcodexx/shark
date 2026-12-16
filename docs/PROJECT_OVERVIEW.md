# Project overview

Shark is a Linux file manager implemented in Rust with GPUI. Its purpose is responsive everyday file management with restrained resource use, a compact macOS-inspired interface, and integration with Linux desktop services.

This document describes the current product direction. [Feature status](FEATURE_STATUS.md) describes implementation and verification; [requirements](REQUIREMENTS.md) describes the behavior changes must preserve.

## Scope

Shark supports local directory browsing, tabs, split view, file operations, recursive filename search, previews, sidebar locations, and desktop-assisted network access. Advanced tools include bulk rename, permission editing, duplicate comparison, saved searches, storage analysis, read-only archive browsing, folder comparison and SHA-256 verification.

The application is not a browser shell and has no mandatory indexing daemon. It uses the existing GPUI renderer for its controls, animations, and dithered storage chart. There is no GTK widget layer or SQLite search database in the current implementation.

## Technology and integration

| Area | Implementation |
| --- | --- |
| Language and build | Rust 2024 edition, Cargo |
| UI | Vendored patches of `gpui-pre` and platform crates, pinned in Cargo |
| Filesystem work | Rust filesystem APIs, background threads/GPUI tasks, explicit cancellation |
| Configuration | Serde JSON in the XDG config directory |
| Preview assets | Embedded icons, image decoding, disk-backed thumbnails, optional external helpers |
| Storage graphics | Pinned, dependency-free `dither-core`, cached GPU tiles, GPUI springs |
| Desktop services | Portal requests and command helpers such as `gio`, `lsblk`, and `udisksctl` |
| Distribution | Local and GitHub Actions x86-64 AppImage packaging |

See the [README](../README.md) for build commands and optional runtime tools.

## Product priorities

1. Protect user data and preserve useful failure information.
2. Keep navigation and input responsive during background work.
3. Limit unnecessary allocations, metadata work, and rendering.
4. Make common actions predictable through consistent controls and shortcuts.
5. Add features through existing helpers before introducing dependencies or abstractions.

Resource efficiency is a goal, not a measured claim of superiority to another file manager. The original RAM/startup/size targets are retained as unverified goals in the requirements.

## Desktop compatibility

Wayland and X11 backends are enabled. Native background blur depends on compositor protocols; translucent fallback is distinct from compositor blur. GNOME, KDE, XFCE, Cinnamon, MATE, and mainstream Linux distributions remain compatibility targets, rather than a certified support matrix.

Mount authorization, portal availability, graphics drivers, GVFS backends, and optional helper programs vary by desktop. Errors should remain recoverable without making a feature look successful when its helper failed.

## Future work

Optional indexing or content search, redo, persistent operation recovery, additional preview formats, and broader accessibility coverage remain potential work. Creating empty files has a backend helper but is not a documented UI workflow. None of these should be presented as already shipped merely because an earlier blueprint proposed them.

Cloud synchronization, embedded document editing, built-in media playback, heavyweight plugins, and automatic cloud uploads are outside the established scope unless separately requested.

Settings groups appearance, browsing, accessibility, updates and shortcuts into a compact panel. Toolbar controls adapt to narrow windows, with a Locations drawer for sidebar access. Shared command rows and native scroll-handle rails keep menu and scrolling behavior consistent. See [UI components](UI_COMPONENTS.md).
