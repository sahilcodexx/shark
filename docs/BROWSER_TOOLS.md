# Browser tools and workflows

This guide describes the current UI. Default shortcuts can be changed through Settings for supported browser commands; the [README](../README.md) has the default shortcut table.

## Navigation, tabs and split view

Use the location pill or `Ctrl+L` to edit a folder path. Back/forward and parent actions use the current tab's live navigation history. `Enter` opens a selected directory or launches a selected file with its desktop application.

`Ctrl+T` opens a tab, `Ctrl+W` closes it, and `Ctrl+Tab` / `Ctrl+Shift+Tab` cycle tabs. While dragging, hold over another tab for half a second to switch without dropping. Drop onto the target view or folder to transfer the payload.

Tools → Split View, or `Ctrl+D`, opens a second pane. Click a pane to activate it; its highlighted border identifies the pane receiving browser commands. Drag selected files between panes or onto folder destinations. Desktop drag interoperability still depends on the backend and source application.

## Selection and transfers

- Click selects an item; Ctrl-click toggles it and Shift-click selects a range.
- `Ctrl+A` selects all filtered items. Arrow keys move selection; dragging empty space draws a selection box.
- `Ctrl+C`, `Ctrl+X`, and `Ctrl+V` copy, cut, and paste selected paths.
- Internal drops move by default; holding Ctrl selects copy. External path drops use copy handling.
- Conflicts offer Keep Both, Replace, Skip, and Cancel.

A transfer requested while a job is busy is queued. The operation card shows measured bytes/items, average rate and estimated remaining seconds once totals are known. Preparing work has no invented completion percentage.

A transfer failure/cancellation holds the queue. Retry Failed retries only failed or unattempted sources; Start Next continues queued work and Clear Queue removes pending requests. Completed results are kept. Dismissing a completed/failed card discards its retry state and allows pending work to continue.

`Ctrl+Z` undoes supported completed moves, renames and Trash actions in this session. Changed items or occupied original locations can block reversal. Redo and persistent undo/queue recovery are not implemented.

## Rename and folder creation

`Ctrl+Shift+N` creates a folder through the existing name-entry workflow. `F2` renames one selected item; with multiple items it opens Bulk Rename. Tools → Bulk Rename also opens the batch tool when a selection exists.

Bulk Rename previews find/replace, a prefix, and optional starting numbering. Existing or duplicate destinations are rejected. Review the preview before Rename; errors retain the dialog. The batch attempts rollback on a later failure and reports locations it could not restore. Cyclic renames and non-Unicode names are outside the current bulk editor's supported cases.

An empty-file creation helper exists in the backend, but there is no documented New File UI action.

## Search and saved searches

`Ctrl+F` opens recursive filename search from the current folder. Results stream as the tree is visited. Use arrows and Enter to open a result, or Escape to close the palette. Hidden results follow the current UI filter. This is filename search, not content indexing.

Tools → Search Filters, or `Ctrl+Shift+H`, accepts name words and optional expressions:

```text
report ext:pdf min:500KB max:10MB after:2026-01-01 before:2027-01-01
```

Name words are combined; `ext:png,jpg` accepts multiple extensions. Sizes use binary units. Dates use UTC with an inclusive start and exclusive end. Search includes the selected starting directory and its subfolders.

Save & Search stores the expression and starting folder in Tools. The adjacent × removes a saved search. Clear filters or Escape returns from the advanced result view to normal browsing. Unreadable portions of a tree can limit results.

## Sidebar and volumes

Existing XDG Documents, Downloads, Pictures, Music and Videos directories are fixed entries without remove buttons. Use + beside Pinned to save the current directory as a custom pin, or drop a folder on the pin area. Custom pins can be reordered by dragging and removed with ×. Drop files onto a pin to transfer them into its directory.

Custom pins are saved in the configuration and survive normal restart. Fixed folders are resolved from XDG locations rather than depending on those custom records. Tags are stored by path; they are not inode-following filesystem labels.

Devices & Network uses `lsblk` for discovery. Each volume shows capacity and mount state. A mounted root volume appears as System (device-name) and opens `/` directly. Unmounted devices request mounting and open their discovered mount location after success. Mount/eject tools have a 60-second timeout and cancellation; system-critical mounts have no eject control.

