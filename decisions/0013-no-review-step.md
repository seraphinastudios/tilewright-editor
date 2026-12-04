# ADR 0013: no review step in the editor; agents edit their own copy

Status: accepted, 2026-12-03. Supersedes
[ADR 0003](0003-change-set-proposals.md).

The editor reviews every change before it is written: each edit is held
as a pending change with review text until Accept
([ADR 0002](0002-one-editing-engine.md)'s review gate refuses Accept when
that text is incomplete), a typed field value is a draft until Review, and
an agent's steps reach a person's world only as a change-set proposal that
the person applies step by step, each step through Review and Accept
([ADR 0003](0003-change-set-proposals.md)).

The owner decided on 2026-12-03 that the review part goes away completely:
maps and content always live in a git worktree or another versioned copy,
so there is always a difference to review afterwards.

## Owner decisions, 2026-12-03

1. **Desktop edits save at once.** Every edit publishes immediately as one
   transaction; Undo and Redo publish too. The review text, Accept,
   Cancel, the pending state and the review gate are removed from the
   desktop and the engine. A stroke or a fill is still one transaction and
   one undo step.
2. **Field drafts apply on Enter or on leaving the field**; Escape restores
   the stored value. There is no Review button.
3. **Agent proposals are dropped.** An agent edits its own git worktree or
   versioned copy of the content directly, through the same engine and
   grants, and the person reviews the difference afterwards. The
   provisioning helper's sandbox becomes that copy; the
   `tilewright-editor-proposal` crate and the desktop's proposal panel go.
4. **Deletion warnings and notes** that the review showed appear in the
   status line after the edit, and Undo reverses it.

What stays regardless: the transaction itself (atomic, recoverable
publication, and the blocked or uncertain-publication state), undo and
redo, the grants and profile checks, the refusal codes and the evidence
records.

## Delivery

Three pull requests, in order, because they share files:

1. **Drop proposals** (this decision's first step). The proposal crate
   (format, checks, apply, store) goes with everything that writes, opens
   or applies proposals: the desktop's proposal panel, its G key and map
   highlight, the prototype helper's `--proposal` option, the proposal
   evidence records, the runner's and the MCP editing server's `submit`
   and the sandbox's `proposals/` directory. The sandbox, the headless
   runner and the MCP editing server keep editing: what an agent accepts
   stays in the sandbox's `world/` copy. The engine's proposal-only
   support goes (`Session::dispatch_placing`,
   `Session::dispatch_placing_objects` and the fixed uid source behind
   them, and the apply-only `proposal.*` codes).
2. **Save on each edit**: the engine, the desktop, field drafts and
   warnings, as decisions 1, 2 and 4 say.
3. **Remove the review builder**, its limits and the `review.incomplete`
   and `pending.exists` codes if nothing uses them. ADR 0002's review gate
   goes with pull requests 2 and 3.

Pointing a sandbox at a git worktree is later work.

## Coordinator decisions for pull request 1, 2026-12-03

These are easy to revisit.

- **The Action JSON form stays, in the sandbox crate.** It was the
  proposal crate's (`decode_action`, `encode_action` and the action
  bounds); the runner's `edit` and the MCP editing server's `edit` tool
  take it. It moves to `tilewright-editor-sandbox` unchanged, and its
  description moves to [docs/SANDBOX.md](../docs/SANDBOX.md#the-action-json-form).
- **`proposal.invalid` and `proposal.budget` stay on the wire** for an
  action that is not in that form or exceeds a bound, so no client sees a
  new code in this step. Their names are historical; a rename to
  `action.*` is planned with pull request 3. Every other `proposal.*` code
  goes with the apply code that gave it.
- **The runner keeps `--client-label` and `--receipt-sha256`** as fields
  of its `status` reply only. The receipt digest ties a run to its
  provisioning record, and the label shows which client the operator
  named. A refusal's `step` member stays, always `null`, so replies keep
  their members.
- **`History::applied` and the step origins stay**: the runner's `accept`
  reply reads the uid a placement assigned from them.

## Not decided here

How a sandbox becomes a git worktree, how the difference is shown to a
person, and anything of the game's or another project's review guidance,
which is theirs to change.
