# Provenance

All implementation, tests, documentation, and synthetic fixtures in this
repository are MIT work by Seraphina Studios. No outside implementation, tests,
configuration, or fixtures are copied or adapted. Two adaptations of Seraphina
Studios' own MIT code from sibling projects are recorded: the MCP port under
[MCP server](#mcp-server), and the own text field's caret stepping under
[Shared UI field](#shared-ui-field). World's movement test vectors are a
verbatim copy of its own MIT fixture ([Movement test
vectors](#movement-test-vectors)). Dependency font data retains its own license as
recorded below.

Independent implementation remains the default. Before any outside source is
inspected as implementation reference or reused, confirm that its license is
compatible with MIT and record the exact source, revision, destination,
transformation, and notice here. GPL/AGPL material is never copied, adapted, or
used as a build or runtime dependency.

`provenance/reuse.json` records reused material (none), and
`provenance/assets.json` is the exact authored neutral-sample asset allowlist.
Every listed standalone ATX1 resource records its generator source, author,
MIT license, digest, dimensions, transformation and notice. Foundation checks
verify the payload and reject unlisted resources or paths outside the sample.
The package data allowlist contains only this original neutral World fixture;
external imported game maps/art, recovery and task state are excluded.

Authored project content retains its individual license. Opening, previewing,
editing, validating, or packaging it does not apply this repository's MIT
license. Attribution and unknown licensing fields remain lossless data.

Project art (editor#56, [ADR 0004](decisions/0004-project-art-in-the-preview.md)):
a world's editor catalog of format `tilewright.editor-preview/2` may label
resources `project`, art its project supplies under its own license, and the
editor then draws it and marks every image it makes. Project art never enters
this repository, its fixtures, goldens, docs, issues or release packages, and
no screenshot or video showing it is published here; each project decides for
its own channels. Tests use generated pixels, or the MIT neutral sample
labelled `project` in a temporary copy of its catalog, never a committed one.
`tools/check-prototype-assets.py` finds every committed `preview.jsonc`, in
any directory (what Git tracks or would add; the whole tree outside a Git
checkout), and refuses one that is not plain JSON, has a duplicate key or has
a `license` member other than `MIT` at any depth. It also refuses any committed
`.atx1` file that `provenance/assets.json` does not list.
`tools/package-assets.py` refuses a packaged sample catalog that is not plain
JSON with only `MIT` resources.

Dependency notice text in `THIRD_PARTY_NOTICES.md` is retained verbatim from
`libloading` 0.8.9 `LICENSE` (ISC; crates.io archive SHA-256
`d7c4b02199fee7c5d21a5ae7d8cfa79a6ef5bb2fc834d6e9058e89c825efdc55`)
`unicode-ident` 1.0.27 `LICENSE-UNICODE` (Unicode-3.0; archive SHA-256
`a2c754d6c33795a1c324727428e5a7dedb5b06195f9890bdbcba760d3e246563`)
and `icu_segmenter` 2.3.0 `LICENSE` (Unicode-3.0; archive SHA-256
`82d07aafccd67af15d02512a6adf5896fbc5ed00f2e99b471d2efa14016db3db`;
file SHA-256 `f367c1b8e1aa262435251e442901da4607b4650e0e63a026f5044473ecfb90f2`,
identical in every locked ICU4X crate, 2.3.0 or 2.4.0 (`icu_locale_core`,
`icu_provider`), and support crate that the renderer's Parley text layout
brings in).
Transformation: verbatim license notice inclusion for binary/source package
attribution; no dependency implementation is copied into editor source.

## MCP server

`crates/tilewright-editor-mcp` and `docs/MCP.md` implement MCP revision
2026-07-28 over stdio. The MCP editing server
(`crates/tilewright-editor-mcp-sandbox`, `docs/MCP-EDITING.md`) runs that
crate's protocol loop and observe tools, and adds tools written here; it
ports nothing further.

- **Ported from tilewright-world.** The protocol layer is ported from
  Seraphina Studios' own MIT server in
  <https://github.com/seraphinastudios/tilewright-world>, at revision
  `4a73edd103c6d25bf53b1c6ae8c983cc87d56087` (2026-11-14):
  `crates/tilewright-mcp/src/lib.rs` (the message loop, capped line reads,
  per-request version and capability checks, `server/discover`,
  `tools/list`, `tools/call` and error replies) into `src/lib.rs`;
  `src/budget.rs` (the two-copy byte cost and the cursor format and checks)
  and `src/json.rs` (`clip`, `fingerprint`) into `src/budget.rs`;
  `src/snapshot.rs` (load, binding, `empty`) into `src/snapshot.rs`; and
  the tool list, annotations, tool errors, `revision` check and `refresh`
  of `src/tools.rs` into `src/tools.rs`. Transformation: renamed to this
  editor's server and tools; JSON strings are written by the observe
  crate's `json_string`, with this editor's escaped set; snapshots load
  through the observe crate and bind the catalog too; cursors carry the
  section and may name offset 0; the tools, schemas, pager and tests are
  new. Same owner and licence: no notice beyond this record is needed.
- **Specification.** Protocol facts were taken from the specification at
  <https://modelcontextprotocol.io/specification/2026-07-28>, consulted on
  2026-11-14 (the Tools page, `server/tools`, for content types, structured
  content and its text copy, output schemas and tool execution errors), and
  through the World server, whose own record lists the pages it read. Only
  protocol facts (message shapes, method, field and `_meta` key names,
  error codes) are used; no specification text, schema file or SDK code is
  copied or adapted.

## Movement test vectors

`crates/tilewright-editor-ui/tests/fixtures/movement/vectors.json` is copied
verbatim from Seraphina Studios' own MIT
<https://github.com/seraphinastudios/tilewright-world>, file
`fixtures/movement/vectors.json` at revision
`567702f58b05508d27805d8d8a5f6e26b84ff830` (2026-12-01, the source of the
`tilewright-source` 0.2.4 crate the editor pins; the crate does not package
the file). SHA-256
`542e94d9fe7314eefe8dbfa814e85d88889af7c1e3aa20528bd04c2be4675777`. It holds
the test vectors of World's reference movement rule (FORMAT.md section 5.1,
format `tilewright.movement-vectors/1`), generated there by its
`fixtures/movement/generate.py`. Transformation: none; the editor's own
`tests/movement_vectors.rs` runs its plane vectors through the editor's mark
builder. Refresh it from World, never edit it, when the pinned World
release changes the file. Same owner and licence: no notice beyond this
record is needed.

## Shared UI field

The shared text field (the default for every text draft) uses `tilewright-ui` and
`tilewright-ui-render` **0.1.4** from crates.io (MIT, Seraphina Studios),
archive SHA-256
`71510e28c605e29c4747b36fe456008e98ccf1f419e291438bb8c5cb4215e5ea` and
`360fec67fc0f6c442e40f2538eb5f2c26c5cd185f25ce640d3957d2f03b67f1a`, which
match the crates.io index and the `SHA256SUMS` of the
[v0.5.0 release](https://github.com/seraphinastudios/tilewright-ui/releases/tag/v0.5.0)
(the source release that carries crate version 0.1.4), source revision
`c2f67b62bae634ca2742a61d4d3e33da322725dc`. They are
dependencies, not reused source: no file of them is copied into this
repository; the two adaptations are recorded below. Their text editing was itself adapted from this repository's
`text_input.rs` (their own `PROVENANCE.md` records it). They pin renderer
0.7.3, the editor's own, so the lock holds one renderer.

- **Adapted from tilewright-ui-render 0.1.1.** The editor's own text field
  steps its caret with the rule of `tilewright-ui-render` 0.1.1 (source
  release v0.2.0, source revision `9a7e2174ec8a25369bf8ffcb615a8a58a3f605ea`;
  0.1.2 kept the same rule, 0.1.3 adds the guard fix of the next record,
  and 0.1.4, the version above, keeps both): `src/lib.rs` `step_visual`, `same_position` and the
  constants `SAME_CARET_POSITION` (1/64 px) and `MAXIMUM_STEPS` (4), into
  `crates/tilewright-editor-app/src/workspace_render.rs` `step_caret`,
  `SAME_CARET_POSITION` and `MAXIMUM_CARET_STEPS`. Transformation: the same
  loop and conditions, on the editor's own `TextInputSnapshot` and
  `UnicodeLayout`; it returns the display cursor, which `visual_move` maps to
  committed text; it maps to committed text inside the loop only after a
  visible step; no composition check, because `visual_move` is never reached
  while composing; doc comments paraphrased. Same owner and licence: no
  notice beyond this record is needed.
- **Adapted from tilewright-ui-render 0.1.3.** The fix for a step beside a
  marker's guard in mixed-direction text, from `tilewright-ui-render`
  **0.1.3**, archive SHA-256
  `ee883713e67356870315b87bbc855008924b57e98095b932355b745df4edd02b`
  (`tilewright-ui` 0.1.3:
  `cc5e6ed975a8d051256781e38ec46753ce52a4ecff3278554a2adbf2b0d8f03e`), source
  release tag
  [v0.4.0](https://github.com/seraphinastudios/tilewright-ui/releases/tag/v0.4.0),
  source revision `2cb928ec3581777c2a64e633aa2b21764b53c999`
  (seraphinastudios/tilewright-ui pull request #18, merged). This port was
  made from that pull request's head
  `f53e9679acf5caa4258d6b231df455246ebbe752` (reachable as
  `refs/pull/18/head`) before the release; its tree equals `2cb928e`, and
  the released crate's `src/lib.rs` is byte-identical to it, so the port
  matches the released source. Adapted: `src/lib.rs` `toward`,
  `lands_behind`, and the guard-crossing comparison in `step_visual` with
  the position the step left, into
  `crates/tilewright-editor-app/src/workspace_render.rs` `lands_behind` and
  `step_caret`. Transformation: the same conditions on the editor's
  `TextInputSnapshot` markers and `UnicodeLayout` caret rectangles, comparing
  committed bytes; the press's direction is computed inside `step_caret`
  from its motion; doc comments paraphrased. The pinned 0.1.4 `src/lib.rs`
  differs from 0.1.3's only in one doc comment that names `tilewright-scene`
  0.7.3, so the port still matches the pinned source. Same owner and licence: no notice beyond this record is needed.

## Shared renderer UI font

The package policy and production Cargo graph pin `tilewright-render-ui`
**0.7.3** from crates.io, archive SHA-256
`2c057df5bc5e1cb00e6c6524b4f238a22d35a3f1129803feda9a8584cfc56ddc`.
All eight renderer 0.7.3 registry archives match the immutable renderer
[v1.30.0 release](https://github.com/seraphinastudios/tilewright-renderer/releases/tag/v1.30.0),
source revision `692e800e3e4ddfe2a3f269de792e7f825390e794`, release manifest
SHA-256 `5b0cc6e6fb22abc5018aea6acd2fa961353d4454e057ceebd01bc92bbeea0735`.
Its bundled font, atlas, metrics and Unicode font-pack metadata are
byte-identical to 0.7.2, so the font notice policy hashes are unchanged.
This attribution and dependency migration do not claim text-coverage acceptance.

The shared renderer implementation is MIT. Its bundled Roboto Mono source,
bitmap atlas, metrics and generated glyph data retain **OFL-1.1**; the crate
therefore declares `MIT AND OFL-1.1`. The source is the unmodified
[`fonts/ttf/RobotoMono-Regular.ttf`](https://github.com/googlefonts/RobotoMono/blob/895ec691990d041dd727c7b5afa3ce56525d98e6/fonts/ttf/RobotoMono-Regular.ttf)
at `googlefonts/RobotoMono` revision `895ec691990d041dd727c7b5afa3ce56525d98e6`,
SHA-256 `af0bff7599c3df3831755c16e39b3c496df74b8c8d8a1161b14dc8461be17cb4`.
Copyright 2015 The Roboto Mono Project Authors
(https://github.com/googlefonts/robotomono). The exact upstream
[`OFL.txt`](https://github.com/googlefonts/RobotoMono/blob/895ec691990d041dd727c7b5afa3ce56525d98e6/OFL.txt)
has SHA-256 `50ab8dd54680d3473f649c9db86fece88434d097c7834475c1c72d2f8c429215`
and declares no Reserved Font Names after the copyright statement.

Transformation occurs in the renderer's independently authored MIT tooling:
337 selected common-Latin/symbol scalars are rasterized offline at 20 px with
Pillow 11.1.0 / FreeType 2.13.3, independent scalar masks without shaping or
kerning, into the immutable ATX1 atlas and metrics. Renderer
`assets/manifest.json` records exact source, author, licenses, tool image,
options and output hashes. The synthetic white texture remains MIT. The editor
consumes those immutable resources through the shared renderer and performs no
font lookup, parsing, rasterization, shaping or fetching.

When the locked released graph contains this UI crate, binary packaging copies
its exact upstream notice to `licenses/OFL-RobotoMono.txt`. The font notice
helper uses offline Cargo metadata, exact manifest/lock coordinates, the
registry archive checksum and byte comparisons against its bounded, path-checked
archive members, plus the reviewed
asset manifest/source/notice hashes in `policy/font-notice.json`. Package
provenance records that registry coordinate and the exact embedded asset and
notice hashes; it refuses missing or altered staged notices. Local candidate
paths/patches are refused by production packaging. The renderer checker owns
source cmap/metrics validation; this editor helper only verifies the immutable
producer assets and attribution. The original neutral-sample asset allowlist
is independent of these dependency assets and remains exact.

The cargo-deny OFL exception uses the exact package specification
`tilewright-render-ui@0.7.3`, following the pinned
[cargo-deny 0.20.2 license exception](https://github.com/EmbarkStudios/cargo-deny/blob/0.20.2/docs/src/checks/licenses/cfg.md#the-exceptions-field-optional)
and [exact PackageSpecs syntax](https://github.com/EmbarkStudios/cargo-deny/blob/0.20.2/docs/src/checks/cfg.md#exact).
No global OFL allowance is added.

## Separate Unicode font-pack delivery

The editor packages the unchanged source fonts and original per-family OFL
notices in `font-pack/`, separately from the shared renderer's public crate.
The crate supplies only the exact `assets/unicode-font-pack.json` metadata.
Production preparation/staging obtains this metadata from the immutable
checksum-verified `tilewright-render-ui` 0.7.3 registry archive; local candidate
metadata is an explicit separate mode and never establishes registry proof.

The 17 faces are Noto Sans, Arabic, Hebrew, Devanagari, Bengali, Gujarati,
Gurmukhi, Tamil, Telugu, Kannada, Malayalam, Oriya, Sinhala, Thai, SC CJK,
KR and monochrome Emoji. They derive from the OFL directories of `google/fonts`
revision `6c1dbe27dcf7d817d4b62cec033ba77fa8e2a5ec` without modification,
subsetting, renaming or relicensing. Font bytes total 39,611,796 and original
notices total 74,478. The exact manifest SHA-256 is
`94b81a712fb41a66eb744c88ae2ed312cc5d0ec1a491e9821fcc278d99410f13`
(423,554 bytes). The manifest records every upstream and destination path,
author, copyright, license, byte count, digest, original notice and Reserved
Font Name. Noto Sans SC and KR retain Adobe's Reserved Font Name `Source`; all other
notices declare none. Font data and the inventory manifest remain OFL-1.1.

`tools/prepare-font-pack.py` performs acquisition only in explicit
`prepare --acquire` mode: fixed-revision public HTTPS paths, no redirects,
ambient proxies, cookies or authentication, exact sizes/hashes and a fresh
output. Production packaging verifies the exact file/directory set and hashes
again; it retains all 17 notices, binds provenance to the registry UI archive
and checks every font, notice and manifest component/hash/license in the binary
CycloneDX SBOM. Runtime receives only an explicit verified local root and does
not download or discover OS fonts. Shared renderer code owns font parsing,
shaping, bidi and rasterization; editor code does not duplicate those facilities.

The 49,070 mapped scalars cover the selected common Latin/Greek/Cyrillic,
Arabic/Hebrew, Indic/Sinhala, Thai, SC CJK, Korean Hangul and monochrome emoji
repertoire. Neither scalar coverage nor these packaging checks imply every
Unicode scalar or shaping/variation sequence is supported.

The delivery helper `tools/font_pack.py` and synthetic adversarial tests
`tools/test_font_pack.py` are copied verbatim from the independently authored
MIT files in `seraphinastudios/tilewright-renderer`, local reviewed candidate
commit `9072863707c64e0de29051cc565a6590232f6355`. Transformation: none; no font
parser, upstream implementation or rasterizer source is copied. Exact helper
SHA-256: `cbffc180a44fc473ecad0e7fcd9b6b50e32b4a06b7b3f404a0999a7be6ea6469`; test SHA-256: `7a92e12aebbb2ab57a41884cd0af9270df129023b721d070a451b0d1086a19e0`. Preserve their MIT headers and
this provenance when updating the shared delivery seam. This record covers
the helper copies only; the published UI crate's registry provenance is
recorded above.
