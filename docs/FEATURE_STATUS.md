# Feature status

This describes the current Rust/GPUI code, not complete parity with another file manager. The [requirements](REQUIREMENTS.md) distinguish product expectations from measured results.

| Area | Current implementation | Limits or remaining verification |
| --- | --- | --- |
| Browsing | Virtualized grid/list, responsive toolbar, draggable scrollbars, editable location, history, tabs, split view, session/scroll restore | Large-directory memory and navigation benchmarks |
| Preferences | Sectioned Settings, spring resizing, per-folder view/sort/zoom, saved searches and grouped shortcut editing | Broader shortcut/focus coverage and malformed-config recovery UX |
| Sidebar | Fixed existing XDG folders, persistent custom pins, tags, local locations and device discovery | Tags are path-keyed; remote/mount desktop coverage remains limited |
| Volumes | Mounted system volume is visible and opens directly; new mounts open their location; bounded mount/eject requests | Real authorization, disconnection and compositor combinations need testing |
| File actions | Copy/cut/paste, rename, bulk rename preview, new folder, Trash, permanent deletion and supported session-local undo | No redo or persistent undo; empty-file creation is a backend helper |
| Transfers | Measured progress, conflict choices, cancellation, queued requests and failed-source retry | No durable queue/crash journal; broader cross-filesystem recovery tests needed |
| Search | Recursive filename search, extension/size/date expressions and saved searches | No content search, database or indexing daemon |
| Previews | Lazy thumbnails, AppImage icon lookup and Quick Look | Format/helper availability and large-file behavior vary |
| Metadata | Properties, permission edits and background folder sizes | Full owner/group display and filesystem metadata coverage are not guaranteed |
| Tools | Archive browsing/creation/extraction, folder comparison, SHA-256 verification, duplicate review and desktop-assisted network access | Archive browsing is read-only and bounded; comparison does not synchronize; helper/backend availability varies |
| Storage | Real capacity, allocated-byte category scan, review of largest files, stop/rescan, cached dither textures and retargetable width springs | Categories are estimates; full scans can take time; unusual allocation semantics need testing |
| Appearance | System/explicit themes, translucent surfaces, themed prompts, high contrast and reduced motion | Native blur depends on compositor; full accessibility audit outstanding |
| Distribution | Local and CI x86-64 AppImage packaging, supported in-app update path | No universal distro/icon/driver certification; no generic system-package updater |
| Performance | Incremental work, directory caching, virtualized views and texture reuse | Startup/RAM/package-size and real-monitor FPS claims remain unbenchmarked |

## Automated checks

```sh
cargo test --locked
# After dependency caching:
cargo test --locked --offline
```

Tests cover configuration compatibility, navigation, models, operations, scanning, archive validation, update integrity, storage accounting, mount-root parsing, timeout handling, texture reuse and spring-width properties. Test counts and timings change with the code; use the test output rather than a hard-coded benchmark in the README.

The bookmark persistence test launches an isolated child with a temporary config directory. Desktop/file-operation tests must still use disposable files and an isolated HOME and XDG directories; do not use normal user Trash or configuration as fixtures.

## Desktop checks and gaps

Previous X11 checks exercised bulk rename/undo, split-pane batch transfers, pin persistence/reordering, session restoration, filtered searches, app launch/default selection in an isolated configuration, shortcut remapping, permission application, Trash restore, mounted-root navigation, storage cancellation/category review, and light/dark rendering.

Recent isolated X11 checks also covered 320/800/1100 px layouts, the compact Locations drawer, mouse scrollbar dragging, shortcut filtering/rebinding/cancellation, and a stationary Settings header while content expands and shrinks. Physical trackpad momentum and gestures remain unverified.

Headless/software-rendered checks do not establish smoothness on real GPUs or monitor refresh rates. Wayland behavior, real mount authentication, screen readers, unusual filesystems, cold packaged startup and sustained large-tree workloads remain separate verification tasks. No complete cross-distribution support matrix has been established.
