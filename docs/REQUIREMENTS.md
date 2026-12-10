# Requirements

These requirements apply to the current Rust/GPUI application. They replace the earlier GTK4/GIO implementation blueprint. A requirement is a behavior or acceptance expectation; it is not evidence that every edge case or desktop environment has passed testing.

## Supported direction

- Target Linux with the enabled Wayland and X11 backends.
- Preserve native paths and Linux permission semantics.
- Use system appearance where available and retain explicit light/dark choices.
- Keep optional desktop integrations separate from core local browsing.
- Keep the application usable without an indexing service or database.

## Browsing and presentation

- Support local navigation, parent/back/forward, direct location editing, refresh, grid/list views, and sorting.
- Display entries progressively and virtualize visible rows; avoid a UI element for every item in a large directory.
- Preserve multi-selection, keyboard movement, tabs, split-pane interaction, and drag/drop previews.
- Restore supported per-folder preferences and session state; tolerate missing saved directories.
- Keep standard existing XDG folders fixed in the sidebar and save custom pins independently of temporary navigation.
- Display mounted system storage clearly, open mounted volumes directly, and expose recoverable mount failures.

## File operations and data safety

- Never silently overwrite an existing destination during creation or rename.
- Resolve transfer conflicts through Keep Both, Replace, Skip, or Cancel.
- Preserve useful errors and partial-completion information; cancellation is not equivalent to rollback.
- For cross-filesystem moves, complete the staged copy before removing the source.
- Treat Trash and permanent deletion as different actions. Do not fall back from failed Trash to permanent deletion.
- Confirm permanent deletion and emptying Trash. Do not describe either as undoable.
- Protect link targets and avoid recursive traversal through symbolic links in tools that promise not to follow them.
- Validate archive destinations and names at their trust boundaries.
- Keep undo limited to the operations and unchanged item states it can safely reverse.

The [operations guide](FILE_OPERATIONS.md) records current implementation boundaries. Redo, persistent undo, crash recovery, full metadata preservation, and complete cross-filesystem failure coverage are not guaranteed.

## Search, previews, and tools

- Run recursive searches off the UI thread and cancel obsolete searches.
- Support filename words and documented extension, size and date filters; distinguish no matches from a failed scan.
- Keep saved search roots and queries explicit. Optional indexing and full-text search remain future work.
- Request previews lazily, use background workers, and fail gracefully when a format/helper is unavailable.
- Show bulk-rename previews and reject conflicting destinations before applying the batch.
- Require explicit duplicate selection before Trash; do not assume matching names mean matching contents.
- Make permission changes explicit and report failure rather than silently applying a different mode.
- Report real storage capacity separately from category estimates and unclassified space. Keep scans cancellable and avoid automatic cache deletion.

## Responsiveness and resource use

Keep expensive scans, copying, hashing, preview generation, and storage analysis away from the UI thread. Use measured progress when available and an honest pending state otherwise. Scan updates and visual transitions should be independent: storage widths use retargetable springs and reuse cached textures instead of regenerating every dot each frame.

Caches should have documented limits and invalidation behavior. A directory-count limit is not a byte limit. Do not describe an unbounded lookup map as bounded memory, or arbitrary eviction as LRU.

Original engineering targets remain aspirational:

| Metric | Original target | Evidence required |
| --- | --- | --- |
| Idle RAM | Under 30 MB | Reproducible measurement on named hardware/build |
| Startup | Under 300 ms | Cold/warm and packaged/source runs measured separately |
| Small-folder navigation | Under 100 ms | Directory size, cache state and filesystem recorded |
| Installed size | Under 20 MB where practical | Binary, package and runtime dependencies distinguished |

These are not current measurements or release guarantees. Revise targets using measured baselines rather than adding unsupported speed claims.

## Accessibility and interaction

- Preserve clear labels, visible keyboard focus, and keyboard alternatives to pointer actions.
- Respect reduced motion and provide readable high-contrast presentation.
- Keep data understandable through labels and values, not color alone.
- Check long names, larger text, narrow windows, and both themes.
- Treat screen-reader support and compositor coverage as verification work until demonstrated.

## Acceptance and verification

A change is complete when its callers and persistence paths are updated, relevant failure cases are checked, tests fit its risk, and documentation describes its actual behavior. File-operation tests must use disposable files; configuration and desktop tests must isolate HOME and XDG state.

For performance comparisons, use the same hardware, filesystem, directory contents and cache state. Measure startup, idle/peak memory, large directories, search, thumbnail work and transfers. Existing automated tests do not replace packaged-build or real-desktop measurements.

See [feature status](FEATURE_STATUS.md) for the remaining verification work. Features outside the established scope require an explicit request, rather than being inferred from this requirements list.
