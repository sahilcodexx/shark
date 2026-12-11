# File manager feature status

Shark uses Rust and GPUI with Linux Wayland and X11 backends.

| Area | Current implementation | Remaining verification |
| --- | --- | --- |
| Appearance | System light/dark appearance, translucent surfaces, themed prompts | GNOME, KDE and XFCE compositor coverage |
| Browsing | Virtualized grid/list, editable paths, history, tabs, split view, session and scroll restore | Very large directory benchmarks |
| File operations | Copy, cut, paste, rename, bulk rename with preview, trash, permanent delete, undo, drag and drop | Cross-filesystem recovery and desktop drag interoperability |
| Search | Recursive filename search, expression filters by extension/size/date, saved searches | Optional indexing is not implemented |
| Sidebar | Reorderable pins, local locations, trash, tags and drives | Mount/eject and remote desktop integration coverage |
| Metadata | Properties, permission editing, background folder sizes, thumbnail previews | Thumbnail format coverage |
| Tools | Content duplicate comparison with explicit manual selection before trashing | Large-tree memory and throughput benchmarks |
| Performance | Incremental scanning, cached directories and virtualized views | Reproducible RAM and packaged startup measurements |

See [browser tools and shortcuts](BROWSER_TOOLS.md) for the new controls and limits.

## Verification

Run `cargo test --locked --offline` for backend and configuration checks. The bookmark test runs in its own temporary config directory.

Desktop checks should launch Shark with isolated `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` directories and disposable files. The current UI was checked under X11 for bulk rename and undo, split-pane batch transfer and undo, pin reordering, saved searches, duplicate review, calculated sizes, permission application, and tab/scroll restoration after restart. Wayland compositor behavior and large real-world datasets still need broader testing.
