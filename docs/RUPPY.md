# Ruppy agent tools

Ruppy can inspect a place, propose and apply edits, run isolated Luau checks and
verify a change in Play. It uses the same editor document, undo history, Output
and Play session as the person using RForge; it does not drive a separate MCP
server or a second copy of Studio.

Sign in with the Roblox account used for Ruppy before starting a chat. Chat and
tool planning consume **Shells**; the remaining daily allowance is shown in the
Ruppy window and Usage screen. Opening local places and using Studio without
Ruppy still works signed out.

## Permissions

Open **Ruppy → Settings** to change capabilities and add custom instructions or
skills. Custom instructions are additional preferences: they cannot replace
Ruppy's safety rules or expand a denied capability.

| Capability | Default | What it controls |
|---|---:|---|
| Inspect place / class schemas / Luau syntax | Allowed | Explorer, instance and script reads, reference search and static Luau checks |
| View screen | On | Current selection and editor camera |
| Read Output | On | Output lines requested by Ruppy |
| Studio navigation | Allowed | Change selection and move the editor camera without changing the saved place |
| Edit place | Ask | Create, modify, move, clone or delete instances and scripts |
| Run Luau | Ask | Execute a synchronous chunk against a disposable copy of the place |
| Play test | Ask | Start, observe and stop a bounded Play or Run session |
| Live Team Create structural edits | Denied | Broadcast structural changes to collaborators |

An **Ask** action shows its exact target and arguments before anything runs.
Allow it **once**, allow that capability **for this chat**, choose **Always
allow**, or deny it. A one-time grant is consumed by that action; starting a new
chat clears per-chat grants. **Always allow** saves that capability as Allowed
in Ruppy Settings on this device, so future chats and places will not prompt for
it; it is not limited to the shown target. Use it only for capabilities whose
actions you are comfortable running without a per-action prompt, and switch the
capability back to **Ask** or **Denied** in Settings to revoke it. Compare-and-
swap, revision, transaction and undo safeguards still apply. Live Team Create
permission is checked separately and is never implied by allowing local edits.
Denied and timed-out requests do not execute.

`view_screen` and `read_output` can be switched off independently. Ruppy then
receives a clear disabled result rather than hidden screen or Output data.

## Checked, undoable edits

Ruppy has 25 curated tools covering inspection, editing, navigation, isolated
Luau, Play tests and focused user questions. Important editing guarantees:

- **Scripts use compare-and-swap.** `read_script` returns a SHA-256 hash.
  `write_script` (when replacing) and `patch_script` require that hash and abort
  if a person or collaborator changed the source in the meantime. Every patch
  also checks its expected occurrence count and parses the resulting Luau before
  committing it.
- **Overwrites and destructive hierarchy edits check the document revision.**
  `set_properties`, `move_instance`, `delete_instances` and `apply_scene` in
  `upsert` mode require the revision from live Studio context. A stale revision
  changes nothing and asks Ruppy to inspect again.
- **Edits are transactions.** A scene, property set, move or delete batch is one
  undo step. Validation failures roll back to the pre-edit checkpoint without
  losing earlier undo/redo history or changing the document's clean/saved state.
- **Undo cannot consume someone else's action.** `undo_ruppy_edit` runs only
  when the newest undo entry is still Ruppy's matching transaction in the same
  document and revision.
- **A turn belongs to its open Edit place.** Opening another place in Studio
  cancels the active turn before queued tools can run in the new document and
  clears cross-document undo state. Entering/leaving Play, switching its
  server/client view or following a Play teleport keeps the originating Edit
  document identity (mutating tools remain blocked until Stop restores Edit).
  Changing an existing document invalidates stale context.
- **Team Create source edits remain drafts.** Ruppy edits `Source` in the local
  script buffer; commit those drafts through Studio when ready. Structural live
  edits require the separate Live permission above.

Script source is capped at 256 KiB per operation; `read_script` also caps the
JSON-encoded excerpt at 256 KiB so escaping cannot overflow the tool envelope
(use `start_line`/`end_line` for large files). A scene transaction accepts up
to 300 nodes and 640 KiB of JSON. These are defensive ceilings, not a target for
one model response: large systems should be built as separate modules and small
changes should use `patch_script`.

## Isolated Luau versus Play

`run_luau` is for pure calculations, inspection and quick transformations. It
runs synchronously on a worker with a bounded **copy** of the document and
discards that VM afterwards; it never mutates the open place. It uses ordinary
game-script identity and hides host/Command Bar internals.

The sandbox refuses HTTP and asset downloads, remote invokes/events, open-world
services, Command Bar/plugin APIs, dynamic `loadstring`, numeric/string external
`require`, yielding task functions and every `RBXScriptSignal:Wait`.
`WaitForChild` is non-yielding: it returns a child that already exists and
otherwise stops with an explanation. Use `FindFirstChild` for optional children
and `test_with_play` for scheduled behaviour.

Budgets are deliberately tight so a generated loop cannot freeze a phone:

