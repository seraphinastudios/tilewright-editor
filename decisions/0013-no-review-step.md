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

Pointing a sandbox at a git worktree was later work; see
[Sandbox as a git worktree](#sandbox-as-a-git-worktree-2026-12-05).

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

## Coordinator decisions for pull request 2, 2026-12-05

These are easy to revisit.

- **Agents publish at once.** The sandbox runner's and the MCP editing
  server's `edit` publishes into the sandbox's `world/` copy in the same
  call, and its reply carries what `accept` returned (`applied`, with the
  uid or uids a placement assigned) and the change's notes and warnings
  (`warnings`, `warnings_omitted`). `undo` and `redo` publish too; `undo`
  replies `applied: null`. `review`, `accept` and `cancel` are gone from
  both: calling one gets the runner's `request.unknown` or the server's
  unknown-tool answer. The replies' `state` loses `pending`, and its
  phase loses `pending`. After the recovery store refuses once, every
  later `edit`, `undo` and `redo` is refused with `recovery.failed`.
- **`undo` and `redo` are not idempotent** in the MCP annotations any
  more: they name no revision, so a retry takes a further step. `edit`
  stays idempotent, since a retry is refused as stale.
- **An edit that changes nothing is refused** with change.none: it would
  publish nothing and add no step. Before, it was prepared and its
  Accept published nothing.
- **A check before publication.** `Session::dispatch_checked` runs a
  check on the prepared change before anything is retained or
  published. The desktop uses it to refuse a change it cannot draw at its
  view, which before was prepared and then cancelled; nothing is saved.
  `Session::dry_run` prepares an action and drops it; tests use it to
  look at a transaction without publishing it, so they still run on
  platforms that refuse publication.
- **The catalog is checked again right before publication**, as Accept
  checked it, so a catalog changed by a check refuses before retention.
- **Notes stay the engine's.** `Session::notes` gives the notes and
  warnings of the last change a dispatch published, until the next
  published edit, Undo or Redo; the desktop shows the first warning (else
  the first note) in the status line, "Changes saved. ... Z undoes it."
  ("Y redoes it." after an Undo), and all of them in the details below
  it.
- **Field drafts** apply on Enter, on the draft's button (now "Apply"),
  or when the pointer presses anywhere else, and a press that applies a
  draft does nothing else. A draft that was not edited just closes, by
  any of them. Escape and Discard restore the stored value. A draft
  whose action is refused, by the tools or by the engine, stays open
  with its refusal; one whose change was saved closes.
- **Demonstration.** The scripted demonstration keeps its frame names;
  frames that showed a pending change show the saved result, and its
  Cancel steps became Undo.
- **Left for pull request 3:** the review builder (`review.rs`: `Review`,
  `PendingSummary`, its limits), which the engine no longer calls; the
  codes `pending.exists`, `pending.none` and `review.incomplete`, which
  nothing produces now; and the rename of `proposal.invalid` and
  `proposal.budget` to `action.*`.

## Coordinator decisions for pull request 3, 2026-12-05

These are easy to revisit.

- **`proposal.invalid` and `proposal.budget` are renamed `action.invalid`
  and `action.budget`.** This is a wire change: the sandbox runner's and
  the MCP editing server's refusals of an action not in the Action JSON
  form, or over a bound, carry the new codes, and a client that matched
  the old ones must match the new ones. Nothing else about those
  refusals changes.
- **The review builder goes whole.** `review.rs` (`Review`,
  `PendingSummary`, the review limits and the source excerpt it built)
  had no user left; nothing of it moves. The status line's notes and
  warnings are the engine's `Session::notes`, which never used it, and
  the runner bounds its `warnings` member itself. Tests that tested only
  the builder go; the engine tests that used it keep what is still real
  (a large edit publishes; a dry run shows the prepared files, result
  and notes and publishes nothing).
- **`pending.exists`, `pending.none` and `review.incomplete` are gone.**
  History's `NothingPrepared` stays, since History's own prepare and
  commit can still be called out of order, but the session prepares every
  step it commits in the same dispatch, so it maps to
  `internal.unexpected`.
- **`History::pending()` stays.** Each dispatch reads the prepared change
  through it between preparation and publication (its notes, the
  change.none rule and the check), and a blocked session shows the change
  it kept with it.
- **The desktop's status panel is named for what it is.** Its internals
  that were still called "review" (the panel's rectangle, its scroll,
  its lines) are now "details", and its drawing function is
  `status_panel`. The second preparation of the shared text field after a
  layout pass is gone: that pass changes only the toolbar banner and the
  status words, never the field's row.

## Sandbox as a git worktree, 2026-12-05

The owner decided on 2026-12-05: the provisioning helper's sandbox can be
a git worktree of the content repository (`--repository`, `--base`,
`--world-path`), and the private copy stays for worlds that are not in
git; nothing commits, so the worktree's `git status` and `git diff` are
the record and the person or the agent's harness commits; plain git
shows the difference, with no editor view. The coordinator's design
points, easy to revisit
([docs/SANDBOX.md](../docs/SANDBOX.md#a-sandbox-that-is-a-git-worktree)
has the details):

- **The runner keeps its rules.** Only the Python helper runs git; the
  runner protocol does not change, and `--mcp` works the same way.
- **Git never writes the checkout.** A repository's configuration can
  make git run commands (hooks, an fsmonitor, filter drivers,
  transports), also conditionally, through an `includeIf` that matches
  only in a new worktree or on an `agent/` branch; a first design that
  switched settings off by name was shown to miss such a filter in
  review. So git runs only plumbing that applies no filter and writes no
  work-tree file: `rev-parse`, `for-each-ref`, `ls-tree`, `cat-file
  --batch`, `check-attr`, `worktree add --no-checkout`, `read-tree`
  without `-u`, and for a rollback `worktree remove --force` and
  `branch -D`. The helper writes every file of the commit itself, as
  stored, through descriptors (directories 0700, files 0600 or 0700 when
  executable, since World refuses a transaction whose files reach
  different audiences). Git runs with a clean environment, no transport
  (`GIT_ALLOW_PROTOCOL` empty), no lazy fetch, umask 077 and bounded
  output; hooks, fsmonitor and the rest are switched off on its command
  line as defence in depth. Checkout conversions do not apply, so a
  repository with a `filter` attribute anywhere (but `filter=lfs`
  outside the world) or a `working-tree-encoding` is refused: the
  person's git would clean or re-encode those files and show changes the
  agent never made. The attributes are checked before anything is made
  and again from the new checkout.
- **Everything is checked before anything is created:** the repository,
  the commit, every path of the commit's tree (as git's own path check
  with NTFS protection, at most 128 parts, nothing missing), the world
  path (a tree at the commit, within the copy's limits, with no link,
  submodule, Git LFS pointer or filter attribute), the editor
  (executable), Python 3.11 and git 2.40, the free branch name and where
  the sandbox goes (on persistent local storage, not inside the
  repository or its git directories).
- **A late failure rolls back** what that run made (its worktree entry
  and checkout, its branch, its sandbox child) and names anything it
  could not remove. A run that started is never removed automatically.
- **The branch is `agent/<name>/<UTC time>-<8 hex digits>`**, from the
  operator's actor, sanitised to a valid branch name.
- **Receipt `/2` only for worktrees.** A worktree sandbox's receipt is
  `tilewright.sandbox-provision/2`, with the repository, the resolved
  base commit, the branch and the world path; a copy's stays `/1`, byte
  for byte as before.
- **What a run leaves:** the sandbox, its branch and its `git worktree
  list` entry; the docs say how to remove them by hand. Recovery stays in `<sandbox>/recovery/`, outside the
  checkout.
- **The prototype helper does not change.**

## Not decided here

A view of the difference in the desktop, commits by the helper, and
anything of the game's or another project's review guidance, which is
theirs to change.
