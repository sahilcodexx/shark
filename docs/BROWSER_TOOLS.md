# Browser tools

Open **Tools** beside the tabs for these actions. They use the existing theme and file-operation controls.

- **Split View** (`Ctrl+D`): browse two folders side by side. Click a pane to make it active; drag selected files to the other pane or one of its folders. The highlighted border marks the active pane.
- **Bulk Rename**: select files and press `F2`, or choose Bulk Rename in Tools. Preview find/replace, prefixes and optional numbering before applying. Existing destinations are rejected. `Ctrl+Z` undoes a completed rename.
- **Search Filters** (`Ctrl+Shift+H`): recursively search the current folder using name words and optional expressions such as `report ext:pdf min:500KB max:10MB after:2026-01-01 before:2027-01-01`. Sizes use binary units; dates use UTC, with an inclusive start and exclusive end. **Save & Search** adds the expression and starting folder to Tools; the adjacent × removes it. Clear filters or press Escape to return to normal browsing.
- **Calculate Folder Sizes**: calculate directory contents in the background, show their sizes in the active pane, and include them when sorting by size. Navigating away cancels the calculation. Symbolic links are not traversed.
- **Find Duplicates**: compare SHA-256 hashes of same-size files in the current folder and subfolders. Review groups and explicitly select files to move to Trash. Nothing is selected automatically; symlinks and additional hard links to the same inode are excluded. Cancel closes an active scan.
- **Pinned folders**: use the + beside Pinned to add the current directory, or drop a folder onto the pin area. Drag pinned rows to reorder them; × removes a pin. Drop files on a pin to transfer them into that directory.
- **Permissions**: open Properties (`Ctrl+I`) and edit owner/group/others read, write and execute flags. Changes apply only after **Apply Permissions**, subject to your Linux permissions. Links are rejected to avoid changing their targets accidentally.
- **Session restore**: tabs, active tab, scroll positions, split folder and active pane are saved automatically. A normal launch restores them; launching with an explicit directory opens that directory instead. Missing saved directories are skipped. Navigation history and selections are not persisted across app restarts.

## Everyday browsing

- **Folder preferences**: view mode, sorting direction, folders-first and icon zoom are saved for each directory. Reopening a directory restores its saved choices.
- **Drag across tabs**: hold a file over another tab for half a second to switch there without dropping it. Keep holding and drop onto the folder view or one of its folders.
- **Transfer queue**: paste or drop while a job is running to queue another transfer. The progress card shows the queued count, bytes, rate and estimated remaining seconds. A failure or cancellation holds the queue. **Retry Failed** retries only failed or unattempted sources, **Start Next** continues queued work, and **Clear Queue** removes pending jobs. Completed items are retained. Dismissing the card continues the queue. The queue lasts for the current app session; it is not a persistent job scheduler.
- **Open With**: right-click a file, choose Open With, type to filter compatible installed apps, select one, and Open. **Always use for…** saves a desktop-wide MIME association. Discovery uses standard XDG desktop files; direct launch requires the `gio` command and association changes require `xdg-mime`. **Desktop Chooser** keeps the portal chooser available when these tools or a compatible entry are missing.
- **Trash**: Restore Selected returns files to their original locations without overwriting existing files. Empty Trash asks before permanent deletion. Grid and list views show deletion dates; list rows also show original locations. Unknown dates are labelled rather than guessed.
- **Storage**: Tools → Storage reads capacity for the filesystem containing the current folder and analyzes it in the background. A dithered bar shows measured categories, unclassified/overhead space, reserved blocks and available space. Hover a segment for its size or select a category to review its 30 largest readable files. Browse Volume opens the mount root; Review User Caches opens the cache folder for manual review. Stop Scan preserves partial results; Rescan starts over. Classification is an estimate from filenames and locations, while capacity comes from the filesystem. Scanning counts allocated blocks, deduplicates hard links, skips symbolic links and other mounted devices, and reports inaccessible entries. A first scan of a large volume can take time; closing the panel cancels it. No files are removed automatically.
- **Settings → Accessibility & Shortcuts**: reduce motion, increase contrast, and change file-name text size from 11 to 24 px. Keyboard Shortcuts can filter commands, capture new bindings, reject conflicts, and restore defaults. Bindings affect browser commands; text editing retains its normal keys. Some alternate built-in keys are reserved. Tab and Shift+Tab reach shared buttons, with a visible focus outline and Enter/Space activation.

New panels contain keyboard focus until closed. Screen-reader behavior and compositor-specific desktop integrations still require testing on the target desktop.

## Devices and fixed folders

The mounted root filesystem appears as **System (device-name)** and opens directly at `/`. Devices show capacity and mount status. A newly mounted device opens its mount folder automatically; failures are shown in the operation card. Mount/eject requests time out after 60 seconds and can be cancelled. Critical system mounts have no eject control.

Documents, Downloads, Pictures, Music and Videos are fixed sidebar entries when their XDG directories exist. They cannot be unpinned. Additional custom pins are saved in the configuration and can be removed or reordered.

The storage texture uses the dependency-free [dither-core engine](https://github.com/DeepanshuMishraa/dither-kit-rs), pinned to revision `377b7203d4df63942dd535a4af8a5f8076f1d40d`. Shark paints its pixel grids using its existing GPUI backend; it does not add GPUI Kit or a second UI runtime.
