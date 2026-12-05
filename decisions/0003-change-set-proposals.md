# ADR 0003: change sets as proposals applied step by step

Status: superseded by ADR 0013.

[ADR 0013](0013-no-review-step.md) (2026-12-03) dropped proposals: an agent
edits its own copy and the person reviews the difference afterwards. The
proposal crate, its documentation and the desktop's proposal panel were
removed; the text below is kept as it was, and its links to
`docs/PROPOSALS.md` point at that file as it last stood.

Issue #57 lets agents edit worlds. The owner decided on 2026-11-14 that an
agent edits and accepts only in its own provisioned copy (a sandbox) and
submits a proposal; only a person applies a proposal to their world,
through Review and Accept, and no agent tool publishes to the project. On
2026-11-15 the owner decided how:

1. A proposal step holds the typed Action and its sealed transaction.
   Applying a proposal dispatches each Action again under the person's
   grants and requires the result to equal the recorded transaction. A
   proposal applies only to the exact revision it was made from (strict
   base).
2. The person reviews it step by step through the normal Review and Accept.
3. Sandboxes are made by the provisioning helper, one per run, with a
   `proposals/` directory; no agent tool makes sandboxes; the person points
   the desktop at the proposal file; nothing is deleted automatically.
4. The agent's actor comes from the operator's flag; the client's
   self-reported name is an untrusted label; steps a person applies carry
   the person's actor, and the evidence maps them to the proposal.

Decision (the format and its checks, applying a proposal and the store, as
library code):

- A new crate, `tilewright-editor-proposal`, holds the format, its checks,
  applying and the store: applying needs `Session` and the store needs the
  World toolkit's confined file access, as the recovery crate does, while
  the ui crate stays free of file access. The
  read-only observe and MCP crates still name neither sessions nor
  proposals. The crate uses only dependencies the workspace already has;
  SHA-256 comes from the World toolkit's own digest.
- History gains a read-only `History::applied` (its undo stack). The
  Session keeps each step's origin (its Action, actor and placed uid)
  beside History's undo and redo stacks and moves it exactly as History
  moves the entry, so an undone step leaves the list and a redone one
  returns with its Action. Nothing published or recorded changes.
- `Session::dispatch_placing` prepares a placement with a given uid, for
  one dispatch, so a recorded placement can be prepared again exactly.
- Steps applied by a person carry the person's actor. The sealed
  transaction holds the actor only as its top-level `actor` member (its
  `base` and `result` are digests of file bytes), so a step prepared again
  must equal the recorded one in every other member, compared in the
  strict reader's canonical form and in order.
- A differing catalog revision is allowed and reported: every step is
  checked against the person's own grants anyway.
- A refused step (stale base, diverged, refused by the engine) leaves
  nothing pending and can be tried again; only the person's Cancel stops a
  proposal; a stale outcome found when a step is settled does not stop it
  either.
- A proposal applied part-way can be resumed from the one position of its
  chain the world is at (2026-11-15, coordinator decision, easy to
  revisit); `begin` stays strict-base. Resuming widens nothing, because
  every remaining step is dispatched again and reviewed.
- The store writes `proposal-<body digest>.json` with the recovery store's
  durable sequence. It never writes to the final name and refuses a
  different file there; same bytes are success. With World 0.2.0 a
  same-user process that ignores the lock can race the absence checks
  (docs/PROPOSALS.md says exactly where).
- The proposal codes join the engine's `RefusalCode` list.

The digests detect corruption, not forgery by a same-user agent; safety
comes from dispatching again under the person's grants, the strict base
and the person's review of every step. [docs/PROPOSALS.md](https://github.com/seraphinastudios/tilewright-editor/blob/b5fa5d6531db6a9a04deea0d0633afe379c9e71c/docs/PROPOSALS.md)
describes the format. MCP editing tools and the desktop's proposal review
are later work, as are rebasing a proposal onto a newer world and
reviewing it as one change.

## Addendum: sandboxes and the headless runner (PR 6b, 2026-11-15)

The provisioning helper's sandbox mode and the headless runner
([docs/SANDBOX.md](../docs/SANDBOX.md)) implement owner decisions 3 and 4.
Decisions made with them (coordinator and PR worker, easy to revisit):

- The sandbox mode is a sibling entry point, `tools/provision-sandbox.py`,
  that loads the prototype helper's directory, mount, identity and copy
  code from beside it. `tools/provision-prototype.py` is unchanged, so the
  prototype mode's behaviour and output are byte for byte what they were.
