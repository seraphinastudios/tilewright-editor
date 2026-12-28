# Agent sandboxes

An agent edits a world only in its own sandbox: a fresh private copy, or
a fresh git worktree of the content repository
([below](#a-sandbox-that-is-a-git-worktree)), that the provisioning
helper makes for one run. There it edits through the
same editing engine the desktop uses, under the same grants, and each
edit, undo and redo is published into the sandbox's copy, `world/`, at
once. What it published stays there; a person reviews the difference
against the world it was copied from afterwards
([ADR 0013](../decisions/0013-no-review-step.md), which replaced the
change-set proposals of
[ADR 0003](../decisions/0003-change-set-proposals.md)).
Nothing in the runner's protocol lets an agent reach the person's world:
the runner opens nothing but the directories it is given, and every edit
publishes into the sandbox's own copy.

That confines what the runner's requests can do. It is not an
operating-system sandbox: a process running as the same user with a shell
or file tools can read and write the person's world, the sandbox's
receipt, `world/` and `recovery/` directly, and start a runner of its
own. Give such an agent only the runner, or its MCP tools
([docs/MCP-EDITING.md](MCP-EDITING.md)). Safety against anything written
outside the protocol rests on the person's review of the difference
before they take any of it into their own world.

A sandbox serves one run of the runner. Once a step was published it
cannot be started again; what was published stays in its `world/` copy
after the run ends, whether by `quit`, the end of input, a crash or a block.

This page describes `tools/provision-sandbox.py`, which makes a sandbox and
starts the runner in it, and the runner's line protocol
(`tilewright-editor sandbox`, crate `tilewright-editor-sandbox`). Both are
Linux only, as editing is. With `--mcp` the helper starts the MCP editing
server instead, which offers the same requests as MCP tools
([docs/MCP-EDITING.md](MCP-EDITING.md)).

The owner decided (2026-11-14 and 2026-11-15): an agent edits only in its
own provisioned sandbox; no agent tool makes sandboxes or
touches the person's world; sandboxes come from the provisioning helper,
one per run, and are never deleted automatically; the agent's actor comes
from the operator's flag, and the name a client gives itself is only an
untrusted label. On 2026-12-03 the owner dropped the proposal an agent
submitted from its sandbox: the person reviews the sandbox copy's
difference instead, and each edit is published at once, with no review
step ([ADR 0013](../decisions/0013-no-review-step.md)). On 2026-12-05
the owner decided that a sandbox can be a git worktree of the content
repository, that nothing commits (the worktree's `git status` and
`git diff` are the record), and that plain git shows the difference, with
no editor view; a private copy stays for worlds that are not in git.

## Starting a sandbox

```sh
python3 tools/provision-sandbox.py \
  --world crates/tilewright-editor-testkit/fixtures/prototype-neutral \
  --destination-parent /absolute/private/sandboxes \
  --actor agent:example --client-label "example client" \
  --editor target/debug/tilewright-editor
```

The command is fixed, so an operator can give it to a client as the command
that starts its server: every start makes a new sandbox.

| Option | |
|---|---|
| `--destination-parent DIR` | An existing directory on persistent local storage. Each start makes a new child of it. |
| `--world DIR` | The world to copy, as data. It is only read. Give this, or the three git options below. |
| `--repository DIR` | Instead of `--world`: the top of a git work tree; the sandbox is a new worktree of it ([below](#a-sandbox-that-is-a-git-worktree)). Needs `--base` and `--world-path`. |
| `--base REF` | With `--repository`: the commit the worktree starts at, any name git resolves to a commit. |
| `--world-path SUBDIR` | With `--repository`: the world's directory in the repository, relative and normalised (no empty, `.` or `..` part, no trailing slash, never `.git`). The runner edits it. |
| `--actor agent:<name>` | The actor of every step: `agent:` and a name, 1 to 256 printable ASCII characters in all, not ending with a space (the engine's actor rule, with the prefix required, so a sandbox step can never pass for a person's). |
| `--client-label TEXT` | Optional. An untrusted label, 1 to 256 bytes of UTF-8, recorded in the receipt and reported by the runner's `status` as given, escaped. It is never an actor. |
| `--editor PATH` | The trusted editor executable. Without it the helper makes the sandbox and stops. |
| `--mcp` | Start the MCP editing server, `tilewright-editor sandbox-mcp`, with the same options, instead of the runner ([docs/MCP-EDITING.md](MCP-EDITING.md)). Needs `--editor`. |

The helper:

1. checks the actor and the label, that the platform is Linux, that the
   editor exists, that the world opens as a directory and is not a link
   (it keeps that descriptor and copies from it, so a path changed after
   the check is never read), that the parent is not the world or inside
   it, and that the parent is on persistent local storage (it refuses
   tmpfs, ramfs, overlay, network and unknown file systems), before it
   creates anything;
2. creates a new child `sandbox-<UTC time>-<16 random hex digits>` with
   mode 0700, never an existing one, and in it `world/` and `recovery/`,
   each 0700, and checks that the three are distinct;
3. copies the world, from the descriptor it checked, into `world/` with
   exactly the prototype helper's rules
   and limits (`tools/provision-prototype.py`: regular files and
   directories only, no links or special files, at most 131,072 entries and
   1 GiB, files 0600, everything synced);
4. writes the receipt `provision.json` (0600, synced), then one line to
   standard error;
5. checks the directories' identities and mounts again, and replaces itself
   with `tilewright-editor sandbox`, passing `world/` and `recovery/` as
   open descriptors, with the actor, the label and the receipt's SHA-256.
   Nothing else crosses: it lists its open descriptors in `/proc/self/fd`
   and closes every one above 2 but the two, its own
   (the sandbox itself and its parent among them) and any it inherited from
   whoever started it, whatever their number, above a lowered open-file
   limit too. If `/proc/self/fd` cannot be listed it starts nothing (the
   runner reaches its directories through `/proc/self/fd/N` anyway).

It prints nothing on standard output (only `--help`, which an operator
asks for, does): that is the runner's protocol, and
the runner's standard input and output are the helper's own. The line on
standard error is `tilewright sandbox: ` and a JSON object with ASCII
escapes, `{"sandbox": ..., "receipt": ..., "receipt_sha256": ...}`, at most
8 KiB (paths too long for that are left out, and the sandbox's name is
given instead). A refusal is one line on standard error, its detail
escaped the same way, and a non-zero exit.

A sandbox is never reused, adopted or deleted, not even after a failure
part-way: what was made is kept for inspection. (A worktree sandbox that
fails before the runner starts is rolled back instead,
[below](#making-it).) Remove old sandboxes by
hand when they are no longer wanted.

```text
sandbox-20261115T182752Z-48f54df1c1ee2413/
  provision.json      the receipt
  world/              the copy the runner edits; every edit publishes here
  recovery/           the inverse of every published change
```

The receipt of a copy (`tilewright.sandbox-provision/1`, unchanged by
the worktree option) records the platform, the
identity of the three directories (device, inode, owner, mode and mount),
what was copied (files and bytes), the actor and the label. Its SHA-256 is
the `receipt` the runner's `status` reports, which ties a run to its
receipt. The prototype helper's `--proposal` option and its receipt's
`proposal` member were removed with the proposals
([ADR 0013](../decisions/0013-no-review-step.md)); its receipt is
otherwise unchanged.

## A sandbox that is a git worktree

```sh
python3 tools/provision-sandbox.py \
  --repository /path/to/content-repository --base main \
  --world-path worlds/example \
  --destination-parent /absolute/private/sandboxes \
  --actor agent:example --editor target/debug/tilewright-editor
```

With `--repository`, `--base` and `--world-path` in place of `--world`,
the sandbox's world is a new git worktree of the content repository, on a
new branch, and the runner edits the world path inside it. Each edit, undo
and redo is published into the worktree's files at once, as into a copy.
Nothing commits: the worktree's `git status` and `git diff` are the
record of what the agent published, and the person, or the agent's
harness, commits it and opens a pull request in the content repository.
The runner and its protocol do not change, and with `--mcp` the MCP
editing server works the same way.

### Git never writes the checkout

A repository's configuration can name commands for git to run: hooks, an
fsmonitor, filter drivers, transports. It can do so conditionally, too,
for example through an `includeIf` that only matches inside a new
worktree or on an `agent/` branch, so a list of settings to switch off
cannot be complete. The helper therefore never asks git to do anything
that could run one of them. Git only:

- reads: `rev-parse`, `for-each-ref`, `ls-tree`, `cat-file --batch`
  (without `--filters`, so a blob's bytes as stored) and `check-attr`;
- registers the worktree and its branch: `worktree add --no-checkout`,
  which writes only the checkout's `.git` file;
- writes the checkout's index: `read-tree COMMIT`, without `-u`, so no
  file in the work tree is read or written;
- after a late failure, removes what the run made: `worktree remove
  --force` (which, forced, checks no status) and `branch -D`.

The helper writes every file of the commit itself, from `cat-file`'s
bytes. Every git command also has a fixed argument list, never a shell,
with `--` before paths and `--end-of-options` before the base, and runs
with umask 077, its output read as it comes and bounded (64 MiB; nothing
reaches the helper's standard output), and a clean environment: none of
the caller's variables (no `GIT_DIR`, `GIT_WORK_TREE` or other `GIT_*`),
no system or global configuration, no replace objects, no lazy fetch
(`GIT_NO_LAZY_FETCH`) and no transport at all (`GIT_ALLOW_PROTOCOL`
empty, which a repository's `protocol.<name>.allow` cannot widen), and a
fixed identity for the branch's reflog. As defence in depth, settings
given on its command line (`GIT_CONFIG_COUNT`), which win over the
repository's own and its includes, switch off hooks
(`core.hooksPath=/dev/null`), the fsmonitor, sparse checkout, credential
helpers, automatic maintenance and submodule recursion.

Because files are written as stored, nothing of the repository's
checkout conversions applies: no filter, and no `core.autocrlf`,
`core.eol`, `text` or `eol` (a file keeps the line endings it is stored
with). The person's own git looks at every file again later (the index
is written without the files' status, so the first `git status` reads
each one) and would clean or re-encode a file whose stored bytes are not
its checked-out form, showing changes the agent never made. So a
repository is refused if any file in its tree has a `filter` attribute,
except `filter=lfs` outside the world (cleaning a stored LFS pointer
gives the same pointer), or a `working-tree-encoding`; a world file is
refused with any filter, LFS among them. Line-ending conversions are
not refused: a file stored with LF shows no change, but one stored with
CRLF and marked `text` shows as modified in the person's `git status`,
as it does in a plain `git worktree add` of the same commit.

### Checks before anything is created

Besides what it checks for a copy (and, for both, that the editor is an
executable file), the helper checks:

- that it runs on Python 3.11 or later and git 2.40 or later
  (`shutil.rmtree` on a descriptor for a rollback, and
  `git check-attr --source`);
- that the repository is the top of a git work tree, and that the base
  resolves to a commit (it is resolved once, and everything after uses
  the commit);
- the commit's whole tree, from one bounded listing: every path one git
  itself would put in an index (as observed of git's own path check,
  with its default NTFS protection: no empty, `.` or `..` part, no
  `.git` or `git~1` in any case, nor followed by spaces, dots or an NTFS
  stream `:...`, also as a part between backslashes, and no link named
  `.gitmodules` or one of its short names), no path twice, at most 128 parts, links at most 4,095 bytes,
  and no object missing (a missing object is refused as an incomplete
  repository; it is never fetched). The listing is read up to 64 MiB,
  so a repository of more than about 600,000 entries is refused too;
- every file's `filter` and `working-tree-encoding` attributes at the
  commit, as above (`git check-attr`, which runs nothing);
- that the world path is valid and is a directory at that commit,
  holding only regular files and directories within the copy's limits
  (131,072 entries, 131,072 files, 1 GiB counted as the stored blobs'
  bytes, 32 levels), with no link, no submodule, no Git LFS pointer and
  no file with a `filter` attribute;
- that the new branch's name is free (no branch has it, and none is
  named as a directory or file of its path);
- that the destination parent is not inside the repository's work tree
  or its git directories.

Links and submodules elsewhere in the repository are written as git
writes them: a link as a link, a submodule as an empty directory.

### Making it

Then it makes the sandbox as for a copy, with `checkout/` and `recovery/`
in it, and:

1. runs `git worktree add --no-checkout -b BRANCH -- <sandbox>/checkout
   COMMIT`, on the new branch `agent/<name>/<UTC time>-<8 hex digits>`
   (`<name>` is the actor's name with every character but letters,
   digits, `_` and `-` made `-`, at most 64 characters, or `agent` if
   none is left), and checks, through the descriptor it holds, that git's
   `.git` file is all that appeared in the directory it made;
2. checks the attributes again from the checkout, so that what the
   person's git will see there (a conditional include, for example, that
   only matches in the checkout) is checked too;
3. writes the commit's tree into `checkout/` through descriptors, never
   following a link: directories 0700, files new (exclusive create) 0600,
   or 0700 for a file stored as executable, so git sees no mode change,
   as World's transactions need (they refuse files that reach different
   audiences); then syncs every file and directory;
4. runs `git read-tree COMMIT` in the checkout for its index, and checks
   that HEAD and the branch are at the commit;
5. passes `<sandbox>/checkout/<world path>`, opened through descriptors
   one directory at a time, to the runner as its world, with
   `recovery/`.

Every directory it makes is set to 0700 whatever the caller's umask.

If any of this, or anything up to starting the runner (the runner's
`exec` among it), fails, the helper rolls back what this run made, and
only that: the worktree entry and its checkout, the branch (if it still
points at the base commit), and the sandbox's child. It first opens the
destination parent again by path, and checks that it, the sandbox's
child and its `checkout/` are each the directory this run made; if one
is not, it removes nothing, not even the worktree entry or the branch,
and says so. The refusal says `refused and rolled back`, what was
removed, and what was left.

A limit: the helper holds the sandbox's directories by descriptor, but
git is given the checkout's path. A process running as the same user
that swaps one of the path's directories in the instant between the two
could make git register the worktree elsewhere; the helper then finds no
`.git` file in the directory it holds and refuses. Its rollback checks
the directories' identities first: if the path still leads to the other
place, it removes nothing and says so; if it leads back to the run's
own directories, the rollback goes on by path, and the refusal names
whatever git would not remove. In the instant between that check and
`git worktree remove --force`, the same swap could still point git at
the other place. This is the same-user boundary the rest of this
page describes.

The receipt is `tilewright.sandbox-provision/2`. It records what `/1`
does, with the roots `session`, `checkout`, `world` (the world path in
the checkout) and `recovery`, and in place of `copy`:

- `git`: `repository` (the repository's path), `base` (the resolved
  commit), `branch`, `world_path` and `checkout` (`checkout`, the
  checkout's name in the sandbox);
- `world`: the world path's files and their bytes, counted as the stored
  blobs' sizes.

```text
sandbox-20261205T182752Z-48f54df1c1ee2413/
  provision.json      the receipt
  checkout/           the worktree; the runner edits checkout/<world path>
  recovery/           the inverse of every published change
```

### What a worktree sandbox leaves

Besides the sandbox, a worktree sandbox leaves its branch and an entry in
the repository's `git worktree list`. Nothing removes any of them after
a run that started (only a failure before the runner starts is rolled
back). To review and remove one by hand:

```sh
git -C <sandbox>/checkout status        # what the agent published
git -C <sandbox>/checkout diff
# ... commit it, or not ...
git -C <repository> worktree remove --force <sandbox>/checkout
git -C <repository> branch -D <branch>  # once nothing needs it
rm -r <sandbox>                         # the receipt and recovery/
```

`--force` is needed when the checkout has changes git has not committed.
If the sandbox was removed first, `git -C <repository> worktree prune`
removes the stale entry.

## The runner

`tilewright-editor sandbox --world-fd N --recovery-fd N --actor
agent:<name> --receipt-sha256 HEX [--client-label TEXT]` is started by the
helper only. It takes each option once and nothing else, no path at all,
and refuses to start without the two descriptors (distinct, none a
standard stream), on another platform than Linux, with an actor that lacks
the `agent:` prefix, or when the recovery store refuses: the recovery
directory must be private (0700, no access control list), on a checked
local file system, and empty; it is locked for the run, so a second runner
on the same sandbox is refused. The world
is opened with the prototype's source budget, its catalog with the preview
loader, and a session with the given actor.

Standard error gets one line when the runner is ready
(`tilewright-editor sandbox: ready actor=... revision=...`, escaped), and
one line for each request line too long to read. Nothing else is written
there.

## The line protocol

Each request is one JSON object on one line of standard input; each gets
exactly one reply, one JSON object on one line of standard output, in
order, flushed. A line may end in CR LF. Requests are read with World's
strict JSON reader: no comments, no duplicate keys, no trailing data. A
request has the member `request` and, for `edit`, `action`; any other
member is refused. This is a plain line protocol, not MCP: the MCP editing
server ([docs/MCP-EDITING.md](MCP-EDITING.md)) serves the same requests,
through the same code, as MCP tools.

Every reply has `ok` (whether the request was done), `request` (the
request's name, or `null` when the line named no known request) and
`state`, the session after the request:

```json
"state":{"revision":"…","phase":"ready","undo":1,"redo":0}
```

`revision` is the sandbox world's committed source revision; `phase` one of
`ready`, `retaining`, `publishing`, `blocked`; `undo` and `redo` History's
depths. An edit, undo or redo is published in its request or refused;
only an uncertain publication, which blocks the session (below), leaves a
change behind.

A refusal (`"ok":false`) has `code`, a stable code; `engine`, the engine's
own code when the engine decided the refusal (the same as `code` for an
engine refusal, and `null` for the runner's `request.*` codes and the
Action JSON form's `action.*` codes); `step`, always `null` (it named
the proposal step a refusal concerned, and stays so replies keep their
members); and `message`, for people (at most 4 KiB before escaping; it may
quote world text, as data).

A refusal changes nothing and the session goes on, with one exception: a
refusal that leaves the session blocked. See below.

### A blocked sandbox

A publication that fails or cannot be verified after the inverse was
retained (`publish.failed`, `publish.unverified`), or anything else that
leaves World's history needing a reload, blocks the session: `state.phase`
is `blocked`, and from then on every request but `status` and `quit` is
refused with `session.blocked`. The sandbox cannot be started
again: its recovery store holds records, and the runner refuses a store
that is not empty. The same holds for a runner killed during an `edit`,
`undo` or `redo`, from the moment it begins to retain the inverse. The way forward is a new
sandbox; the old one, and what its copy holds, is kept for inspection.

A retention that fails (`recovery.failed`, at the recovery store's limits
of 1,024 records or 64 MiB too) does not block the session: nothing was
published, and `status` still works. But the recovery store refuses every
record after its first failure, so no later `edit`, `undo` or `redo` in
this run can succeed; the runner answers each of them at once with
`recovery.failed` and says so, and `status` reports
`recovery_failed: true`. Start a new sandbox; the steps published so far
are in this sandbox's world copy.

Every run ends this way in one respect: once a step was published, the
sandbox's recovery store holds records, so the sandbox cannot be started
again after the run ends, whether by `quit`, the end of input, a crash or
a block. What was published stays in its copy.

| Request | Does | Reply members besides `ok`, `request`, `state` |
|---|---|---|
| `status` | Nothing. | `actor`, `client` (the label or `null`), `editor` (the version string the binary reports for itself, as `tilewright-editor version` prints it: the release version in a package, `0.1.0-dev` in any other build), `receipt` (the receipt's SHA-256), `catalog` (the catalog revision), `catalog_verified` (whether the catalog and its resources still verify), `view` (`plane`, `layer`, `bounds` `[x, y, width, height]`: where grants apply; the sandbox's view is always the catalog's `view.bounds`, which lies in the catalog's edit area, so it edits under the same rule as the desktop, [ADR 0011](../decisions/0011-view-window-and-edit-area.md)), `recovery_failed` (whether the recovery store refused a record in this run, after which no `edit`, `undo` or `redo` can succeed). |
| `edit` | Makes one edit and publishes it into `world/` at once, after retaining its inverse in `recovery/`: `action` is one Action in [the Action JSON form](#the-action-json-form), the one the MCP editing server takes too. Its `expected` must be the current `state.revision`. A `set_field` value is written in `serde_json`'s form, object keys sorted ([ENGINE.md, Field values](ENGINE.md#field-values)). An edit that would change no file is refused with `change.none`. | `applied`: the step it added (`before`, `after` and `placed`: the uid a `place` assigned, the list of uids a `place_objects` assigned in object order or a `draw_road` assigned its wall pieces in insertion order, else `null`); `warnings` and `warnings_omitted`. |
| `undo` | Undoes the last step, publishing its inverse into `world/` at once. | `applied`: `null`, since an undo removes a step; `warnings` and `warnings_omitted`. |
| `redo` | Redoes the last undone step, publishing it into `world/` at once. | `applied`: the step it added again; `warnings` and `warnings_omitted`. |
| `quit` | Ends the run after replying. The end of standard input does too. The sandbox cannot be started again once a step was published; what was published stays in its copy. | None. |

`warnings` holds the published change's notes and warnings
([ENGINE.md](ENGINE.md#what-the-engine-owns), `Session::notes`): a note
for every object it adds, a warning for every object it removes that
something still names, and so on. They never refuse anything; `undo`
reverses the change. When a reply would pass 256 KiB, the runner keeps the
first warnings that fit and counts the rest in `warnings_omitted`. The
change was published whole whatever fitted in the reply.

`review`, `accept` and `cancel` are gone with the review step
([ADR 0013](../decisions/0013-no-review-step.md)): they are
`request.unknown` now.

### Codes

The engine's codes ([docs/ENGINE.md](ENGINE.md#refusal-codes)) come back
as they are, for example `grant.missing`, `revision.stale`,
`change.none`, `recovery.failed`, `history.nothing_to_undo`. An `action` that is not
in the Action JSON form is refused with `action.invalid` (or
`action.budget` for a string, stroke or value over its bound). They were
called `proposal.invalid` and `proposal.budget`, from the proposals the
form was first written for, until
[ADR 0013](../decisions/0013-no-review-step.md)'s third step renamed them;
a client that matched the old names must match the new ones. `submit`, which recorded proposals, is
gone: it is `request.unknown` now. Every request but `status` and `quit` can be refused
with `session.blocked`.

The runner's own codes, for lines that are not a request it can read:

| Code | The line |
|---|---|
| `request.too_large` | is longer than 64 KiB; it is skipped to its newline without being kept. |
| `request.not_utf8` | is not UTF-8. |
| `request.parse` | is not one strict JSON value (an empty line among them); the message names World's reader code. |
| `request.invalid` | is not an object, has no string `request`, or has a member its request does not take. |
| `request.unknown` | names a request that does not exist. |

### Limits

| Limit | Value |
|---|---|
| Request line | 64 KiB, without its newline. |
| Request JSON | One line, no comments, 4 + 8 levels deep, 12,800 values, 4,096 array items and 256 object members, numbers at most 128 bytes; large enough for every action in the Action JSON form. |
| Reply line | 256 KiB; lists are cut to fit, as above. |
| Message | 4 KiB before escaping. |
| History and recovery | The engine's and the recovery store's: 1,024 records, 64 MiB. Past them the store refuses (`recovery.failed`) and no later `edit`, `undo` or `redo` in the run can succeed. |

### World text is data

Every string in a reply, world text among it, is written by the observe
crate's JSON string writer: quotes, backslashes, control characters and
invisible, bidirectional and other characters that change how text reads
are escaped (`\uXXXX`), so a reply is always one line of printable JSON and
world text cannot end a string or a line. The warnings are the
engine's, which already mark such characters. Lines on standard error are
escaped too: the runner's with the editor's terminal escaping, the
helper's as JSON with ASCII escapes.

## The Action JSON form

The `edit` request's `action`, and the MCP editing server's `edit` tool's
([docs/MCP-EDITING.md](MCP-EDITING.md)), is one edit Action in this form,
as the sandbox crate's `decode_action` reads it and `encode_action` writes
it. Change-set proposals recorded steps in it until
[ADR 0013](../decisions/0013-no-review-step.md) removed them; the form
itself is unchanged. Its two refusal codes are `action.invalid` and
`action.budget` (formerly `proposal.invalid` and `proposal.budget`).

An action is an object with a `kind` and exactly the members of that kind,
each always present; an absent option is `null`. The exceptions are a
height edit's `walkable`, a ramp's or a road's `check_walkable` and a
stroke's, a fill's or a road's `by_terrain`, which are written only as
`true` and left out otherwise. `expected` is the revision its author saw, 64 lowercase
hexadecimal digits. Coordinates are integers within ±(2^53 − 1), the World
format's range; layers fit 32 bits; strings are at most 4,096 bytes and
hold no NUL.

| `kind` | Members besides `kind` and `expected` |
|---|---|
| `move` | `uid`, `x`, `y` |
| `set_field` | `uid`, `field`, `value` (any JSON value, nested at most 8 deep and 64 KiB encoded, as the engine allows) |
| `paint` | `plane`, `layer`, `grid`, `x`, `y`, `proto` (string, or `null` to erase where the catalog grants it, [ADR 0014](../decisions/0014-erase.md)) |
| `paint_stroke` | `plane`, `layer`, `grid`, `cells` (1 to 4,096 `[x, y]` pairs, distinct and in increasing order, the engine's own rule for a stroke), `proto` (string or `null`, as for `paint`); optionally `by_terrain` (`true`) |
| `fill_terrain` | `plane`, `layer`, `grid`, `x`, `y`, `proto` (string or `null`, as for `paint`), `contiguous` (`true` or `false`); optionally `by_terrain` (`true`) |
| `scatter_terrain` | `plane`, `layer`, `grid`, `cells` (as for `paint_stroke`), `palette` (a catalog palette's name), `seed` (an integer from 0 to 4,294,967,295) |
| `adjust_heights` | `plane`, `layer`, `cells` (as for `paint_stroke`), `amount` (an integer from -1,024 to 1,024, not 0); optionally `walkable` (`true`) |
| `flatten_heights` | `plane`, `layer`, `cells` (as for `paint_stroke`), `target` (an integer from -1,024 to 1,024); optionally `walkable` (`true`) |
| `smooth_heights` | `plane`, `layer`, `cells` (as for `paint_stroke`), `kernel` (the integer 1); optionally `walkable` (`true`) |
| `ramp_heights` | `plane`, `layer`, `from`, `to` (`[x, y]` tiles, two different ones at most 4,096 apart along x and along y), `radius` (an integer from 0 to 8), `from_height`, `to_height` (integers from -1,024 to 1,024); optionally `check_walkable` (`true`) |
| `cliff_heights` | `plane`, `layer`, `from`, `to` (as for `ramp_heights`), `radius` (an integer from 1 to 8), `drop` (`"left"` or `"right"`), `top`, `bottom` (integers from -1,024 to 1,024, `top` above `bottom`) |
| `draw_road` | `plane`, `layer`, `points` (2 to 256 `[x, y]` tiles, no tile twice in a row, consecutive ones at most 4,096 apart along x and along y, and a line of at most 4,096 tiles over all segments, each joint counted once; past that, `action.budget`), `heights` (`null`, or one integer from -1,024 to 1,024 per point), `style` (a catalog road style's name), `radius` (`null`, or an integer from 0 to 8), `seed` (`null`, or an integer from 0 to 4,294,967,295); optionally `check_walkable` and `by_terrain` (`true`) |
| `paint_zones` | `plane`, `layer`, `cells` (as for `paint_stroke`), `zone` (string or `null`) |
| `remove` | `uid` |
| `remove_objects` | `plane`, `layer`, `cells` (as for `paint_stroke`), `protos` (`null`, or 1 to 64 strings, distinct and in increasing order); optional `skip_layers` (1 to 64 render layers, distinct and in increasing order, written only when some are skipped) |
| `place` | `plane`, `layer`, `x`, `y`, `proto`; optional `facing` (a string, written only when given: a value the prototype's catalog `facing` member offers, [ADR 0022](../decisions/0022-facings.md)) and one of `mix` or `variant` (a string, written only when given: a mix or a variant of the World's prototype, [ADR 0025](../decisions/0025-looks.md)) |
| `place_objects` | `plane`, `layer`, `x`, `y` (the anchor tile), `objects`: 1 to 64 objects, each `{"proto", "offset": [dx, dy]}` with `dx` and `dy` integers from -4,095 to 4,095 and optionally one of `mix` or `variant` (as for `place`) |
| `scatter_objects` | `plane`, `layer`, `cells` (as for `paint_stroke`), `entries`: 1 to 32 objects, each `{"proto", "weight"}` with `weight` from 1 to 10,000 and optionally one of `mix` or `variant` (as for `place`), `density` (an integer from 1 to 1,000), `distance` (an integer from 1 to 16), `ground` (`null`, or `{"grid", "values"}` with 1 to 256 strings, distinct and in increasing order), `seed` (an integer from 0 to 4,294,967,295) |
| `rename_zone` | `plane`, `zone`, `name` (string or `null`) |
| `set_zone_parent` | `plane`, `zone`, `parent` (string or `null`) |
| `create_zone` | `plane`, `zone`, `name`, `parent` |
| `delete_zone` | `plane`, `zone` |
| `create_anchor`, `move_anchor` | `plane`, `anchor`, `x`, `y` |
| `delete_anchor` | `plane`, `anchor` |
| `set_portal` | `uid`, `target`: `null`, `{"kind": "anchor", "plane", "anchor"}` or `{"kind": "location", "plane", "layer", "at": [x, y]}` |
| `reorder` | `uid`, `to` (`"up"`, `"down"`, `"top"` or `"bottom"`) |
| `set_sub_layer` | `uid`, `sub_layer` (an integer from -32,768 to 32,767) |
| `set_look` | `uid`; optional one of `mix` or `variant` (as for `place`), neither for the mix `default` |

Selection, history and reopen actions (`Select`, `ClearSelection`,
`Undo`, `Redo`, `Reopen`) have no form: the runner has requests of its
own for undo and redo.

An action says what is meant, not its result; the engine works the result
out from the sandbox world and its catalog when it is dispatched
([docs/ENGINE.md](ENGINE.md)). A `fill_terrain` names where the fill
starts, the terrain and fill or replace, not its cells
([Fill and replace](ENGINE.md#fill-and-replace)). A `scatter_terrain`
names the stroke's cells, the palette and the seed, not the values
([Scatter](ENGINE.md#scatter)). An `adjust_heights` names the cells and
the amount, a `flatten_heights` the cells and the target, a
`smooth_heights` the cells and the version of the averaging rule
(`kernel`), never the heights; the range and the view come from the
catalog ([Raise and lower](ENGINE.md#raise-and-lower),
[Flatten](ENGINE.md#flatten), [Smooth](ENGINE.md#smooth)). A `kernel`
other than 1 is refused as an unknown kind is: no reader can know what
another version means. A `ramp_heights` names its two points, its radius
and the heights at its two ends, never the heights between them
([Ramp](ENGINE.md#ramp), [ADR 0015](../decisions/0015-ramp.md));
`"check_walkable": true` refuses a ramp too steep to walk, or one whose
tiles are not all joined through side neighbours (radius 0 off an axis,
where a side step cannot cross every hop), instead of changing it, and
`"check_walkable": false`, or the member on any kind but a ramp or a road,
is refused, as is `walkable` on a ramp. A `cliff_heights` names its
two points, its radius, the side that drops and the heights of its two
shelves ([Cliff](ENGINE.md#cliff), [ADR 0017](../decisions/0017-cliff.md));
it has neither `walkable` nor `check_walkable`, either of which is refused
on it, and a cliff whose points are one tile or whose `top` is not above
its `bottom` has no form. A `draw_road` names its points, the heights at
them, its style, its radius and its seed, never the cells or values it
writes ([Draw road](ENGINE.md#draw-road),
[ADR 0019](../decisions/0019-draw-road.md)); whether the style needs
heights or a seed is the engine's question when the step is prepared,
and a road with a point twice in a row, or heights not one per point, has
no form; its `"check_walkable": true` refuses a graded road too steep to
walk, as a ramp's does, and its `"by_terrain": true` paints by terrain, as
a stroke's does. Its wall pieces come from the style too, never from the
action ([ADR 0020](../decisions/0020-road-walls.md)): the form has no
member for them. A `remove_objects` names its cells and its
filter, `null` for every granted prototype, never the objects it removes,
which the engine finds on the cells when the step is prepared
([Remove objects](ENGINE.md#remove-objects),
[ADR 0018](../decisions/0018-remove-objects.md)); an empty filter, or one
out of order, has no form, and more than 64 prototypes is
`action.budget`. Its optional `skip_layers` names render layers whose
objects stay, as the desktop records the layers it hides (ADR 0021, E3):
left out for none, never `null` or empty, distinct and in increasing order,
at most 64 (`action.budget`); a name that is not a render layer is the
engine's `target.unknown`. `"walkable": true` on a height edit applies the
ramp clamp of [Keep walkable](ENGINE.md#keep-walkable) after the edit's
own rule; `"walkable": false`, or the member on any other kind, is
refused (each action has one form). `"by_terrain": true` on a
`paint_stroke` or `fill_terrain` matches the terrain of the profile's
transitions rather than the raw value ([By terrain](ENGINE.md#by-terrain),
[ADR 0016](../decisions/0016-by-terrain.md)): a stroke of a terrain's
first prototype keeps the variants of that terrain, and a fill or replace
from a cell of a terrain covers every value of that terrain, again
keeping the variants of the terrain a first prototype paints; the engine
refuses it with input.invalid off the transitions' terrain layer.
`"by_terrain": false`, or the member on any kind but those and
`draw_road`, is refused. A `place_objects` is a stamp
([Stamps](ENGINE.md#stamps)): its objects are written into the action,
never named, and each object's layer and fields come from the catalog's
grant of its prototype, as for `place`. So are the settings of a
`scatter_objects` ([Scatter objects](ENGINE.md#scatter-objects)), but not
the objects it places: the engine finds them when the step is prepared. A `proto` of `null` on `paint`,
`paint_stroke` or `fill_terrain` erases ([Erase](ENGINE.md#erase)); a
`place`'s `proto` is never `null`. A `reorder` names a direction, never an
index: the engine finds the object's place among those of its render layer
and sub-layer when the step is prepared
([Draw order](ENGINE.md#draw-order),
[ADR 0024](../decisions/0024-stack-picking.md)). An editor older than a kind or
member refuses the whole action with `action.invalid`, and one older than
erase refuses a `null` `proto` the same way.

A reader takes any document the strict reader accepts: whitespace, member
order and string escapes are free. A number may be re-spelled only within
its kind: an integer is written without fraction or exponent (an integer
member refuses `4.0` and `4e0`; the MCP editing server rewrites whole
numbers in integer members first, as JSON Schema's `integer` admits them),
and other numbers keep their value. In a field value, `1` (an integer)
and `1.0` (a number) are different values. A `set_field` value is written
as `serde_json` encodes it, object keys sorted
([ENGINE.md, Field values](ENGINE.md#field-values)), so its member order,
number spelling within a kind and string escapes do not change what is
written. A reader refuses comments, a byte-order mark, duplicate keys,
unknown or missing members, wrong types, non-finite numbers, integers
beyond ±(2^53 − 1) and number tokens longer than 128 bytes.

`encode_action` writes one fixed form: minified, members in sorted order,
strings escaping only `"`, `\` and characters below U+0020, and numbers as
`serde_json` writes them. Tests pin these exact bytes.

The form's bounds, all in `tilewright_editor_sandbox::limits`:

| Bound | Value |
|---|---|
| Action strings | 4,096 bytes |
| Stroke cells | 4,096, the brush's limit |
| Stamp objects | 64; offsets at most 4,095 either way |
| Field values | 8 levels of nesting, 4,096 values (itself included) and 64 KiB encoded, the engine's budget; objects at most 256 members, World's reader limit |
| Integers | ±(2^53 − 1), the World format's range |

## What the runner can touch

These hold for what the runner's requests can do; as said at the top, a
same-user process outside the protocol is not confined by them, and the
person's review of the difference is the safeguard against it.

- **Only its sandbox.** It receives the two directories as descriptors
  and opens no path a request names: no request carries a path (tests pin
  each request's members, and refuse `path`, `file`, `root`, `fd` and any
  other extra member), and `tools/check-architecture.sh` refuses path,
  root and environment types in the modules that read requests and their
  actions and the
  standard library's file, network and process modules and the
  environment in the whole crate. It never sees the sandbox's parent or
  receipt, nor any descriptor the helper inherited.
- **Only a provisioned tree.** The recovery store refuses a directory that
  is not private, not on checked storage or not empty, so pointing the
  runner at a used or shared tree fails before anything is read.
- **Every edit publishes into the copy.** As in the prototype, through World's
  transactions under the session's retained root.
- **Nothing else.** The runner writes only in its world (`world/`, or
  the world path in `checkout/`) and `recovery/`; the helper writes
  `provision.json` and the copy, or makes the worktree and its branch.

Tests: `tools/test_sandbox_provision.py` (fresh unique children, refusals
before any state, nothing on standard output, the receipt, the
descriptors and streams the runner gets; and for a worktree sandbox, on a
repository the test makes: the commit, the branch and the private modes,
that `git diff` shows exactly what the runner wrote, that the source
repository's work tree and branches are untouched, every refusal before
any state (invalid paths, NTFS names, links, submodules, LFS pointers,
filter and encoding attributes anywhere, missing objects, the limits at
their boundaries, an editor that cannot run), modes under a restrictive
umask, that a
hostile repository configuration, conditional includes among it, runs no
hook, filter or fsmonitor and fetches nothing, and that a late failure
is rolled back); the `tilewright-editor-sandbox`
crate's tests (every request, the Action JSON form's round trips and
refusals, the engine's refusals, malformed and oversized lines, hostile
world text, an edit of a large file (past the size limit the removed review once had), cut replies, the recovery store's refusals,
random lines that each get exactly one reply); and
`crates/tilewright-editor-app/tests/sandbox.rs`, which provisions a
sandbox, drives the binary over its streams, and checks that what it
published is in the sandbox's copy and the source is untouched, and then
does the same in a worktree sandbox, where `git status` and `git diff`
show what was published.

## A short session

Trimmed (`…` for digests):

```text
> {"request":"status"}
< {"ok":true,"request":"status","actor":"agent:docs","client":"example client","editor":"0.1.0-dev","receipt":"310c…","catalog":"6156…","catalog_verified":true,"view":{"plane":"main","layer":0,"bounds":[0,0,8,6]},"recovery_failed":false,"state":{"revision":"3345…","phase":"ready","undo":0,"redo":0}}
> {"request":"edit","action":{"kind":"move","uid":"marker_1","x":4,"y":2,"expected":"3345…"}}
< {"ok":true,"request":"edit","applied":{"before":"3345…","after":"7f41…","placed":null},"warnings":[],"warnings_omitted":0,"state":{"revision":"7f41…","phase":"ready","undo":1,"redo":0}}
> {"request":"edit","action":{"kind":"paint","plane":"main","layer":0,"grid":"floor","x":0,"y":0,"proto":"stone","expected":"7f41…"}}
< {"ok":false,"request":"edit","code":"grant.missing","engine":"grant.missing","step":null,"message":"terrain capability or bounds refused","state":{"revision":"7f41…","phase":"ready","undo":1,"redo":0}}
> {"request":"quit"}
< {"ok":true,"request":"quit","state":{"revision":"7f41…","phase":"ready","undo":1,"redo":0}}
```

## Not here

A blocked session's Reopen (start a new sandbox instead); commits or
pushes by the helper or the runner; a view of the difference in the
desktop; Windows and macOS editing.