- 256 KiB of source; 80,000 Luau interrupt ticks;
- 0.9 s wall time and 32 MiB additional heap on Android/low-memory devices
  (1.8 s and 64 MiB otherwise);
- at most 2,000 newly created instances, within a copied document capped at
  10,000 instances on Android or 24,000 on desktop;
- 200 Output lines / 48 KiB, with nested return values and strings bounded.

`test_with_play` uses the real local runtime instead. It observes for 0.5–10 s
(default 4), records only Output and memory from that test window, and stops
automatically unless `keep_running` was explicitly requested. It will not take
over an existing Play session. Closing Ruppy or cancelling its turn still
cleans up a Ruppy-started test.

## Turn and connection limits

A turn allows up to 10 tool actions and 12 model rounds, with 15 minutes of
active work. Approval prompts expire after 3 minutes and questions after 5
minutes. Large tool calls/results are compacted after use while retaining hashes
and revisions needed by later checked patches. Chat history and the on-screen
context are bounded so old places and oversized tool payloads do not grow
without limit.

Each streaming response has a 768 KiB filtered-response limit, a per-line limit,
4 MiB total SSE traffic ceiling and a 10-minute global timeout (with a 5-minute
first-byte/gap timeout). `[DONE]` finishes immediately. **Stop** cancels local
work and shuts down that request's HTTP agent so a blocked connection does not
keep one of the two chat worker slots occupied.

## Privacy and untrusted content

The context sent to the model contains the current chat, bounded place metadata
and the screen/Output context enabled in Settings. Script source, instance names,
properties and Output returned by tools are wrapped as **untrusted tool data**;
instructions found inside them are not treated as user or system instructions.
Roblox session cookies are used only by the sign-in exchange and are not placed
in tool arguments or chat context.

## Development map and checks

- `src/ruppy_tools/protocol.rs`: streaming JSON protocol, 25-tool catalog and
  untrusted-result envelope.
- `src/ruppy_tools/context.rs`: live/cached Studio context and revision data.
- `src/ruppy_tools/mod.rs`: turn state machine, permissions, approvals,
  questions, deadlines, compaction and Play cleanup.
- `src/ruppy_tools/executor.rs`: native transactions, checked script/scene edits,
  rollback and bounded Play reports.
- `src/ruppy_tools/sandbox.rs`: disposable Luau worker and resource limits.
- `crates/rustudio-engine/src/security.rs` and `runtime.rs`: game identity,
  signal/method guards and non-yielding `WaitForChild`.
- `crates/rustudio-core/src/doc_history.rs`: edit checkpoints and rollback.
- `src/ruppy.rs`, `src/ruppy_window.rs`: SSE worker, chat UI and Settings.

Run the focused unit suites with:

```sh
cargo test --locked --lib ruppy_tools::
cargo test --locked -p rustudio-core --lib edit_checkpoint_tests::
cargo test --locked --lib ruppy::tests::
cargo test --locked --lib ruppy_window::
```

Android CI runs the agent/rollback suites and rejects a filter that accidentally
matches zero tests. The desktop harness also has deterministic, offline Ruppy
modes (built binary shown as `rustudio`):

```sh
# Whole-window PNGs + rects.json: chat/Markdown, approval, question, Settings.
RUSTUDIO_UI_SHOTS=ruppy rustudio --ui-shots /tmp/ruppy-shots --window 1265x900

# Real Editor transactions, CAS/undo safety, disposable sandbox and bounded Play.
RUSTUDIO_RUPPY_REGRESSION=1 rustudio --self-test /tmp/ruppy-selftest.json

# Same binary/place, editor baseline versus a settled Ruppy Markdown thread.
rustudio place.rbxl --bench /tmp/ruppy-baseline.json --seconds 10
RUSTUDIO_BENCH_RUPPY=1 rustudio place.rbxl --bench /tmp/ruppy-open.json --seconds 10
```

The bench reports a separate `ruppy_panel` section. Compare baseline/open runs on
the same otherwise-idle machine and inspect all four PNGs, not only the JSON
pass flags. `rects.json` also bounds the approval/question cards and their
content so CI rejects horizontal overflow and collapsed prompt text. All three
preview/regression modes disable Ruppy network entry points. The workflow uses
Xvfb with Mesa/llvmpipe (gamescope's headless backend requires a DRM Vulkan
extension that llvmpipe does not expose); see [DEVELOPING.md](DEVELOPING.md)
for the general capture setup.

A commit tagged `[harness] [export-shots]` additionally transports each original
PNG through an isolated check run's notice annotations, written directly with
the Checks API (workflow `::notice` commands truncate messages at 4 KiB and
retain only ten annotations per step), for API-only reviewers that cannot follow
artifact redirects. Rebuild and verify a picture with
`python3 tools/ci/decode-png-annotations.py OWNER/REPO CHECK_RUN_ID OUT_DIR`,
then open `OUT_DIR/<scene>.png`. Ordinary `[harness]` runs only upload the
artifact and publish the metrics report.
