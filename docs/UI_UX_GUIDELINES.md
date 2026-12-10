# UI/UX guidelines

Shark's established design is a compact, macOS-inspired Linux file browser implemented in GPUI. Floating surfaces, rounded controls and optional translucency are part of its current identity. Preserve that system instead of applying a separate GNOME/GTK, web, or third-party widget design to individual screens.

These are design requirements. They do not claim that every current control has passed a complete accessibility or narrow-window audit.

## Layout and hierarchy

- Keep file browsing as the main focus. Put advanced actions in Tools, context menus or Settings rather than the file search palette.
- Keep the location pill and toolbar compact, with shared control heights and aligned icon/text baselines.
- Use the tokens and helpers in `theme.rs`; group related controls with spacing before adding boxes or separators.
- Keep metadata quieter than names. Values such as sizes must remain readable and should not be squeezed by long paths.
- Truncate a path/name only when its full location can be reached through an appropriate review or Properties workflow.
- Preserve the floating sidebar and give it separation in both light and dark modes. Native blur support and fallback translucency are different states.
- Check layouts at smaller windows and larger text sizes. Controls should wrap or scroll appropriately rather than hide essential actions.

## Interaction

Use the [documented browser workflows](BROWSER_TOOLS.md) and default shortcuts in the [README](../README.md). Custom shortcuts belong to browser commands; editing text must retain its normal behavior.

A control needs a clear label, predictable pointer response and visible keyboard focus where it is focusable. Enter/Space should activate button controls, while Escape closes supported overlays. Restoring focus when a menu or panel disappears must not leave keyboard input attached to a removed element.

Drag/drop must retain its payload through pane/tab changes and show the grabbed item. Hover opening should require a deliberate delay so merely crossing a tab or folder does not immediately navigate. Keep non-drag navigation and transfer paths available.

Standard existing XDG folders are fixed sidebar entries. Custom pins are separately removable/reorderable and must survive normal restart. Mounted system storage opens its root directly and must not offer an eject action.

## Feedback and safety

- Respond to an action immediately with the correct pending state.
- Use real counts/bytes for progress. Indeterminate preparation should say so instead of showing a made-up percentage.
- Keep errors and recovery actions together; do not discard a failed rename's input or a failed transfer's retry information.
- Distinguish loading, no matches, an empty folder, a failed scan and a cancelled scan.
- Confirm destructive actions with the actual consequence, such as permanent deletion. Do not imply that all operations can be undone.
- Keep the primary action clear and secondary actions quiet. Color alone must not communicate selection, progress or error.

## Motion

Use motion to explain a changing state, not to decorate idle UI. Preserve current search/palette animation behavior unless the task specifically changes it.

For live storage updates, retain spring velocity when retargeting, avoid snapping to each scan batch, and reuse GPU texture tiles. Do not regenerate dithering or change its pattern phase every frame. Initial texture preparation belongs on a worker. Reduced Motion uses final values; settled transitions stop requesting animation frames.

Do not promise a hardware frame rate based on a headless screenshot, a mathematical spring test, or an average CPU reading. Check real monitors/compositors before making FPS claims.

## Appearance and accessibility

Follow system appearance where available, with explicit light/dark choices preserved. High contrast should improve text, borders and surface separation across panels and prompts. File-name text sizing should remain useful in grid and list views.

Keep icon controls named, focus visible, text contrast readable, and important information available outside hover alone. Storage categories need names and values in addition to colored segments. Screen-reader coverage, focus behavior in legacy overlays and desktop-specific accessibility remain items to test.

## Review checklist

Review the states changed by the task: idle, hover, focused, selected, disabled, pending, empty, failed and completed. Verify alignment, text size, clipping and scrolling with long filenames and real data. Retest the existing actions around a redesigned control so visual polish does not remove functionality.
