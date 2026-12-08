# verse-lint

Linter for Epic Games' Verse language and UEFN projects.

> Unreleased alpha with eleven lint rules, line suppression, file/stdin/project
> input, configuration, text/JSON/SARIF/GitHub annotations and guarded Windows
> safe fixes.
> A paired formatter convergence harness over the 121 golden cases declared in
> `parity.json`, plus a PowerShell/cmd smoke matrix, pass locally. UEFN compiler
> acceptance, broad-project readiness and distribution checks remain pending.
> This is not a Verse compiler or a supported stable release. See
> [Known limitations](#known-limitations) and the [Release gate](#release-gate).

## Installation

verse-lint is **not published anywhere yet**: there is no crates.io crate and no
released binary. Read the labels below before running a command — two of the
three paths do not work today.

### Prebuilt Windows binary via mise — not yet available

The intended path is a version-pinned `mise` entry against a future GitHub
Release asset. No such release exists, so this path cannot install anything yet.
The illustrative `mise.toml` in [the packaging note][packaging] is unverified:
asset selection, checksum checks and clean-machine installation have not been
tested with mise. Do not run it expecting an install.

### `cargo install verse-lint` — not yet published

The crate metadata is prepared for a future publish, but nothing has been
uploaded. `cargo install verse-lint` fails today because crates.io has no such
crate. Do not treat the command as working until a published version is visible
on crates.io.

### Building from source — available today

This is the only path that works now. Requirements: Windows x64 (the initial
target), Rust 1.97.0 with the MSVC toolchain — pinned in `rust-toolchain.toml` —
the MSVC build tools, and the C compiler they ship, because `build.rs` compiles
the vendored Tree-sitter grammar.

```powershell
git clone https://github.com/eiei114/verse-lint
Set-Location verse-lint
cargo build --release --locked --target x86_64-pc-windows-msvc
./target/x86_64-pc-windows-msvc/release/verse-lint.exe --version
```

`cargo install --path .` installs the same build into your Cargo bin directory
from a local checkout. Either way the binary is local and unpublished, so do not
redistribute it as a release.

## Current usage

```powershell
verse-lint .
verse-lint Content/device.verse --select V1001
verse-lint . --output-format json
verse-lint . --output-format sarif
verse-lint . --output-format github
verse-lint . --fix
verse-lint . --fix --diff
verse-lint . --select V1003
verse-lint . --select V1004 --config verse.toml
verse-lint . --select V2001,V2002 --deny-warnings
verse-lint . --select V2003
verse-lint . --select V3001
verse-lint . --select V3002
verse-lint . --select V3003
verse-lint . --semantic-coverage
verse-lint . --semantic-coverage --require-complete-semantics
verse-lint . --show-suppressed
verse-lint . --no-ignore-file
verse-lint --show-config
verse-lint --explain V1001
verse-lint Content/device.verse --dump-scopes
```

```toml
# verse.toml: make an opt-in policy rule a hard failure for this project
[lint]
select = ["V1001", "V1002", "V1003", "V2001"] # config select replaces the defaults
[lint.severity]
V2001 = "error"
```

`select`/`ignore` also accept a rule-family prefix, so `--select V2` enables every
registered V2 rule at once; `--show-config` prints the expanded complete IDs.

```text
# verse-lint.ignore, at the directory owning verse.toml (or CWD)
# one relative forward-slash glob per line; blank lines and # comments are skipped
Content/Generated/**
Vendor/**
```

`verse-lint.ignore` is a shared exclusion list for a project that needs the same
skips in several repositories. It combines with `[files] exclude` as a union —
neither overrides the other — and is read only from that one location: no parent
search, no nested ignore files. `--no-ignore-file` skips it for one run, and
`--verbose` names which source excluded a path.

`--dump-scopes` prints the model's scope graph as JSON for rule authors, runs no
rule, and is an **unstable** surface rather than a public contract; see
[the semantic model][semantic].

`--explain <RULE>` answers the question a CI log raises: `V3003` names a rule, and
the explanation lives in `docs/rules/v3003.md`, which an installed binary does not
carry. It prints the registry summary line (ID, name, default on/off, default
severity, safe fix) followed by that document, which is embedded in the binary at
build time, so nothing is read from disk and it works on a machine without the
repository. It takes one complete rule ID — a prefix like `V1` is a
`select`/`ignore` form — runs no rule and reads no configuration or source, and an
unknown or malformed ID exits 2. See [reading a rule][cli-explain].

`--semantic-coverage` answers the question a clean result cannot: how much of the
project did the semantic model actually see? It prints a versioned JSON summary
(sources analyzed, complete vs incomplete sources, skipped construct kinds,
bindings and references by kind, and resolved vs unresolved references) and runs
no rule. **Low coverage is information, not an error** — the command exits 0 so it
can sit in a CI reporting step, and the numbers describe the tool's coverage, not
your code's quality. The three semantic rules are opt-in and, by design, report
nothing at all for a file whose model is incomplete: silence on an unsupported
construct is the safety property that stops the linter telling you to delete or
rename live code.

If you need the opposite contract, `--require-complete-semantics` makes any
incomplete source an execution error and exits 2, so a strict project can refuse
to accept an "all clean" result from a model that could not cover the input:

```powershell
verse-lint Content --semantic-coverage             # report, exit 0 even when low
verse-lint Content --semantic-coverage --require-complete-semantics  # strict, exit 2
```

It is **off by default** and is strict on purpose: switching it on for an
existing project turns every currently unsupported construct into a failed run.
Both flags conflict with `--fix` and `--show-config`; see [the CLI reference][cli].

No arguments inspects CWD. Exit 0 means inspection completed without selected
errors; 1 means lint violations; 2 means incomplete inspection/config/I/O failure.
Readable-file diagnostics survive failures in other files. Strings/comments are
protected. Unknown/incomplete syntax is an execution error, not a claim that the
UEFN compiler rejects it. Prefer file input in Windows PowerShell 5.1 because
text pipelines can recode bytes before the tool receives them.

What the pinned grammar does and does not inspect is recorded in
[parser design][parser]. In short: string literals whose content starts with an
unescaped `#` (`A := "# text"`), `map{...}` literals (`A := map{"x" => 1}`)
and top-level inline binary function bodies (`Add(X:int,Y:int):int = X+Y`) are
inspected; `<#>` digest-style comments and unseparated statements on one line
(`A := 1 B := 2`) are refused with a message that names the construct, and the
refusal is tested rather than incidental. Rejection is a
coverage statement, never a claim that UEFN would reject the source.

Defaults: V1001 trailing whitespace, V1002 final newline, V1003 tab indentation.
V1004 space-indent-width is an opt-in warning that reports a structural space-indent
run whose length is not a multiple of `[lint] indent-width` (default `4`, accepted
`1..=16`): the width comes from configuration only, never from the file's most
common indentation or a tab's visual width, because a wrong guess silently changes
block ownership. It shares V1003's structural predicate, so a run containing a
tab belongs to V1003 and no line is reported twice; blank, whitespace-only and
comment-only lines and delimited continuations are never diagnosed, and
`--fix` never touches it. See [V1004][v1004].
V1005 excess-final-blank-lines is the other opt-in V1 warning: a file whose last
line is followed by more than one terminator has at least one stray blank line,
which V1001 (whitespace on a line) and V1002 (a missing terminator) both leave
alone. Exactly one final terminator is clean; two or more produce one finding per
file covering the excess tail to end of file, empty/BOM-only/whitespace-only files
stay clean, and terminators inside a string or comment never count because the
check reads the token stream. It is file-level like V1002, so a line directive
naming it fails with exit 2 — use `--ignore`. `--fix` deletes the reported tail
and leaves the one terminator that ends the last content line byte-identical, so
a CRLF file keeps CRLF and a BOM stays first; a whitespace-only trailing line
stays V1001's finding, a terminator inside a comment or string is never reached,
and a file that does not select V1005 keeps that tail — an unselected V1005
plans no edit, though another selected rule can still rewrite the file. See
[V1005][v1005].
V2001 line length, V2002 bare TODO comments and V2003 mixed LF/CRLF line endings
are opt-in warnings: V2003 reports one finding for a file that contains both
terminator styles, anchored at the first terminator that differs from the file's
first one, so a merge artifact costs one warning instead of a wall of them.
V3001 unused-declaration is an opt-in warning that reads the
[scope graph][semantic] rather than the token list, and reports nothing at all
for a file whose model is incomplete — an `unused` claim the tool could not prove
would tell you to delete live code. It never reports an exported, `public`,
`protected` or `_`-prefixed name, a `using` import or a `for`/`if` binding, and
it does not report parameters unless you set `unused-parameters = true` under
`[lint]`. V3002 unresolved-reference is also opt-in; without a Verse/UEFN API
database, a missing local name may still come from an API or another file, so a
false positive is a bug. Start with a **report-only job using `--select V3002`**
and add confirmed project externals to `[lint] external-names`. The built-in
allowlist is intentionally short; see [V3002][v3002]. V3003 variable-shadowing
is the third semantic rule: an opt-in warning that reports a lexical declaration
of an ancestor scope's name, never a same-scope redeclaration, never a
`_`-prefixed name or a name in `[lint] shadow-allow`, and never a type name
shadowed by a local — the model has no namespaces yet, so that pair is out of
this slice. See [V3003][v3003].
All three rules report nothing at all for files whose scope graph is incomplete.
Use `--semantic-coverage` to measure how much the model saw before trusting that
silence, and `--require-complete-semantics` to fail instead of passing when it
did not see everything.
`[lint.severity]`
can promote or demote a registered rule per project (`"error"`/`"warning"` only);
unknown IDs or values exit 2. It changes severity only, so a promoted rule still
has to be selected. Safe fixes only remove unprotected trailing trivia, add a
final newline and drop excess final blank lines; they never guess tab widths,
rename symbols or reflow comments. Use version control and
avoid simultaneous editor/UEFN saves during `--fix`. `--fix --diff` prints the
unified diff of exactly those edits and writes nothing, so the preview can run
in CI or an unfamiliar checkout; stdout then carries only the diff and the
remaining diagnostics go to stderr.

See [CLI/config and JSON contract][cli], [rule index][rules], [safe fixes][fixes],
[pinned independent syntax snapshot][snapshot],
[the scope graph and semantic model][semantic],
[editor, pre-commit and CI recipes][integration-guide],
[paired/shell integration checks][integration] and
[local packaging and future mise usage][packaging]. No installed formatter,
Node.js or runtime network access is needed.

The formatter parity contract is declared in `parity.json` and checked
structurally by `scripts/verify.ps1`; only `scripts/verify-pair.py` can claim
actual convergence. See the [parity checklist][contributing] before changing
the grammar snapshot, the corpus or safe-fix bytes.

[SARIF 2.1.0][sarif] is validated against the pinned official OASIS
schema. Emitting SARIF writes the report to stdout only; the command has no
network access and uploads nothing.

`--output-format github` is for pull-request review: one
[Actions workflow command](https://docs.github.com/actions/reference/workflow-commands-for-github-actions)
per finding on stdout, `::error` or `::warning` by severity, so a PR job
annotates the diff without code scanning and without a token.

```text
::error file=Content/device.verse,line=12,col=7,endLine=12,endColumn=9,title=V1001 TrailingWhitespace::Trailing whitespace
```

```yaml
- name: Lint Verse
  shell: pwsh
  run: ./verse-lint.exe Content --output-format github
```

GitHub shows at most 10 warning and 10 error annotations per step; findings
beyond that are not attached to the diff, so keep `json` or `sarif` for a
complete report. `file=` is resolved against the repository root, which is where
the configuration root has to sit for annotations to line up — a nested
`verse.toml` still emits config-root-relative paths, exactly as text and JSON do.
That limitation, and why this format does not discover the checkout root, are in
[the CLI reference][cli-github].

Properties escape `%`, CR, LF, `:` and `,` (`%25`, `%0D`, `%0A`, `%3A`, `%2C`),
and a message escapes `%`, CR and LF, so a path or message containing them
stays one annotation. Find suppressed findings with `--show-suppressed` are
reported as `::notice`, which cannot fail a check run, matching the rule that a
suppressed finding never changes the exit code. `--color` is accepted and inert;
a workflow command never carries ANSI. Exit codes are unchanged — 0 clean, 1
violations (or denied warnings), 2 incomplete or configuration failure — and
execution errors stay on stderr, never on stdout as annotations. No network
access, no GitHub API call and no token handling happen in any of these formats.

This project does not upload SARIF to GitHub code scanning and ships no upload
workflow or code-scanning configuration. That is a recorded decision, not a
missing feature: see [ADR 0001: do not upload SARIF to GitHub code scanning][adr].
Uploading, if you want it, is your own CI step in your own repository, under
your permissions and licence. This is a style linter — its findings are not
security findings, and error-level style alerts in a Security tab would be
misleading.

## Known limitations

Read this before you rely on a clean result.

- **Unreleased alpha.** There is no stable release, no published crate, no git
  tag and no GitHub Release. Nothing here is a supported distribution.
- **No UEFN compiler acceptance has been performed.** Passing tests are
  parser and linter tests. They are not evidence that UEFN accepts the input,
  and a rule finding is never a claim that UEFN would reject or accept the code.
- **Unsupported constructs are refused, not guessed at.** Unknown or incomplete
  syntax is an execution error (exit 2). Digest-style `<#>` comments and
  unseparated statements on one line are refused with a message that names the
  construct. What the pinned grammar does and does not inspect is in
  [parser design][parser]. This linter has no coverage table of its own; the
  sibling formatter's table of supported and refused forms,
  [`docs/grammar-coverage.md`][fmt-coverage], is the machine-checked record, and
  its grammar snapshot is independent of this one.
- **Semantic rules are opt-in and report nothing on an incomplete model.** V3001,
  V3002 and V3003 stay silent for a file whose scope graph is incomplete, so
  silence is not proof of a clean file. `--semantic-coverage` measures what the
  model saw; `--require-complete-semantics` turns an incomplete source into a
  failure.
- **Paired convergence is a local harness.** It runs the formatter and this
  linter together over a fixed set of cases; it is not evidence about broad
  projects.
- **Clean-machine operation is unverified.** Running without Cargo and with only
  the MSVC runtime has not been checked on a machine that lacks the build tools.
- **mise installation is documented but untested.** See [packaging][packaging];
  no release asset exists for mise to install.

## Release gate

An alpha release is not announced until every item below is true. The two
groups differ in who can close them.

Verification gates are re-runnable checks that CI or a maintainer can repeat:

- `pwsh -NoProfile -File scripts/verify.ps1` passes on the commit to release.
- The paired formatter convergence check (`scripts/verify-pair.py`) passes
  against the sibling formatter checkout.
- The suite that guards the README, the packaging metadata and the workflows
  passes, so no workflow gains a publish, tag or release step.

Human-owned gates are decisions that CI cannot make and that no workflow in this
repository performs:

- Real UEFN acceptance: a human-run UEFN check that formatter and linter
  results agree with the compiler (plan items F08 and L07).
- Distribution readiness: a clean-machine run, a tested mise install and the
  release procedure (plan items F09 and L08), with the steps in [the release
  checklist][checklist].
- The decision to tag, release or publish. CI never does any of these.

The F08/L07 and F09/L08 items are in the maintainer's implementation plan, which
is not part of this repository.

## Related tool

[verse-fmt][fmt] is the sibling formatter for the same language. The two tools
are independent: neither depends on the other at runtime, each pins its own
grammar snapshot, and they serve different purposes (diagnostics here,
formatting there). The formatter contract they share is checked at development
time only.

## Development

Windows x64 is the initial test and distribution target. Rust 1.97.0 (MSVC),
rustfmt and clippy are pinned in `rust-toolchain.toml`. 1.97 is the tested minimum,
not a claim that earlier Rust versions cannot work. Install the MSVC build tools
when building from source. Consumers of future prebuilt binaries will not need Cargo.

```powershell
./scripts/verify.ps1
cargo run -- --help
```

Read [CONTRIBUTING.md][contributing] before changing the syntax snapshot, the
formatter corpus or safe-fix bytes.

Tests and the release build do not replace manual UEFN acceptance. CI never
publishes packages or creates releases. `verse-lint.dev` is a planned, unregistered
project domain, not an active homepage. The linter is independent of `verse-fmt`.
Neither the crate nor a binary is published; [the release checklist][checklist]
lists the human-owned steps a publish would need, and the reasons each one is a
decision rather than a re-run of CI.

The project is community-built and is not affiliated with or endorsed by Epic Games.

## License

Licensed under either of:

- [MIT](https://github.com/eiei114/verse-lint/blob/main/LICENSE-MIT)
- [Apache License 2.0](https://github.com/eiei114/verse-lint/blob/main/LICENSE-APACHE)

Links in this file are absolute and mostly written as reference definitions at
the bottom, because crates.io renders this file without serving the
repository's `docs/` directory: a relative link is dead there. They point at
`main`, which may be newer than a published version.

[cli]: https://github.com/eiei114/verse-lint/blob/main/docs/cli.md
[rules]: https://github.com/eiei114/verse-lint/blob/main/docs/rules.md
[fixes]: https://github.com/eiei114/verse-lint/blob/main/docs/fixes.md
[snapshot]: https://github.com/eiei114/verse-lint/blob/main/docs/syntax-snapshot.md
[parser]: https://github.com/eiei114/verse-lint/blob/main/docs/parser-design.md
[semantic]: https://github.com/eiei114/verse-lint/blob/main/docs/semantic-model.md
[v3002]: https://github.com/eiei114/verse-lint/blob/main/docs/rules/v3002.md
[v1004]: https://github.com/eiei114/verse-lint/blob/main/docs/rules/v1004.md
[v3003]: https://github.com/eiei114/verse-lint/blob/main/docs/rules/v3003.md
[v1005]: https://github.com/eiei114/verse-lint/blob/main/docs/rules/v1005.md
[integration]: https://github.com/eiei114/verse-lint/blob/main/docs/integration-testing.md
[integration-guide]: https://github.com/eiei114/verse-lint/blob/main/docs/integration.md
[packaging]: https://github.com/eiei114/verse-lint/blob/main/docs/packaging-and-mise.md
[sarif]: https://github.com/eiei114/verse-lint/blob/main/docs/sarif.md
[adr]: https://github.com/eiei114/verse-lint/blob/main/docs/adr/0001-sarif-upload-policy.md
[checklist]: https://github.com/eiei114/verse-lint/blob/main/docs/release-checklist.md
[cli-github]: https://github.com/eiei114/verse-lint/blob/main/docs/cli.md#github-annotations
[cli-explain]: https://github.com/eiei114/verse-lint/blob/main/docs/cli.md#reading-a-rule-with---explain-rule
[contributing]: https://github.com/eiei114/verse-lint/blob/main/CONTRIBUTING.md
[fmt]: https://github.com/eiei114/verse-fmt
[fmt-coverage]: https://github.com/eiei114/verse-fmt/blob/main/docs/grammar-coverage.md