- Each start makes a new child `sandbox-<UTC time>-<random>` of a fixed
  parent, so one launch configuration can be started again and again;
  sandboxes are never reused or deleted. A sandbox has `world/`,
  `recovery/` and `proposals/`, and no `evidence/`: the runner writes no
  evidence. The helper prints nothing on standard output and execs the
  runner, so the runner's streams are the client's.
- A sandbox actor must be `agent:` followed by a name; the helper and the
  runner both refuse anything else, so a sandbox step can never carry a
  person's or the prototype's actor. The client label is optional,
  untrusted, 1 to 256 bytes.
- The receipt digest reaches the runner as an argument from the trusted
  helper, which hashes the exact bytes it wrote; the runner holds no
  descriptor for the receipt.
- The runner is its own crate, `tilewright-editor-sandbox`, which names
  the session and the proposal crate; the read-only observe and MCP crates
  cannot name it. The request reader names no path type
  (`tools/check-architecture.sh`). Its line protocol is plain JSON lines,
  not MCP; PR 6c wraps it. An edit's action is the proposal format's
  Action form, so there is one wire form for Actions.
- Undo and redo in the runner mirror the engine: each prepares a reviewed
  change that `accept` publishes or `cancel` drops.
- After a submit the session goes on. A later submit records every applied
  step from the sandbox's start, a new proposal with a new digest; the
  same steps give the same file again, written once.
- Replies are capped at 256 KiB; lists that do not fit are cut from the
  end and counted, with a `cut` flag. Accept is always gated on the
  engine's own review.
- The bounded line reader moves from the MCP crate to the observe crate
  (`line`), unchanged, so both servers read lines the same way.
- The runner confines what its requests can do, not a same-user process
  with a shell or file tools; against that, safety rests on the person's
  review when applying, as for proposals generally.
- A failed publication blocks the run for good: steps not yet submitted
  stay unsubmitted, and the sandbox cannot be restarted (its recovery store
  has records). A new sandbox is the way forward, so agents submit after
  each batch worth keeping. Refusals carry the engine's code in `engine`
  whenever the engine decided them.
- After the recovery store refuses one record it refuses every later one,
  so the runner answers every later Accept at once with `recovery.failed`
  and `status` shows `recovery_failed`; submit still works. Any run end
  leaves a sandbox that cannot be restarted once a step was accepted.
- The helper copies the world from the descriptor it checked before making
  the sandbox, and closes every descriptor it holds or inherited but the
  three, as `/proc/self/fd` lists them (failing closed without it).

## Addendum: the MCP editing server (PR 6c, 2026-11-15)

Owner decisions this follows: 2026-11-14 (hand-written JSON-RPC over
stdio, MCP revision 2026-07-28 only; agents edit and accept only in their
own sandbox and submit proposals) and 2026-11-15 (sandboxes from the
helper, one per run; the actor from the operator's flag). Decisions below
are the PR worker's unless marked as the coordinator's; all are easy to
revisit.

- The editing tools are a separate server in a separate crate,
  `tilewright-editor-mcp-sandbox`, started by `tools/provision-sandbox.py
  --mcp` as `tilewright-editor sandbox-mcp` with the runner's options: the
  same provisioning, descriptors and clean standard output, so one fixed
  command starts it again and again, each start on a new sandbox. The
  JSON-lines runner is unchanged.
- The read-only MCP crate gains one seam, an `Endpoint` (the protocol
  loop) over a `Tools` trait (instructions, list, call, a log line), and
  exposes its `Observer` (the observe tools on one world, with `reload`)
  and its schema DSL. The read-only server is an endpoint over its own
  tools, and its replies are byte-identical. The dependency goes one way:
  the editing crate names the MCP crate, never the reverse, and the MCP
  crate's architecture checks are unchanged.
- Every editing tool is one runner request through a new typed entry
  point, `Sandbox::respond`, so its structured content is exactly the
  runner's reply, refusals included (`isError: true`, the runner's code,
  engine code, step and message). Arguments a tool does not take are the
  runner's `request.invalid`. There is no `quit` tool: closing standard
  input ends the session, and steps not submitted are lost.
- `edit`'s input schema is an `anyOf` over the 15 kinds with exactly their
  members; the proposal decoder stays the authority. The server writes a
  fraction-free number in an integer member as an integer before decoding,
  so schema and server agree on `3.0`; cell order, UTF-8 byte lengths and
  field value budgets are what the schema cannot express.
