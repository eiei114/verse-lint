# Style rules

These are tool policies, not compiler/type/effect diagnostics. Literal/comment
protection and syntax coverage validation apply before any rule runs.

| Rule | Default | Severity | Safe fix |
|---|---|---|---|
| [V1001 trailing-whitespace](rules/v1001.md) | On | error | Remove trivia |
| [V1002 missing-final-newline](rules/v1002.md) | On | error | Add newline |
| [V1003 tab-indentation](rules/v1003.md) | On | error | None |
| [V1004 space-indent-width](rules/v1004.md) | Off | warning | None |
| [V1005 excess-final-blank-lines](rules/v1005.md) | Off | warning | Remove excess blank lines |
| [V2001 line-too-long](rules/v2001.md) | Off | warning | None |
| [V2002 bare-todo-comment](rules/v2002.md) | Off | warning | None |
| [V2003 mixed-line-endings](rules/v2003.md) | Off | warning | None |
| [V3001 unused-declaration](rules/v3001.md) | Off | warning | None |
| [V3002 unresolved-reference](rules/v3002.md) | Off | warning | None |
| [V3003 variable-shadowing](rules/v3003.md) | Off | warning | None |

`src/rules.rs` `REGISTRY` is the single source of truth for rule ID, SARIF
`name`, severity, message, fixable flag and default selection: this table, the
default `select` list, CLI/config validation and the SARIF driver metadata are
all derived from or checked against it. Detectors dispatch on the `V####` ID
constants (`rules::V1001` …), and SARIF `ruleIndex` is resolved from `ruleId`
when rendering, so reordering `REGISTRY` cannot rebind a finding to another
rule ID. Adding a rule means one registry entry, its `rules/<id>.md` document,
one row here and one `include_str!` arm in `rules::embedded_doc` so
`--explain` can print it — never a parallel positional array. The severity
column is the registry default; a project may override it without changing this
table.

Select a complete ID (`V1001`), or a rule-family prefix of `V` plus digits: `--select
V2` enables every registered V2 rule and `--ignore V2` removes that family. Prefixes
expand over the live registry before subtraction, and `--show-config` prints the
resulting complete IDs. A prefix matching nothing, a malformed entry and an empty
effective set are configuration errors (exit 2). CLI selections replace config
selections; ignores then subtract from them. Warnings exit 0 unless `--deny-warnings`
is set. Execution errors always exit 2 and cannot be suppressed. Prefixes apply
only here — `[lint.severity]` keys and suppression directives still need complete
IDs. See [suppression syntax](suppressions.md), [configuration](cli.md) and
[fixes](fixes.md).

`verse-lint --explain <RULE>` prints the registry summary of one rule and the
text of its document from the binary itself, so a `V####` in CI output can be
read without the repository; see
[reading a rule](cli.md#reading-a-rule-with---explain-rule).

## Per-project severity

The table above is the tool default. A project may promote or demote an already
registered rule through `[lint.severity]` in `verse.toml`:

```toml
[lint]
select = ["V1001", "V1002", "V1003", "V2001"] # V2001 has to be selected as well
[lint.severity]
V2001 = "error"   # opt-in policy rule becomes a hard CI failure
V1001 = "warning" # default error is demoted for this project only
```

Only complete registered IDs are accepted, and only the exact values `"error"`
and `"warning"`; a prefix, an unknown ID, an unknown value or a non-string value
is a configuration error (exit 2) that names the offending key. The override
changes
reported severity — text, JSON `severity`, JSON `errors`/`warnings`, SARIF
`results[].level` and the GitHub annotation command level — and nothing else. It
does not select a rule, suppress a finding, disable a safe fix or bypass
`--deny-warnings`, and SARIF
driver `defaultConfiguration.level` still reports the tool default. `--show-config`
prints the resolved map for every rule in stable ID order.

## Semantic rules

V3001, V3002 and V3003 read the [scope graph](semantic-model.md) instead of the
token list, so they obey one rule no style rule needs:

> A semantic rule may report only from a graph it can prove complete.

When a file's model records any construct it could not classify, the graph is
incomplete and **all three rules report nothing for that file — no diagnostic
and no execution error — under every configuration**. That is a documented
no-op, not an error: an incomplete graph cannot prove an unused declaration, a
missing local reference or which binding an inner name captured. V3001 excludes
exported and `_`-prefixed names, `using` imports and `for`/`if` bindings, and
does not report parameters unless `[lint] unused-parameters` turns them on. V3002
is especially conservative because a name can come from an API or another file;
its built-in external names and `[lint] external-names` option are listed in
[its rule page](rules/v3002.md). Adopt V3002 first in a report-only job with
`--select V3002`, then add project-specific external names as false positives
are identified. V3003 reports only a lexical declaration that reuses a name of
an ancestor scope, and deliberately leaves out same-scope redeclaration and
type-versus-value shadowing because the model has no namespaces yet; a project
with a deliberate convention keeps it with `[lint] shadow-allow` instead of
turning the rule off. See [its rule page](rules/v3003.md). All three rules
inherit severity overrides, prefix selection, suppression, `--ignore` and
`--show-suppressed` from the shared machinery. See
[V3001](rules/v3001.md), [V3002](rules/v3002.md), [V3003](rules/v3003.md), and
the [semantic model](semantic-model.md).