Refresh Devices rescans the list. Authentication and desktop services can still prevent mounting. Connect to Server supports the implemented SMB/SFTP workflow through `gio`/GVFS; include the username in the URI when supplying a password.

## Properties, permissions and previews

`Ctrl+I` opens Properties for the selected item or applicable current location. It shows available size/type/date/location/permission information; Copy Path copies the location. Close it with its close button or Escape.

Owner, group and others read/write/execute flags are editable through Apply Permissions, subject to Linux authorization. The permission helper rejects symbolic links to avoid accidentally changing their targets. Permission edits are not part of general undo.

Space opens Quick Look for supported image/text content and helper-generated PDF/video previews. Use the desktop application for full playback or document interaction. Missing helpers and unsupported formats are reported rather than replaced with fake previews.

Right-click Open With lists compatible installed applications. Type to filter, select an app and Open. Always use for… explicitly saves a desktop-wide MIME default. Discovery/association use `xdg-mime`; direct launch uses `gio`. Desktop Chooser retains the portal fallback.

## Trash and archives

Delete moves selected items to the XDG data Trash. Shift+Delete requests permanent deletion with confirmation. Trash offers Restore Selected and Empty Trash; emptying permanently deletes contents and clears undo history. List rows show original locations, and grid/list views show available deletion dates. Missing dates are labelled Unknown.

Restore returns an item to its recorded original location without silently replacing an occupied destination. This implementation does not guarantee every per-volume desktop Trash convention.

Right-click Compress to ZIP or Extract Archive invokes the staged archive workflow. It requires `bsdtar`. Integrated browsing inside archives is not implemented.

## Folder sizes, duplicates and storage

### Folder sizes

Tools → Calculate Folder Sizes runs background traversal for directories in the active view and includes measured values when sorting by size. Navigation cancels that work. Symbolic links are skipped. These are logical content sizes, distinct from allocated blocks in Storage.

### Duplicate review

Tools → Find Duplicates compares same-size file contents using streamed SHA-256 hashes. It skips symlinks and additional hard links to the same inode, and checks for changes during reading. Review the groups and explicitly choose files before moving them to Trash. Nothing is automatically selected. Closing an active scan cancels it; files can still change after the comparison.

### Storage

Tools → Storage reads capacity for the filesystem containing the current folder and analyzes that volume in the background. Used, available and reserved capacity come from the filesystem. Categories are estimates based on allocated file blocks, names and locations.

Hover the dithered bar for a segment's size, or select a category to review its 30 largest readable files. Selecting a file row opens its containing folder. Browse Volume opens the mount root; Review User Caches opens the cache directory for manual review. No files are removed automatically.

Stop Scan preserves partial results; Rescan starts over. Closing the panel cancels its scan. Unclassified space can include unreadable data, unscanned files and filesystem overhead. Links and other mounted devices are skipped, hard links are deduplicated, and unreadable entries are counted. Compression, shared extents, snapshots and concurrent changes can affect accounting.

The map uses the pinned `dither-core` engine through Shark's existing renderer. Texture tiles are prepared on a worker and reused as GPU images. Segment widths use stable, retargetable springs instead of snapping to each scan update. Reduced Motion uses final widths and settled springs stop requesting extra animation frames. A first scan of a large volume can still take time; a smoother bar does not make the traversal instantaneous.

## Settings and persistence

Settings → Accessibility & Shortcuts provides reduced motion, high contrast, file-name text sizing from 11–24 px, and a searchable shortcut editor. Choose a command, press its new binding, or Restore Defaults. Conflicting bindings and reserved alternate keys are rejected. Browser command remapping does not replace normal text-editing behavior.

Shared buttons support visible keyboard focus and Enter/Space activation. New utility panels keep focus inside while open. Screen-reader behavior and legacy-overlay coverage still need broader verification.

View mode, sorting direction, folders-first and icon zoom are saved per directory. Normal startup restores valid tabs, active tab, scroll positions, split folder and active pane. An explicit folder argument starts there instead. Navigation history, selection, pending transfers and undo records are not restored after process exit.

Settings → Check for Updates supports the Linux x86-64 AppImage. It verifies the published update before replacing the writable image; reopen Shark to use it. It does not install a system package or register desktop launchers. See the [README](../README.md) for packaging and runtime tools.
