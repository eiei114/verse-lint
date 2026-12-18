# CLI, configuration and JSON

Shared toolchain contract version **1**. Eleven rules and
[suppression](suppressions.md) are implemented. Defaults are V1001/V1002/V1003;
V1004/V1005 and V2001/V2002/V2003 are opt-in warnings, and V3001/V3002/V3003 are
opt-in semantic rules that read the [scope graph](semantic-model.md). `--fix`
applies only validated V1001/V1002/V1005 edits using guarded Windows
replacement; see [fixes](fixes.md).
[SARIF
2.1.0](sarif.md) is supported and schema-validated, and `--output-format github`
emits GitHub Actions annotations for a pull-request job. Compiler/UEFN acceptance
is not established.

`verse-lint` defaults to CWD; file and directory paths can be combined. `-` must
be used alone; `--stdin-filepath` is a virtual Unicode path, not a write target.
`--select V1001` replaces configured selection; `--ignore V1001` replaces
configured ignore, then subtracts from selection. Each rule has a registry
default severity; `[lint.severity]` overrides it per project.
`--deny-warnings` promotes remaining warnings to exit 1 without changing severity.
`--output-format text|json|sarif|github` selects the diagnostic format; see
[GitHub annotations](#github-annotations) for the fourth.
`--show-suppressed` also lists findings a suppression directive removed; see
[suppressed findings](#suppressed-findings). `--no-ignore-file` skips
`verse-lint.ignore` for one run; see [ignore file](#ignore-file).
`--fix --diff` previews the safe edits a write run would make and writes
nothing; see [fix preview](#fix-preview-with---fix---diff).
`--semantic-coverage` prints the run's semantic coverage as JSON and runs no
rule; `--require-complete-semantics` turns an incomplete model into exit 2; see
[coverage and the strict switch](#--semantic-coverage-and---require-complete-semantics).
`--explain V1001` prints one rule's registry summary and its document from the
binary itself, without reading configuration or sources; see
[reading a rule](#reading-a-rule-with---explain-rule).

### Rule selection and family prefixes

`select`/`ignore` entries — on the command line and in the `[lint]` arrays — are
either a complete rule ID (`V1001`) or a rule-family prefix: `V` followed by zero
or more ASCII digits (`V`, `V1`, `V2`). A prefix expands to every registered rule
whose ID starts with it, so `--select V1` is the
V1001/V1002/V1003/V1004/V1005 family, and `--select V` is the whole registry.
Expansion reads the live registry, so a rule added in a later release becomes
reachable through an existing prefix without editing the selection.

Both lists are expanded before subtraction, so `--select V --ignore V2` keeps the
V1 family: an `ignore` prefix removes the rules it names, never a literal string.
Duplicates and overlapping entries collapse to one effective set, which is still
ordered by ID. `--show-config` always prints the expanded complete IDs, never a
prefix, so the effective set is unambiguous.

Anything that cannot be resolved is a configuration error with exit 2 before any
source is inspected: a prefix matching zero registered rules (`V9`) names the
prefix and that no registered rule matched; a malformed entry (lowercase `v1`,
`V1001x`, a bare number `1001`, `--select ""` or a trailing comma) names the
offending entry and the accepted forms. A typo is never silently ignored, and an
effective set that subtracts to zero rules is still an error. Prefixes are
accepted only for `select`/`ignore`: `[lint.severity]` keys and
[suppression](suppressions.md) directives keep requiring complete IDs.

## Configuration

```toml
schema-version = 1
[files]
exclude = ["Vendor/**"]
[lint]
select = ["V1001", "V1002", "V1003", "V2001"] # V2001 also has to be selected
ignore = []
max-line-length = 120 # used only when V2001 is selected
indent-width = 4 # used only when V1004 is selected; 1..=16, never inferred
external-names = [] # known external names V3002 should leave alone
shadow-allow = [] # identifiers V3003 must never report as shadowing
[lint.severity]
V2001 = "error"
V1001 = "warning"
```

`--config` wins. Otherwise search CWD upwards, including but not crossing the
first `.git` boundary. With virtual stdin, start at the virtual parent. One
config per invocation, no nested/global merging. Exclude/label root is config
parent or CWD. Unknown top-level, files, lint and `[lint.severity]` keys fail;
sibling `[format]` is required to be a table but its own keys/values are
deliberately not validated. `max-line-length` must be 1..1,000,000 and
`indent-width` must be an integer in 1..=16.
`--show-config` shows effective CLI rule overrides, the expanded complete rule
IDs behind `select`/`ignore`, the effective severity of every registered rule,
configured `external-names`, configured `shadow-allow`, the resolved
`indent-width`, config source and root without inspecting inputs.

### `[lint] indent-width`

`indent-width` is an integer, `4` by default, and it changes only
[V1004](rules/v1004.md): a structural space-indent run whose length is not a
multiple of this width is reported.

```toml
[lint]
select = ["V1004"]
indent-width = 2
```

Accepted values are `1..=16`. `0`, `17`, a negative number, a float or a string
is a configuration error with exit 2 that names the key — **even when V1004 is
not selected**, which matches how `max-line-length` is validated today rather
than making an unusable value silently acceptable until a rule reads it. The tool
never infers the width from the file's most common indentation; explicit
configuration is the only source. Like every other option it does nothing
unless its rule is in the active set, and `--show-config` prints the resolved
value (`indent-width = 4`).

### `[lint] unused-parameters`

`unused-parameters` is a boolean, `false` by default, and it changes only
[V3001](rules/v3001.md): with `false` an unused function parameter is never
reported, and with `true` it is reported under the same exclusions as an unused
local. `_`-prefixed parameters are never reported in either mode. The switch does
nothing unless V3001 is selected. `--show-config` prints the resolved value
(`unused-parameters = false`).

### `[lint] external-names`

`external-names` is a list of exact, case-sensitive strings, empty by default.
It only affects [V3002](rules/v3002.md), and only when the name is otherwise
unresolved in a complete local scope graph. Add identifiers supplied by
another file or an API that this linter cannot model:

```toml
[lint]
select = ["V3002"]
external-names = ["ProjectApi", "ImportedHelper"]
```

V3002 has no Verse/UEFN API database. **Start with a report-only job using
`--select V3002`**, review its results, and add confirmed external names here;
do not assume that a V3002 result proves the compiler will reject the name. The
short built-in allowlist is documented in [the V3002 rule page](rules/v3002.md).

### `[lint] shadow-allow`

`shadow-allow` is a list of exact, case-sensitive strings, empty by default. It
only affects [V3003](rules/v3003.md): an identifier named here is never reported
as shadowing, so a project can keep a deliberate naming convention without
turning the rule off. The entries create no bindings and change no other rule;
empty entries are rejected. `--show-config` prints the resolved list.

```toml
[lint]
select = ["V3003"]
shadow-allow = ["Index", "Slot"]
```

### V3001, V3002 and V3003 on an incomplete graph

All three semantic rules report nothing at all for a file whose graph is
incomplete — no diagnostic, no execution error, exit 0 for that file — under
every configuration, including `--select V3001`, `--select V3002`, `--select
V3003`, `--select V`, `unused-parameters = true` and any `shadow-allow`
list. Incompleteness is the model's, not the file's
cleanliness: `--dump-scopes` shows it as `isComplete: false` together with the
unsupported CST kinds, and `--semantic-coverage` counts it. The alternative —
claiming a declaration is unused, a reference unresolved, or a name shadowed
when the graph could not see all names — risks deleting or renaming live code,
so silence is the documented behavior rather than a gap.
`--require-complete-semantics` is the opt-in way to turn that silence into a
visible failure: with it an incomplete source is an execution error and exit 2.
See [semantic model](semantic-model.md), [V3001](rules/v3001.md),
[V3002](rules/v3002.md), and [V3003](rules/v3003.md).

### V2003 mixed line endings

Mixed LF and CRLF inside one file is preserved byte for byte, which is the right
behaviour for a read-only linter and also why the tool accepted it silently.
[V2003](rules/v2003.md) is that opt-in policy warning: warn a file that contains
both terminator styles, and recompute no byte of it. It is off by default, so
`--select V2003`, `--select V2` or `[lint] select` is how a project turns it on;
`[lint.severity]` only changes its severity once it is selected.

The check reads source bytes, not tokens, because a terminator is a byte-level
property: one inside a string or a comment counts exactly like one between two
statements. It still runs only for a file the ordinary parse and coverage
validation accepted, so an unanalysable file stays an execution error with no
V2003 finding.

Exactly one finding per file, anchored at the first terminator whose kind
differs from the file's first terminator, with the range covering that
terminator only (`\r\n` → two bytes, `\n` → one byte). LF-only, CRLF-only,
empty, terminator-free and BOM-prefixed files are clean. A trailing CRLF after
LF lines is reported like any other mix. Suppression is the ordinary line
directive on the diagnosed line, plus `--ignore V2003` / `[lint] ignore`.
`--fix` never touches it: normalising endings rewrites every line, which is the
wholesale change the rule warns about.

### V1005 excess-final-blank-lines

A file that ends with blank lines survives every other rule: V1001 looks at
whitespace *on* a line and V1002 only refuses a missing terminator.
[V1005](rules/v1005.md) is the opt-in warning for that tail. It is off by
default, so `--select V1005`, `--select V1`, `--select V` or `[lint] select` is
how a project turns it on.

The check reads the token stream: everything after the last non-trivia token is
terminators only. Trivia is a BOM, a space or a terminator; a comment line and
any code are content, so a terminator inside a string, a character literal or a
comment is never counted and a final comment line anchors the tail after
itself. Exactly one final terminator is clean, two or more are reported as
**one** finding per file whose range runs from the first blank line to end of
file. Empty, BOM-only and whitespace-only files are clean — a whitespace-only
trailing line belongs to V1001, and this rule counts only genuinely empty lines
so the two never describe one line.

It is **file-level** like V1002: a `disable-line` or `disable-next-line`
directive naming it fails with exit 2 ("file-level V1005 cannot be suppressed
by a line directive; use config ignore"), whether or not it is selected. Use
`--ignore V1005` / `[lint] ignore` instead.

`--fix` deletes the reported tail, leaving the one terminator that ends the last
content line byte-identical, so a CRLF file keeps CRLF and a BOM stays first;
`--fix --diff` previews that edit and writes nothing. The tail the rule does not
report is the tail the fix does not touch: a whitespace-only trailing line stays
V1001's finding, a terminator inside a comment or string belongs to its protected
token, and a file that does not select V1005 keeps that tail — an unselected
V1005 plans no edit, though another selected rule can still rewrite the file.
See [V1005](rules/v1005.md) and [safe fixes](fixes.md).

### V1004 space-indent-width

V1003 flags a tab in structural indentation but deliberately never guesses a
tab's visual width. The neighbouring case is space indentation that is not a
multiple of the project's width, which produces content no formatter round-trips
predictably. [V1004](rules/v1004.md) is that opt-in policy warning: with
`[lint] indent-width` (default `4`) it reports one warning per structural line
whose leading space run has the wrong length. It is off by default, so
`--select V1004`, `--select V1`, `--select V` or `[lint] select` is how a
project turns it on.

**The width is never inferred.** It comes from configuration only — not from the
file's most common indentation and not from a tab's visual width — because a
wrong guess silently changes block ownership. The run uses the same structural
predicate as V1003 (physical line start, `depth == 0`, code on the line), and a
run that contains a tab is left to V1003 alone, so the two rules never
(double-)report one line. Blank lines, whitespace-only lines, comment-only lines,
string/comment interiors and non-zero-depth continuation lines are not
diagnosed, and `--fix` never touches it: adding or removing spaces would change
block structure, which is exactly what the rule warns about. Suppression is the
ordinary line directive on the diagnosed line, plus `--ignore V1004` /
`[lint] ignore`.

`[lint.severity]` promotes or demotes an already-registered rule for this
project; it never adds a rule. Keys must be complete rule IDs that appear in the
registry — an unknown or abbreviated ID (`V1`, `V9999`) is a configuration error.
Unlike `select`/`ignore`, a prefix such as `V1` is never expanded here: a severity
override has to name one rule.
Values must be the exact lowercase literals
`"error"` or `"warning"`; anything else, including `"Error"`, an empty string or
a non-string TOML value, is a configuration error that names the offending key.
Both fail the run with exit 2 before any source is inspected, so stdout carries
no diagnostics.

The override changes only how a finding is reported. Selection stays independent:
an overridden rule that is not selected still produces nothing, and a selected
rule that is not overridden keeps its registry severity. Suppression directives,
`--deny-warnings` and safe fixes behave as before. Text output keeps the
`path:line:column: severity rule-id message` shape, and JSON `errors`/`warnings`,
SARIF `results[].level` and the SARIF run summary all count the effective
severity. A `github` annotation follows it too: `::error` for error severity and
`::warning` for warning severity. SARIF `tool.driver.rules[].defaultConfiguration.level` deliberately
keeps the registry default: it documents the tool default, not this project's
policy.

Local parent/nested `.gitignore` rules and negation apply during discovery;
global Git ignores do not. Hidden entries, `.git`, `Saved`, `Intermediate` and
`*.digest.verse` are skipped. An explicit file bypasses gitignore/hidden rules,
not generated-file or config exclusion protections. Recursive links/junctions
are skipped; explicit reparse paths or parents fail. Repeated canonical paths
are deduplicated (including tested Windows case aliases).
Distinct hard-link paths are separate read-only inputs; `--fix` refuses hard-linked
sources before writing.
There is no CLI glob expansion. Zero sources is exit 2, not successful inspection.
`--verbose` explains exclusions on stderr, naming the source that excluded each
path (`verse.toml`, `verse-lint.ignore` or `.gitignore`).

### Ignore file

`verse-lint.ignore` is one shared exclusion list for a project that needs the same
skips in several repositories. It is read from **one** location: the directory
owning the resolved `verse.toml`, or CWD when no configuration was found. There is
no parent-directory search, no nested per-subdirectory ignore file and no
user-level ignore file.

```text
# generated output and vendored dependencies
Content/Generated/**
Vendor/**
Saved_*/Intermediate/**
```

One relative forward-slash glob per line. A blank line, and a line whose first
non-blank character is `#`, is skipped; each entry is trimmed. A `#` that is not
leading belongs to the pattern, so `build#1.verse` is a pattern, not a comment.
Accepted entries follow exactly the `[files] exclude` grammar, so the same forms
are rejected as a configuration error with exit 2 and the offending line number:

- negation (`!name.verse`)
- an absolute path (`/Content/**`)
- a drive letter or colon (`C:/project/**`)
- a backslash (`Content\**`)
- an entry longer than 4,096 bytes

The file may hold at most 256 effective patterns and be at most 256 KiB; comments
and blank lines do not consume the pattern budget. Both numbers are
machine-checked in [Limits](#output-contract) below. Exceeding either is exit 2,
reported before any source is inspected and before any fix is written.

`[files] exclude` and `verse-lint.ignore` combine as a union: a path either source
matches is skipped. Neither overrides the other, and there is no "last match
wins" rule. An explicit file argument bypasses `verse-lint.ignore` exactly as it
bypasses `[files] exclude`; generated-file protections (`Saved`, `Intermediate`,
`*.digest.verse`, `.git`) stay non-bypassable. A missing ignore file is not an
error; an unreadable one is exit 2 with a message naming the path.

`--no-ignore-file` disables the file for one invocation without touching it, which
restores the behaviour of a directory that has none. `--show-config` reports in a
header comment whether an ignore file was found, its path, and the merged
effective pattern count (its own patterns plus `[files] exclude`), so the number
that actually excludes is visible in one place. `--verbose` keeps the
attribution per path, so `verse.toml`, `verse-lint.ignore` and `.gitignore`
exclusions remain distinguishable.

## Suppressed findings

Suppression directives ([suppressions](suppressions.md)) remove findings from
ordinary output. `--show-suppressed` lists them again, so a suppression written
for code that has since changed can be reviewed without editing the source first.
The flag changes reporting only:

- Without it, output is exactly as before: suppressed findings are not printed
  and `summary.suppressed` is their only trace.
- With it, suppressed findings are reported alongside active ones, marked as
  suppressed, and sorted by the same path/byte-offset/rule-ID key, so a mixed
  list still reads in source order.
- Text output appends ` (suppressed)` after the message. The marker is stable: no
  rule message ends with it, so a line without it is an active finding.
- JSON sets the per-diagnostic `suppressed` boolean, present on every diagnostic
  in every run. `summary.suppressed` keeps its meaning and still counts these
  findings; `errors`, `warnings` and SARIF `results` count only active ones.
- JSON also carries `suppressedBy` on every diagnostic: the directive that
  removed the finding, so a reviewer does not have to re-read the file to find
  it. It is `null` on an active finding and an object otherwise:

  ```json
  "suppressedBy": {
    "mode": "disable-next-line",
    "position": { "byteOffset": 9, "line": 2, "column": 1 }
  }
  ```

  `mode` is `disable-line` or `disable-next-line`. `position` is the directive
  comment's `#` token start, with the same half-open byte-offset and one-based
  line/Unicode-scalar column rules as `range` below. When two directives reach
  the same finding (`disable-next-line` above it and `disable-line` on its own
  line), the earlier one is reported; one directive naming several IDs reports
  the same `mode` and `position` to each finding it removed. The rule and the
  tie-break are in [suppressions](suppressions.md).
- [GitHub annotations](#github-annotations) report a shown suppressed finding as
  `::notice`, which cannot fail a check run or change the exit code.
- SARIF omits suppressed findings from `results` (see [SARIF](sarif.md)); the run
  summary still reports the `suppressed` count.

Suppressed findings never change the exit code, with or without the flag, and
`--deny-warnings` ignores them. They still count toward the 10,000-diagnostic
budget, as before. `--show-suppressed --show-config` is rejected like every other
`--show-config` conflict (exit 2).

With `--fix`, a suppressed finding is reported at its position in the **saved**
source, consistent with how active diagnostics are reported after a successful
write. `suppressedBy` describes the same document, so its `position` is
re-derived from the saved source too and never points at a pre-write offset. A
file the run could not save keeps inspected-original positions, which the
execution error states explicitly; the same applies without the flag.

The JSON addition is additive: existing fields keep their meaning, and the new
`suppressed` boolean and `suppressedBy` are always present, so a consumer that
ignores unknown fields keeps working. `schemaVersion` therefore stays `1`, and
[diagnostics.schema.json](diagnostics.schema.json) documents both as required in
the same release.

## Fix preview with `--fix --diff`

`--fix --diff` runs the complete safe-fix pipeline — candidate collection, span
and hash validation, reparse, token/structure comparison and bounded convergence
— and then prints the planned change instead of writing it. No byte of any file
changes, `summary.filesChanged` stays `0`, and the plan is the same one a write
run would apply. See [safe fixes](fixes.md#preview-with---fix---diff) for the
validation contract and the display-only normalisations.

```text
verse-lint Content --fix --diff
```

```diff
--- a/Content/device.verse
+++ b/Content/device.verse
@@ -1,3 +1,3 @@
 A := 1
-B := 2  
+B := 2
 C := 3
```

stdout carries the unified diff and nothing else; the text diagnostics for
findings that survive the plan move to stderr in this mode, so stdout is never
two formats at once. The exit code is the ordinary one: remaining errors exit 1,
incomplete inspection exits 2, and a failed plan prints no partial diff. Output
is line-oriented with 3 lines of context, one `--- a/<path>` / `+++ b/<path>`
pair per changed file, `/`-separated config-root-relative paths, and no
timestamps or index hashes. A CRLF source prints without its CR and a leading BOM
is not printed; both stay in the bytes a real `--fix` writes, and every other
control character except TAB is escaped as `\u{XXXX}`.

stderr closes the run with its scope:

```text
checked 3 file(s), would change 1
```

The first count is the number of sources the run analysed, the second the number
of files a write run would commit. A preview writes nothing, so that second
number is the plan's and `summary.filesChanged` stays `0`. A file whose finding
has no safe edit is analysed, reported as a diagnostic and never counted as a
change; the same line reports `checked 0 file(s), would change 0` for a run with
no eligible source, which keeps its documented exit 2. A nonzero suppressed count
follows on its own line, `suppressed 1 diagnostic(s)`, so the scope is never
stated twice.

Six combinations are rejected with exit 2 before any source is analysed, and
none of them changes a file:

| Combination | Why |
| --- | --- |
| `--diff` without `--fix` | the preview renders the fix plan, so there is nothing to preview |
| `--fix --diff` with stdin | `--fix` already refuses stdin, which is not a write target |
| `--fix --diff --output-format json` | the diff has no JSON representation in this release |
| `--fix --diff --output-format sarif` | same: one format on stdout |
| `--fix --diff --output-format github` | same: one format on stdout |
| `--fix --diff --show-config` | `--show-config` is not a source run |

## Output contract

Text stdout: `path:line:column: severity rule-id message`, no success banners.
Execution errors go to stderr. `--color auto|always|never` affects text only;
auto respects terminal detection and `NO_COLOR`.
JSON stdout conforms to [diagnostics.schema.json](diagnostics.schema.json).
`schemaVersion` is 1. Every run contains `tool`, `diagnostics`, `executionErrors`
and `summary`, including recoverable argument/config failures when a valid JSON
output request can be identified. Invalid output format itself uses stderr only.
`--help` and `--version` bypass config. JSON never contains ANSI color or progress logs.

Copy-pasteable recipes that consume these formats — a VS Code problem matcher,
a save-time stdin run, pre-commit hooks for `sh` and PowerShell, a GitHub Actions
job and a JSON summary read — are in
[editor, pre-commit and CI integration](integration.md). They add no flag and
describe no behaviour this section does not define.

- Every diagnostic has path, ruleId, severity, message, range, fixable,
  suppressed and suppressedBy. `severity` is the effective value after
  `[lint.severity]`. `suppressed` is always present: `false` for a reported
  finding and `true` for a finding `--show-suppressed` listed after a directive
  removed it. `suppressedBy` is always present too: `null` for a reported
  finding, and otherwise the directive's `mode` and `#` `position` as
  [suppressed findings](#suppressed-findings) describes.
- Range is half-open. Start/end contain zero-based UTF-8 byteOffset including
  BOM, and one-based line/Unicode-scalar column excluding initial BOM. Columns
  are not visual widths or UTF-16 units. CRLF counts as one line ending.
- `fixable` marks the rule's safe-edit capability, not that an edit was applied.
  Successful `--fix` reports remaining diagnostics at their saved-source positions.
- Paths use `/`, relative to config root; another Windows volume may require
  an absolute path. Stdin uses its virtual path or `<stdin>`, never a fake file.
- Diagnostics sort by path, byte offset, then rule ID. No timestamps or unstable
  run IDs. Same arguments/input yield identical JSON apart from external errors.
- Execution errors contain a message and optional path. They are not lint rules.
- `filesChecked` counts successfully analyzed files, not failed attempts.
  `errors`/`warnings` count active diagnostics only, never suppressed ones.
  `filesChanged` counts successful writes only; `suppressed` counts otherwise
  emitted active-rule diagnostics removed by directives, whether or not
  `--show-suppressed` listed them. `complete=false` if any execution error
  occurred.
- A `--fix` run states its own scope on stderr in **every** output format, so a
  JSON, SARIF or GitHub stdout stays one document and a `--fix --diff` stdout
  stays the unified diff:

  ```text
  checked 8 file(s), changed 3
  ```

  The first count is the analyzed candidates, the second the files whose bytes
  the run committed — or, with `--fix --diff`, would commit, where the line reads
  `checked 8 file(s), would change 3`. A refused file is an execution error of
  its own and is never a change, and a run with no eligible source keeps its
  documented exit 2 and prints `checked 0 file(s), changed 0`. That scope line is
  the only one: text mode still reports a nonzero suppressed count, but as its
  own line, `suppressed 3 diagnostic(s)`, so no run states two scopes.
- Partial inspection retains diagnostics from successfully analyzed files but
  exits 2. Otherwise errors (or warnings with deny-warnings) exit 1; clean is 0.
  Failure to write stdout also exits 2.

Limits:

- 8 MiB per source file
- 64 MiB total successfully read input
- 10,000 source files
- 100,000 visited entries
- 128 directory levels
- 256 KiB config file
- 256 KiB ignore file
- 256 exclude globs
- 256 ignore patterns
- 4,096 bytes per exclude glob
- 10,000 diagnostics per invocation

The diagnostic count includes suppressed findings. An exceeding file produces an
execution error instead of claiming its partial diagnostics complete. Previously
completed files remain in output. No fixing begins on limit failure. Parser
limits are in [parser-design.md](parser-design.md).

Each bullet above is machine-checked against the constant that enforces it by
`src/doc-drift-tests.rs`, so the prose cannot advertise a number the code no
longer uses. Keep one limit per bullet.

### Limit coverage

Every limit above is covered at its boundary and one step past it by
`tests/limits-cli.rs` and the unit tests in `src/`. Past-limit runs assert exit 2,
an execution-error classification (never a lint rule), `complete: false`, and that
`--fix` wrote nothing. Walk limits also assert that files discovered before the
failure keep their diagnostics. The diagnostic budget applies to the whole
invocation, so it is also covered across files: one file spends the budget, a
clean later file still succeeds and is still counted, the finding a later file
adds past the spent budget is the execution error naming that file, and the
suppressed findings of the earlier file are shown to consume the same budget.

Two limits are only proven at the predicate level in the ordinary verification
path, because reaching them literally needs a heavy fixture. Both have a full
end-to-end test gated behind `VERSE_LINT_HEAVY_LIMIT_TESTS=1`; see
[integration testing](integration-testing.md).

- 64 MiB total read input: `files::total_bytes_exceeded` is unit tested on both
  sides of the bound, and `tests/limits-cli.rs` gates the 64 MiB aggregate run.
- One million fingerprint events: `syntax::tree_limit` is unit tested on both
  sides of the bound, and `tests/limits-cli.rs` gates the full-size input.

Two walker limits are proven at the walker level rather than end to end, because
building the input would dominate the verification path:

- 100,000 visited entries: `files::MAX_VISITED_ENTRIES` is tested at its boundary
  and one past it through the walker's `visit` entry point, which is the same
  comparison production runs; the deep-nesting cases in `tests/limits-cli.rs`
  prove the shared "directory traversal resource limit" failure end to end.
- 10,000 source files: the walker test proves the 10,000th file is accepted and
  the next refused; a CLI run also covers the refusal with `--fix` in
  `tests/fix-cli.rs`.

One documented limit is **not** testable as written and is recorded here rather
than silently left unverified: the two-second parse budget is enforced by a
wall-clock `progress_callback`. A real parse that exceeds two seconds would make
the test flake on a loaded CI runner, so the budget predicate
(`syntax::parse_budget_exceeded`) and a zero-budget refusal are tested instead,
and the two-second duration itself is asserted as a constant. No test forces a
real parse to take two seconds.

`scripts/verify-json.ps1` validates real release-binary JSON and SARIF for exit
0/1/2, fixes, suppression, Unicode paths, virtual stdin, I/O and argument failure
with PowerShell 7's JSON Schema validator. An invalid version must be rejected.

`verse-lint.ignore` is covered end to end by `tests/ignore-file-cli.rs`: discovery
exclusion, the union with `[files] exclude`, comment/whitespace handling, every
rejected entry form with its line number, both caps at their boundary and one past
it, `--no-ignore-file`, explicit-argument bypass, `--verbose` attribution and
`--show-config` output. The parser and loader are also unit tested in
`src/files.rs`.

## Reading a rule with `--explain <RULE>`

A `V3003` in a CI log names a rule whose rationale lives in
`docs/rules/<id>.md`, a directory the installed binary does not carry and that
neither crates.io nor docs.rs serves. `--explain` closes that gap: it prints the
registry summary line and the embedded document, and exits 0 without resolving
configuration, opening a source file or running any rule.

```text
verse-lint --explain V1001
verse-lint --explain V3003 --color never
```

```text
V1001 TrailingWhitespace — default: on; default severity: error; safe fix: yes
document: docs/rules/v1001.md

# V1001 — trailing-whitespace
…
```

The summary line carries the registry facts that decide how a rule reports: ID,
SARIF-style name, whether it is selected by default, its default severity and
whether a safe fix exists. Those facts come from the same `REGISTRY` that
selection, `--show-config` and SARIF metadata read, so they cannot disagree with
what a run actually does. A `[lint.severity]` override or a `--select` in a
project does not change this output: it documents the tool default, exactly as
SARIF `defaultConfiguration.level` does.

The document text is `include_str!`-embedded at build time, from the repository's
own `docs/rules/<id>.md`. It is not a second hand-written copy of the prose and
is not read from disk at run time, so it works on any machine that has the
binary. A unit test fails if a `REGISTRY` entry has no embedded document, which
is why the mapping sits next to the registry.

The argument is one complete registered ID (`V1001`). Prefixes are a
`select`/`ignore` form and are not accepted here — `--explain V1` names nothing
to describe. A malformed entry (`v1001`, `V1001x`, `1001`) and an unregistered
ID (`V9999`) both exit 2 with the existing configuration-error style, before
anything is read. Like `--show-config`, `--explain` describes the tool rather
than a project, so it conflicts with `paths`, `--fix`, `--diff`,
`--output-format`, `--select`, `--ignore`, `--show-suppressed`, `--show-config`,
`--dump-scopes`, `--semantic-coverage` and `--require-complete-semantics`; each
rejection is exit 2 and prints no rule document. The output is plain text in
every case: `--color` is accepted but has no effect, even with `--color always`.
`--deny-warnings` and `--verbose` are also accepted but have no effect in explain
mode: no lint warnings are evaluated and no files are discovered. A successful
explain always exits 0.

## `--dump-scopes` (unstable, for rule authors)

`--dump-scopes` prints the per-file scope graph as JSON to stdout and exits 0
without running any rule. It is a diagnostic surface for people writing rules,
**not a stable public contract**: its shape may change without notice, and
nothing should depend on it programmatically.

```text
verse-lint Content/device.verse --dump-scopes
verse-lint - --dump-scopes < device.verse
```

The document is versioned (`schemaVersion`) and deterministic for the same input.
It contains `files`, each with `path`, `scopes` (kind, parent), `bindings`
(name, kind, scope, byte range, mutable), `references` (name, byte range, scope,
`resolved` as an index into `bindings` or `null`), `skipped` (unsupported CST
kinds, by count) and `isComplete`, plus a `summary` section carrying the same
coverage summary `--semantic-coverage` prints below. Ranges are half-open byte
offsets with the same conventions as diagnostic ranges.

`isComplete: false` means the model could not classify every name-bearing
construct, so a semantic rule must not report from that file. See
[semantic model](semantic-model.md).

`--dump-scopes` conflicts with `--fix` and `--show-config`, with
`--semantic-coverage` (both write a JSON document to stdout), and with every
`--output-format` other than the default text setting (naming `text` explicitly
is accepted). Each conflict exits 2. A requested `json` or `sarif` format still
reports the conflict through its normal envelope rather than printing a graph;
`github` reports it on stderr with the text-format wording, like any execution
error.
The flag counts toward the existing per-source byte, nesting and token limits and
fails closed — exit 2 with no graph — on inputs that today fail coverage
validation. It never runs a rule, so it needs no active rule selection.
File discovery is the same as a lint run: `[files] exclude` and
`verse-lint.ignore` apply, and `--no-ignore-file` skips the ignore file.

## `--semantic-coverage` and `--require-complete-semantics`

`--semantic-coverage` prints **only** the run's semantic coverage as versioned
JSON, runs no rule, and exits 0 even when coverage is low.

```text
verse-lint Content --semantic-coverage
verse-lint - --semantic-coverage < Content/device.verse
```

The document conforms to [coverage.schema.json](coverage.schema.json)
(`schemaVersion` 1) and contains a run `summary` plus the per-`files` entries it
was built from, so the total and the parts always agree:

| summary field | meaning |
| --- | --- |
| `sourcesAnalyzed` | sources that passed coverage validation and were walked |
| `completeSources` | sources with `isComplete: true` |
| `incompleteSources` | sources with `isComplete: false` |
| `skippedKinds` | unsupported CST kinds across the run, by count |
| `bindingsByKind` | bindings by kind, e.g. `constant`, `parameter`, `function` |
| `referencesByKind` | references by kind: `local`, `member`, `extensionReceiver` |
| `resolvedReferences` | references that resolved to a binding |
| `unresolvedReferences` | references that resolved to nothing |

`resolvedReferences` and `unresolvedReferences` always sum to the
`referencesByKind` total. The summary is built only from ordered containers, so
the same input yields the same bytes.

**Exit contract: 0 for a successful report, including low coverage.** Low
coverage is information, not an error: a number a CI reporting step reads is
useless if a low value fails the job. The counts describe the tool's coverage of
the input, not the code's quality. Every other exit code keeps its existing
meaning — 2 for an incomplete inspection (a source the tool refuses, an I/O
failure, a limit, a conflict), with no partial document printed.

`--require-complete-semantics` changes the exit contract deliberately: with it,
any analyzed source whose model is `isComplete: false` is an execution error and
the run exits 2. It applies to a lint run, to `--semantic-coverage` and to
`--dump-scopes`, so a strict project can refuse a clean result from an
incomplete model in one flag.

```text
verse-lint Content --require-complete-semantics --select V3001
verse-lint Content --semantic-coverage --require-complete-semantics
```

The message names the file and the unsupported kinds, e.g.
`Content/device.verse: semantic model is incomplete (--require-complete-semantics); unsupported constructs: field_initializer (1)`.
**It is off by default and is documented as strict**: enabling it in an existing
project turns every currently unsupported construct into a build failure, and
without the flag the same sources simply produce no semantic findings and exit
0.

Both flags conflict with `--fix` and `--show-config`, and each exits 2 before any
source is analysed; `--require-complete-semantics` refuses `--fix` and
`--show-config` for the same reason. `--dump-scopes` and `--semantic-coverage`
also conflict with each other, because each owns stdout with its own document.
Like `--dump-scopes`, `--semantic-coverage` accepts only the default text
setting: a requested machine format reports the conflict through that format's
envelope instead of printing a summary. Neither flag weakens a limit, guard or
rejection: both read through the same byte, total, nesting, token and coverage
validation as a lint run.

## GitHub annotations

`--output-format github` turns each reported diagnostic into one
[GitHub Actions workflow command](https://docs.github.com/actions/reference/workflow-commands-for-github-actions)
on stdout, so a pull-request job annotates the diff with no code-scanning setup
and no upload:

```text
::error file=Content/device.verse,line=12,col=7,endLine=12,endColumn=9,title=V1001 TrailingWhitespace::Trailing whitespace
```

```powershell
verse-lint Content --output-format github
```

GitHub shows at most **10 warning and 10 error annotations per step**; further
workflow commands still run but are not attached to the diff. Use
`--output-format json` or `sarif` when you need the complete list. Because the
count is per step, splitting a run does not raise it: select the rules that
matter for the PR job, or keep the annotations for review and the JSON for
reporting.

- Command level follows the finding, not the rule family: `::error` for an
error-severity diagnostic, `::warning` for a warning-severity one.
- Region properties are the same numbers JSON and SARIF report for that input —
one-based `line`/`col`/`endLine`/`endColumn` with Unicode scalar columns, not
visual widths — so an annotation, a JSON `range` and a SARIF `region` describe
the same bytes.
- Paths are the same `/`-separated, config-root-relative paths text and JSON use,
so they line up with SARIF artifacts. Escaping is applied on top; it changes the
annotation only, never the reported path.

  GitHub resolves `file=` against the **repository root**, so an annotation
aligns only when the resolved configuration root is that root — the ordinary
case of a `verse.toml` (or CWD) at the top of the checkout. When the
configuration lives in a subdirectory, the path is still relative to it and
GitHub cannot find the file: for a nested `Content/verse.toml`, a finding in
`Content/Sub/device.verse` is emitted as `file=Sub/device.verse`. This format
does not discover the checkout root to rewrite it, because that would report a
path text and SARIF never emit and this slice adds no repository discovery.
Changing the job's working directory does not help: from `Content` the same
finding is still `file=Sub/device.verse`, because the path stays relative to the
configuration root while GitHub still resolves it against the repository root.
What aligns annotations is making the configuration root the repository root:
keep `verse.toml` at the top of the checkout, or, with no `verse.toml` there, run
from the top of the checkout without `--config` (CWD is then the root; a nested
`Content/verse.toml` is not found by the upward search and does not apply). A run
from a subdirectory with no configuration above it makes that subdirectory the
root and misaligns the same way. JSON and SARIF are unaffected either way: their
paths are explicitly based at the config root.
- Ordering is the shared diagnostic order (path, byte offset, rule ID), so the
same input yields the same bytes.
- Nothing else goes to stdout: no summary line, no banner, no `::group::`,
`::set-output` or `::add-matcher`. Execution errors keep the text-format stderr
wording, and a run with them still exits 2. Exit codes are unchanged: 0 clean,
1 violations (or warnings under `--deny-warnings`), 2 incomplete or
configuration failure.
- `--color` is accepted and inert here. A workflow command never carries ANSI,
so `auto`, `always` and `never` produce identical bytes.
- No network access, no GitHub API call, no token handling and no `GITHUB_*`
sniffing. The format is explicit: there is no `GITHUB_ACTIONS`
auto-detection mode.

Escaping is mandatory, because a raw `%`, CR, LF, `:` or `,` inside a value
would otherwise terminate the property list and silently truncate or
mis-attribute the annotation. It is applied in exactly two places:

| Field | Escaped sequences |
| --- | --- |
| `message` (after `::`) | `%` → `%25`, CR → `%0D`, LF → `%0A` |
| Every property value (`file`, `title`) | the same, plus `:` → `%3A`, `,` → `%2C` |

A message keeps its colons and commas, so ordinary prose is unchanged; a path
containing `,`, `:` or a newline stays one property value. Non-ASCII characters
pass through unchanged — the annotation is UTF-8 and only the five reserved
characters need a sequence. Escaping is lossless and single-pass: an already
escaped `%25` becomes `%2525`, and the runner decodes it back.

Suppressed findings (see [suppressed findings](#suppressed-findings)) are
reported as `::notice`, not `::error`, when `--show-suppressed` asks for them:
GitHub's command vocabulary has no per-finding suppression field, and inventing
a non-standard property would make the annotation depend on a consumer that does
not exist. `::notice` is the documented choice because a notice cannot fail a
check run, which matches the rule that a suppressed finding never changes the
exit code. Without the flag they are not annotated at all.

An example workflow step in your own repository:

```yaml
- name: Lint Verse
  shell: pwsh
  run: ./verse-lint.exe Content --output-format github
```

Run it in the pull-request job that already builds or tests the project. The
step annotates the files in that PR because GitHub associates a workflow command
with the run, not with an uploaded report. This repository ships no such
workflow: see [SARIF](sarif.md#upload-policy-none) and
[ADR 0001](adr/0001-sarif-upload-policy.md) for why no upload path exists.
