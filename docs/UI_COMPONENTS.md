# UI components

Shark renders native GPUI elements. This is a map of existing controls and owners, not a proposed GTK widget hierarchy. Reuse these helpers and state paths before adding another component layer.

## Shared primitives

[`theme.rs`](../src/theme.rs) defines `ThemeColors`, spacing/radius/size tokens, icon helpers, button looks, segmented controls and floating-panel shadows. Shared buttons provide keyboard focus styling and appropriate enabled/disabled presentation. Embedded SVG assets come from [`assets.rs`](../src/assets.rs).

Use the shared primary, secondary, ghost and destructive looks consistently. Preserve accessible names for icon-only actions. A disabled look alone is not permission to leave a destructive handler active; its caller must still enforce the prerequisite.

## Browser surface

| Surface | Owner | State or behavior to preserve |
| --- | --- | --- |
| Header/location pill | `ui/window.rs` | History actions, direct path editing, view controls, search and menus |
| Sidebar | `ui/window.rs`, `ui/advanced.rs`, `ui/features.rs` | Fixed XDG folders, custom pins, local locations, tags, devices and network entries |
| Grid/list | `ui/window.rs` | Uniform-list virtualization, sorted/filtered indices, selection, thumbnails and drop targets |
| Tabs | `ui/features.rs` | Independent live history/selection/scroll; delayed activation during drag hover |
| Split view | `ui/advanced.rs` | Active/inactive pane state, stable ordering and cross-pane transfers |
| Search palette | `ui/window.rs` | File/folder search, keyboard selection, moving highlight and width/preview transitions |
| File context menu | `ui/window.rs` | Existing open, transfer, archive, rename, Trash and properties actions |

Do not recreate a control solely to change its styling. Preserve scroll handles, stable element IDs and drag payloads when updating the layout.

## Dialogs and utility panels

- [`ui/prompt.rs`](../src/ui/prompt.rs): the shared themed prompt builder for supported GPUI prompts, including high-contrast colors.
- `ui/window.rs`: Settings, Properties, path/name editing and existing menu overlays.
- `ui/advanced.rs`: bulk-rename preview, search-expression form, duplicate review and permission controls.
- `ui/comfort.rs`: compatible-app selection, shortcut capture/filtering and accessibility settings.
- [`ui/storage.rs`](../src/ui/storage.rs): volume capacity, the dithered storage map, category legend, file review and scan controls.

Properties can close through its close control or Escape. Duplicate review requires explicit selection before invoking Trash. App selection can remember a MIME default only through its explicit option. Storage review opens locations; it does not clear caches automatically.

Utility overlays preserve browser focus on transitions. New utility panels constrain keyboard focus while open. Broader legacy-overlay and screen-reader behavior remains part of accessibility verification rather than an assumed guarantee.

## Operation and update feedback

The operation card is owned by `ui/features.rs`. It shows pending work, measured progress, completion/errors, queue count and relevant Cancel/Dismiss/Retry/Start Next controls. Keep recovery actions beside their retained error state.

The AppImage updater has separate state and UI in `ui/updater.rs` and Settings. Its checking, downloading, installing and failed states must not be substituted with the file-transfer queue's status.

## Motion and storage textures

Use existing GPUI animation facilities and the parameters in `ui/spring.rs` where appropriate. Storage widths use stable native springs that retain velocity when targets change. The same small dither tiles are prepared off the UI thread and reused as GPU images; render code should not recreate the raster grid on every animated frame.

Honor reduced motion. Keep the dotted pattern stable as geometry changes, retain actual scan values in labels, and stop scheduling extra frames when settled. Do not add continuous shimmer merely to indicate that a background scan is running.

## Verification

Check both themes, high contrast, keyboard focus, Escape, large text, long paths, active/inactive pane selection and the disabled/pending/error states affected by a change. Use the [browser tools guide](BROWSER_TOOLS.md) as the behavior reference and the [UI/UX guidelines](UI_UX_GUIDELINES.md) for presentation rules.
