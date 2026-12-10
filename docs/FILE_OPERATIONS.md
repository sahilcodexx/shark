# File operations

The interactive transfer engine is in [`jobs.rs`](../src/filesystem/jobs.rs), coordinated by [`ui/features.rs`](../src/ui/features.rs). [`operations.rs`](../src/filesystem/operations.rs) contains lower-level/basic helpers. There is no separate GIO/GCancellable operation-manager implementation behind these controls.

## Supported actions

| Action | Current behavior |
| --- | --- |
| Open | Default desktop application, compatible-app chooser, or portal fallback |
| Copy / move | Background jobs, conflict planning, staging, measured progress and cancellation |
| Rename | No-replace destination handling; bulk rename has preview and collision validation |
| New folder | UI creation path; existing destinations are rejected |
| New empty file | Backend helper; no documented UI creation workflow |
| Trash | Move to the XDG data Trash with original-location/deletion metadata |
| Restore | Move back to the recorded original path without silently replacing a destination |
| Permanent deletion / Empty Trash | Explicit confirmation; no undo promise |
| Archive actions | Desktop-tool-assisted compression/extraction with staging and validation |
| Permissions | Explicit mode edit; link targets are protected by rejecting symlinks |

## Transfer lifecycle

The UI records source paths, destination and copy/move intent. Requests made while another job is busy enter the current process's transfer queue.

For conflicts, the planner asks for Keep Both, Replace, Skip or Cancel. Keep Both reserves unique names, including destinations planned earlier in the batch. Replace is an explicit user decision, not a default overwrite policy.

The job validates sources/targets and stages copies in the destination parent before committing. Same-filesystem moves can use a native no-replace rename. Cross-filesystem moves use staged copy followed by source removal. Linux `renameat2` and checked file opens support no-replace/link safety in relevant paths.

Copying streams file contents through bounded buffers. Cancellation and progress checks occur during traversal/copying. This is not a single transaction across an entire directory batch, and it is not a guarantee of crash-atomic cross-filesystem moves.

## Progress and queue controls

`jobs::Event::Progress` reports measured byte/item totals and the current name. The progress card calculates average speed and estimated remaining time from bytes and elapsed time. Unknown totals remain a preparing/pending state; ETA is an estimate, not a completion promise.

Completion reports undo records, errors, cancellation and failed/unattempted sources. A failure or cancellation holds the queue. Retry Failed retries those sources rather than repeating every completed item. Start Next continues queued work; Clear Queue removes pending requests. Dismissing a completed/failed card discards its retry state and allows the queue to continue.

The queue, retry state and undo stack are in memory. They do not survive app exit and are not a durable operation journal.

## Cancellation and partial outcomes

Cancellation means stop further work at supported checkpoints. It does not mean every earlier item was rolled back. Completed results are retained, and interrupted/failed work must remain distinguishable from success.

Bulk rename prevalidates names and collisions, uses no-replace renames, and attempts to roll back completed steps if a later step fails. A rollback failure reports retained locations. Cyclic renames and conflicting destinations are rejected rather than being silently staged into a different naming scheme. Bulk rename currently requires Unicode names it can edit safely.

Cross-device copies, source removal, filesystem errors and sudden process termination can create partial states. Do not infer full batch rollback, metadata preservation or power-loss recovery from the staging design.

## Trash and undo

Trash is stored beneath `${XDG_DATA_HOME:-$HOME/.local/share}/Trash`, with `files` and `info` directories. Metadata records an encoded absolute original path and a local deletion timestamp. The UI shows deletion dates and original locations where available. This implementation does not claim comprehensive integration with every per-volume desktop Trash convention.

Restore reads the metadata and moves the item back, creating the parent path when needed. An occupied original destination is not silently replaced. Empty Trash permanently removes the Trash contents after confirmation and clears undo history.

Undo supports completed move, rename and Trash actions while the app remains open. Records check item state and original-location conflicts before reversal. Changed items can block undo. Ordinary copies, permanent deletion, permission edits and general desktop actions are not universally undoable. Redo is not implemented.

## Other desktop operations

- Archive work uses `bsdtar`, validates member paths and stages output before publishing it. Unsupported formats or unsafe entries are errors.
- Open With discovers compatible XDG application entries. Remembering a choice changes the desktop-wide MIME association only after explicit selection.
- Mounted volumes navigate directly. Unmounted volumes use `udisksctl`, then reopen their discovered mount path. Mount/eject requests have a 60-second tool timeout and cancellation; critical system mounts have no eject control in the sidebar.
- SMB/SFTP access uses `gio` and available GVFS services. Authentication and backend availability remain desktop-specific.

## Safety checks for changes

Keep conflict revalidation, source preservation and meaningful error reporting in shared backend paths. Do not silently convert Trash failure into permanent deletion, treat cancellation as success, follow unexpected links, or delete sources before a successful cross-filesystem copy.

Use disposable fixtures for destructive tests and an isolated HOME and XDG directories for desktop/Trash/config checks. Existing automated coverage includes collision preservation, recursive-destination rejection, changed-item undo, interrupted copy, bulk-rename rollback and failed-source retry. Real mount authorization, abrupt disconnection and broad cross-filesystem recovery still require additional testing.