- Annotations (coordinator, 2026-11-16): no tool is marked destructive,
  because everything an editing tool changes is inside one disposable
  sandbox copy (`cancel` drops only a pending change that can be prepared
  again; `undo` reverses `accept`), the design's "sandbox only, undoable";
  every tool idempotent and closed-world. The specification's stricter
  reading, "only additive updates", would mark `accept` and `cancel`
  destructive. Deviation from the brief, which said none of the editing
  tools is read-only: `status` and `review` modify nothing and are marked
  read-only (PR worker, kept by the coordinator).
- Input schemas use only keywords draft-07 and 2020-12 read alike (review
  of #81): `anyOf`, not `oneOf`, where choices already exclude each other
  through consts (the action kinds, the portal target, an editing result's
  success and refusal), and fixed-length arrays as `items` with
  `minItems`/`maxItems`, not `prefixItems`. The read-only server's
  `render.region` changes the same way; that width and height are at
  least 1 is now said in its description and checked by the server only.
- The observe tools run on the sandbox world, reloaded from the copy
  whenever the sandbox revision moved, and only when an observe tool is
  called; a pending change is not observed, cursors go stale after an
  accept, and `refresh` is not offered.
- The runner's reply cap is lowered to 85 KiB in this server, so that both
  copies of a reply stay within the read-only server's 256 KiB result
  bound; the runner's own cutting and counts apply unchanged.
- The confinement is of the protocol, not of the operating system, as for
  the runner. No MCP client product was tested.

## Addendum: the desktop opens a proposal (PR 6d-1, 2026-11-16)

Owner decisions this follows, 2026-11-16: the person opens a proposal with
`provision-prototype.py --proposal FILE`, which copies the file into the
person's session and passes a descriptor; the person's own edits between
steps are allowed, and the panel says when the world moved and offers to
undo or to continue from the matching step; before preparing, the panel
shows the step in words with its tile and nothing from the recorded
transaction; the helper gains `--actor human:<name>` (default
`editor:prototype`), so changes the person accepts carry their name. From
2026-11-15: step by step through the normal Review and Accept, "step k of
n", the agent's actor, whether the step matched its recording; Cancel stops
the proposal; each applied step is a normal undo entry and recovery record;
the evidence maps applied steps to the proposal's digest.

The PR worker's decisions, easy to revisit
([docs/PROPOSALS.md](https://github.com/seraphinastudios/tilewright-editor/blob/b5fa5d6531db6a9a04deea0d0633afe379c9e71c/docs/PROPOSALS.md#applying-in-the-desktop) has the details):

- One control under the panel and the free **G** key: prepare the next
  step, or continue (resume) from where the world is. Preparing goes
  through the same funnel as every edit (dispatch, recovery descriptor,
  rebuild, report), and the progress is settled after every action that
  takes it. The desktop never dispatches Accept for the person; only the
  `--reference --demo-script` evidence run, which opens no window, accepts
  each step as the scripted demonstration accepts its own edits.
- The panel's state is derived once per layout from the reading the
  funnel's settle stores after every action (the only place the session
  changes), the stored refusal and the session; nothing is settled or
  copied to lay the panel out. An applied step the person undid reads "Step k
  undone: prepare it again (or Redo)", and preparing first resumes the
  progress at the world; refusals other than a refused or diverged step
  (a world that moved, a pending change) are shown through the session's
  state rather than kept.
- Rows: the block is capped at 240 logical pixels so the sidebar stays
  usable at the minimum window (review of #82); one fitted line for the
  header, label and editor rows, three wrapped lines for the step's words
  (deciding facts first), two for the state line; least important lines
  go first. Proposal and world strings are escaped with the observe
  crate's set and a backslash and cut at 48 characters. The step is
  described from the committed world, so a pending step reads the same as
  before it was prepared.
- Every row and the Review status lead with the fact that matters, so a
  one-line cut never hides it: "Proposal <digest>, recorded actor: X",
  "Recorded by another editor build (…): steps may diverge", "Step k of n
  matches its recording (recorded as X)". A caveat row appears when the
  actor is not `agent:<name>`; such a proposal is not refused (the format
  allows any actor; the person decides). Coordinator, 2026-11-16.
- The block's cap grows with the window to a third of the sidebar; while
  a step is refused or diverged the catalog notice outranks the counts
  and the words' third line.
- Evidence: `proposal-open.json` and `proposal-step-<sequence>.json`
  (six-digit sequence over every applied step, so re-applying after an
  undo never collides); a frame's `proposal` member only while one is
  open. The recovery record named is the one the applying Accept retained.
  A record that cannot be written leaves the step applied and says so;
  its number is not reused.
- With a window, `--demo-script` and a proposal are refused; with
  `--reference` the scripted run applies the proposal instead of the
  demonstration.
- The engine's Reopen keeps the session's History, so the progress
  survives it; a new start resumes.
