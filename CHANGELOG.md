# Changelog

User-visible changes to `verse-lint`. This file records what is already on
`main`; an unreleased slice is not listed here until it merges.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
the project intends to follow semantic versioning once there is a release to
version. There is no published release yet: `0.1.0-alpha.1` is an unreleased
alpha.

## Unreleased

### Added

- Eleven rules: V1001 trailing whitespace, V1002 missing final newline and
  V1003 tab indentation (on by default), plus V1004 space indent width, V1005
  excess final blank lines, V2001 line length, V2002 bare `TODO` comment, V2003
  mixed line endings, V3001 unused declaration, V3002 unresolved reference and
  V3003 variable shadowing (opt-in warnings). Each rule has a document under
  `docs/rules/`.
- V1004 space-indent-width and V1005 excess-final-blank-lines, two more opt-in
  V1 warnings. V1004 checks space indentation against
  `[lint] indent-width` (default 4, never inferred from the file) and has no safe
  fix; V1005 reports blank lines left after the last content line, needs no
  configuration beyond selection, and `--fix` deletes the reported tail.
- V2003 mixed-line-endings, an opt-in warning that reports one finding when a
  file mixes LF and CRLF terminators; it needs no configuration beyond
  selection.
- Semantic rules V3001 unused-declaration, V3002 unresolved-reference and V3003
  variable-shadowing, opt-in warnings that read the scope graph instead of the
  token list. All three stay silent on a file whose semantic model is
  incomplete — no diagnostic and no execution error. V3001 reports unused
  parameters only when `[lint] unused-parameters` turns them on, V3002 needs
  `[lint] external-names` for project externals beyond its short built-in
  allowlist, and V3003 honours `[lint] shadow-allow` for deliberate naming
  conventions.
- Narrow line suppression: only lexer-confirmed line comments whose content
  begins exactly `verse-lint:` are directives, so strings and block comments can
  never suppress a finding. `--show-suppressed` also lists the findings a
  directive removed, marked ` (suppressed)` in text and `"suppressed": true` in
  JSON (SARIF keeps them out of `results`), and each diagnostic carries
  `suppressedBy` — the directive's `mode` (`disable-line` or
  `disable-next-line`) and the `#` position of the comment that removed the
  finding, `null` on an active one — so a reviewer jumps to the directive
  instead of re-reading the file. When two directives reach one finding the
  earlier one is reported. Suppressed findings never change the exit code.
- `--explain <RULE>` prints a registered rule's registry summary line — ID, name,
  default selection, default severity, safe-fix capability — followed by its
  `docs/rules/<id>.md` document, which is embedded in the binary at build time.
  It reads no configuration and no source file, so an installed binary answers
  "what is this `V3003` in my CI log?" without the repository; an unknown or
  malformed ID exits 2.
- `--semantic-coverage`, a versioned JSON report of how much of the project the
  semantic model actually saw: sources analyzed, complete and incomplete sources,
  skipped construct kinds, bindings and references by kind, and resolved versus
  unresolved references. It runs no rule and exits 0 even when coverage is low,
  because a low number is information rather than a failure. `--dump-scopes`
  carries the same summary section next to the graph.
- `--require-complete-semantics`, an opt-in strict switch: with it, any source whose
  semantic model is incomplete becomes an execution error and the run exits 2, so a
  strict project can refuse an "all clean" result from a model that could not cover
  the input. It is off by default and conflicts with `--fix` and `--show-config`.
- The scope graph's completeness check is now enforced by construction: `reportable()`
  is the only way a rule obtains a graph, and `LintResult` records whether the layer
  evaluated a complete graph or refused an incomplete one, so a test fails if the
  enforcement is removed.
- A bounded, seeded mutation harness over the self-authored fixtures, asserting that
  no mutation panics, that the exit code is only 0/1/2, that nothing is written
  without `--fix`, and that JSON and SARIF output stays schema-valid.
- Text, JSON and SARIF 2.1.0 output. The JSON contract has a published schema in
  `docs/diagnostics.schema.json`; SARIF is validated against the pinned official
  OASIS schema and is emitted to stdout only, with no network access and no
  upload.
- `verse.toml` configuration, including `[lint.severity]` per-rule overrides,
  where severity and selection are independent and a promoted but unselected
  rule stays inactive. Unknown IDs, unknown values and malformed records exit 2.
- Rule-family prefixes in `select`/`ignore`: `V1`, `V2` or `V` expand to the
  registered rules they name, on the command line and in configuration.
  `--show-config` always prints the expanded complete IDs.
- `verse-lint.ignore`, a project-level exclusion list read from the
  configuration root only, combined with `[files] exclude` as a union.
  `--no-ignore-file` skips it for one run.
- Guarded Windows safe fixes for V1001, V1002 and V1005 only, with staged writes,
  backup-backed replacement and revalidation of identity, attributes and bytes.
  Fixes refuse rather than guess tab widths, rename symbols or reflow comments.
- A safe-fix plan iterates to a bounded fixed point instead of stopping after one
  pass, so two rules whose edits meet in one tail converge in a single `--fix`
  run: V1001 emptying a final whitespace-only line leaves the empty line V1005
  reports, and the next pass removes it. Every pass is revalidated against the
  original document, and a plan that exceeds the bound is refused, so nothing is
  written for that file.
- A fix run reports its own scope on stderr, in every output format:
  `checked N file(s), changed M` after a `--fix` write pass and
  `checked N file(s), would change M` after a `--fix --diff` preview, so a CI log
  says whether anything was rewritten without diffing the working tree. stdout
  keeps its one format — a JSON, SARIF or GitHub document, or the preview's
  unified diff — and the counts are the analyzed candidates and the files whose
  bytes were committed, or would be, never a refused file.
- Independent pinned Verse syntax snapshot from `verse-fmt`, with recorded
  revision and hashes, plus a local grammar delta for constructs found in
  practical projects. No formatter crate, binary or path dependency at runtime.
- Stdin input, with `--stdin-filepath` as a virtual path rather than a write
  target.
- A deterministic local Windows archive built by `scripts/package.py`, and a
  paired formatter convergence harness and PowerShell/cmd smoke matrix for
  developers. None of them publishes anything.

### Notes

- Compiler and UEFN acceptance is **not** established, and broad-project
  readiness is unproven. Unsupported or incomplete syntax is an execution error
  (exit 2), never a claim that the UEFN compiler rejects the source.
- Every documented resource limit is enforced and covered at its boundary, and
  `src/doc-drift-tests.rs` fails the build when a documented number, rule table
  or provenance hash drifts from the code.
- The project does not upload SARIF to GitHub code scanning; see
  `docs/adr/0001-sarif-upload-policy.md`.
- Windows x64 is the test and distribution target. `verse-lint.dev` is a
  planned, unregistered domain and not an active homepage.
