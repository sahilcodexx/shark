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
