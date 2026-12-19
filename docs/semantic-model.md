# Scope graph and semantic model

This is the canonical description of the semantic layer verse-lint builds on top
of its retained CST. It covers what a scope is, what a binding is, which CST
nodes are modelled, what `isComplete: false` means, and the invariant every
semantic rule must obey. V3001 (unused declaration), V3002
(unresolved reference) and V3003 (variable shadowing) consume this graph; each
rule is documented in its [own page](rules/v3001.md), [V3002](rules/v3002.md)
and [V3003](rules/v3003.md).

## Why the tree is retained

`syntax::Document` used to parse the CST, compute the `shape` fingerprint and
drop the tree. Every rule therefore worked from the flat token list in
`src/lex.rs`, and no rule could ask what an identifier refers to. `Document` now
keeps the parsed `tree_sitter::Tree` it already validated, so `src/semantic.rs`
can walk it.

Retaining the tree changes **no** guard. `Document::parse` keeps its signature
and its failure modes: the lossless lexical scan, the coverage validation, the
adjacent-statement guard, the depth/token/parse budgets, the exact
block-comment boundary match and the `shape` fingerprint all still run, in the
same order, and still fail closed. The `Tree` is owned and lifetime-free, so it
costs no signature change. See [parser design](parser-design.md) and
[syntax snapshot](syntax-snapshot.md).

The claim that rule output is unchanged is enforced, not asserted:
`scripts/verify-baseline-parity.ps1` compares the pre-slice binary against HEAD
over the fixture corpus in text, JSON and SARIF, and `scripts/verify.ps1` fails
when any byte differs. Text and JSON are byte-exact. SARIF may differ only by
registry-derived `tool.driver.rules` metadata — an added rule entry, or a rule
flipped to fixable — the one documented exception, which relaxes stdout alone;
while stderr and the exit code still have to match.
See [baseline output parity](parser-design.md#baseline-output-parity).

What retention costs: one CST per source is held for the duration of that
source's inspection instead of being freed after fingerprinting. The bounds are
the existing ones — 8 MiB per source, CST depth 512, 1,000,000 fingerprint
events, 250,000 lexical tokens — so the retained tree is bounded by the same
limits that already gated the parse. Nothing else is kept.

## Scopes

A scope is an owning region. Every scope has a kind and a parent link; only the
file scope has no parent.

| kind | CST node it comes from |
|---|---|
| `file` | `source_file` |
| `module` | `module_definition` |
| `class` | `class_definition`, `struct_definition`, `interface_definition` |
| `function` | `function_definition`, `extension_function_definition` |
| `block` | `block_expression`, `brace_block`, `colon_block`, `indented_block`, `dot_block` |
| `for` | `for_expression` |
| `if` | `if_expression` |

Scopes are stored in creation order, which is the order a single depth-first
walk of the CST reaches them. A `class` scope is shared by the type's fields and
members; function signature parts that cannot see the parameters (specifiers,
effect specifiers, return type) are walked in the *enclosing* scope, and a
class base type is evaluated in the enclosing scope too, because a base name is
not a member of the type it derives from.

## Bindings

A binding is a declaration. It records its name, the scope that owns it, the
byte range of the declaration name (BOM included), a kind, a `mutable` flag and
an `exported` flag.

| kind | CST node |
|---|---|
| `variable` | `var_declaration` (`mutable: true`) |
| `constant` | `constant_declaration`, `field_declaration`, and the immutable `Name := expression` form of `type_definition` |
| `parameter` | `named_parameter`, `positional_parameter`, `receiver_parameter` |
| `function` | the `name` of `function_definition` / `extension_function_definition` |
| `class` / `struct` / `interface` / `enum` | the `name` of a `type_definition` whose value is that definition |
| `moduleImport` | the last segment of `local_module_path` inside `using_declaration` |
| `forBinding` | a `for_iterator` `key` / `value` / `variable` |

`typeAlias` exists in the enum but is currently unreachable: the pinned grammar
represents both `Name := class` and an immutable value binding as
`type_definition`, and nothing in the CST distinguishes a real alias. Rather
than mislabel one, the model binds the `constant` kind and leaves the alias
variant reserved.

A declaration whose name is not a plain `identifier` — a scoped name, an
operator function name — is **not** silently reclassified; it is recorded as an
unsupported kind, which makes the graph incomplete.

`exported` means *reachable from outside this file*, which is the only thing a
one-file model can know: a `public` or `protected` specifier on the declaration
(or on the `class` value of a `Name := class<public>` definition) sets it, and so
does any top-level `class` / `struct` / `interface` / `enum` name, because that
name is the module's public surface. It is not a visibility model and it never
resolves a cross-file reference — it exists so a rule cannot call an exported
name unused on intra-file evidence. `--dump-scopes` prints it per binding.

## References and resolution

A reference is an `identifier` occurrence that is not itself a declaration name.
It records its name, byte range and the scope it appears in. Two identifier
positions are deliberately *not* references: the `name` of a declaration (it is
the binding) and the attribute name (it is an annotation keyword).

`resolve()` walks from the reference's scope outward through `parent` links. In
each scope the **last** declared binding with that name wins, and a binding only
counts once its declaration starts before the reference. That gives three
properties worth stating because rules will depend on them:

- an inner block shadows an outer binding only from its declaration onward;
- a name used before a redeclaration keeps the outer binding;
- a name that is not visible anywhere returns `None`.

`None` means *unresolved*, not *does not exist*. An API bucket, a module
package path, or another file is invisible to this model. Resolution is
deterministic: it reads ordered `Vec`s only, never a `HashMap`, so the same
source always yields the same graph and the same indices.

`self.Field` is resolved against the enclosing class scope. Member lookup starts
**at the class scope**, not at the reference's lexical scope, so a same-named
local in an inner block cannot capture it, and a field is visible from anywhere
in the type even when it is declared after the method that reads it — member
lookup is not a forward-only source scan. The reference still records the
lexically enclosing scope, plus the class it was resolved through, so a rule can
tell both where the reference sits and what it names. `self` outside a class is
recorded as unsupported rather than resolved against an unrelated local. For
any other `object.Member`, the member belongs to a type this model cannot see,
so that member position is intentionally omitted from lexical references; the
object expression is still walked normally. V3002 may therefore report an
unresolved object name, but never the member name itself.

## Incompleteness and the invariant

> A semantic rule may report only from a graph it can prove complete.

The walker does not quietly skip a node it cannot classify. It counts skips by
CST node kind in a bounded map (at most 64 kinds; overflow folds into `other`,
so the map stays bounded without ever hiding that unsupported constructs exist).
If that map is non-empty, `is_complete()` is `false`.

Constructs recorded as unsupported today:

| node kind | why it is not modelled |
|---|---|
| `field_initializer` | object-construction field names target an unknown type |
| `map_literal` | a map literal's entries are modelled as unsupported rather than guessed: the file is parseable, but the graph refuses to claim its keys/values are resolved |
| `named_argument` | argument names are not binding positions |
| `case_arm` | patterns match names this model does not bind |
| `else_if_clause` (an `else if` alternative in indented-clause form: a colon-bodied clause inside an indented `if:` chain, or an `else if:` clause) | the alternative is skipped whole: its condition and branches are not walked, so names inside are neither bound nor referenced. A wholly parenthesised `if (c): … else if (c2): …` chain folds its alternatives into the same `if_expression` and has no `else_if_clause` node, so that form stays walkable |
| `member_access` on `self` outside a class | there is no enclosing class scope to resolve the receiver against |
| `where_clause`, `constrained_type` | generic/constraint names are outside the working set |
| `module_scoped_identifier`, `qualified_type` | cross-file scope is out of scope |
| `module_path` | a package path binds names this model cannot see |
| `enum_variant` | variants are enum members, not bound in the working set |
| `effectful_type_definition` (a `type_definition` with effect specifiers) | the shared `:=` node can represent a constructor with a parameter scope and archetype fields, and the type/constant walker models neither part of that declaration |
| `local_module_path` with more than one segment | the enclosing module is unresolvable |
| any unrecognised node kind | fail closed rather than guess |

A semantic rule must obtain its graph through `ScopeGraph::reportable()`, which
returns `None` for an incomplete graph. `None` is a documented no-op: the rule
emits nothing — not a diagnostic, not a warning, not an execution error. This is
the whole point of the layer. Emitting "name is unused" from a graph that could
not see a use would instruct a user to delete live code, which is worse than
silence.

### The enforcement point

`reportable()` is not advice a rule author must remember; it is the only
constructor of a `Reportable` value, and every detector query the rule layer runs
is reached through one. The invariant therefore holds by construction:

- `ScopeGraph::reportable()` returns `Option<Reportable<'_>>`, and `Reportable`
  has no other constructor — it is created from a graph that already passed
  `is_complete()`;
- `src/rules.rs` builds the graph once, matches on that `Option`, and only the
  `Some` arm can call `unused()`, `unresolved()` and `shadowing()`;
- the `None` arm records `SemanticStatus { refused_incomplete: true }` on the
  `LintResult`, so the refusal is *visible to a test* instead of being
  indistinguishable from a clean file;
- `rules::tests::a_semantic_rule_cannot_emit_from_an_incomplete_graph_by_construction`
  asserts zero emission plus `refused_incomplete` for an incomplete input and
  `evaluated` for a complete one. Removing the completeness check inside
  `reportable()`, or bypassing it, flips that status and fails the test.

The three queries (`unused`, `unresolved`, `shadowing`) still re-check
`is_complete()` internally as a second, independent guard, so a future caller
that finds a way to call them directly on an incomplete graph gets an empty
result rather than a claim. Neither guard *is* the enforcement point: the type
is.

Because every recorded skip clears `is_complete()`, a grammar shape added in a
future slice cannot silently start producing confident findings: it makes the
file unreportable until the model is taught to classify it.

## The unused-binding query

`unused(parameters)` returns the bindings with zero resolved references, in
declaration order. It re-checks `is_complete()` internally and returns an empty
list for an incomplete graph, so a caller cannot bypass the invariant by
forgetting `reportable()`.

A reference counts whether it reads or writes, so the query proves *no reference
at all*, never "no read": an assigned-but-unread local stays silent. Candidates
are deliberately narrow, because an `unused` claim on a live project is worse
than no rule:

| candidate | why |
|---|---|
| `variable` / `constant` in a function-body scope | the only category that is provably local to the code this graph sees |
| `parameter` of a function with a body, only with `parameters = true` | an unused parameter is usually a callback signature; the switch is opt-in, and a bodyless signature (`signature_only` scope) has nowhere to reference it |

Everything else is excluded by construction: an `exported` binding needs no
intra-file reference, a `moduleImport` may be re-exported or untraceable, a
`for`/`if` binding exists to test or iterate its value, and a `_`-prefixed name
is the conventional "deliberately unused" marker. A file-scope or class-member
binding is reachable from elsewhere, so only a function-body local is reported.

The graph consumers are [V3001](rules/v3001.md), [V3002](rules/v3002.md) and
[V3003](rules/v3003.md). V3002 applies the same whole-graph completeness guard,
then excludes receiver members, extension receiver positions, and a small
documented external-name allowlist; it does not infer a Verse or UEFN API.
V3003 asks the opposite question — which binding a name captured — and stays
narrow for the same reason: only lexical declarations are compared, same-scope
redeclaration is left to Verse's own rules, and type-versus-value shadowing is
left out until the model can separate the namespaces.

## The shadowing query

`shadowing(allow)` returns the bindings whose name also appears in an ancestor
scope, in declaration order, one binding per inner declaration. It re-checks
`is_complete()` internally, mirroring `unused`.

| reported | why |
|---|---|
| a lexical declaration (`variable`, `constant`, `parameter`, `forBinding`) in an inner scope whose name is also declared before it in an ancestor scope | that is a pure scope-chain question, provable without types |
| the nearest such ancestor only | the outer side is not named in the finding, so a second diagnostic for a farther ancestor would describe the same line twice |

| excluded | why |
|---|---|
| a same-scope pair | that is a redeclaration question, governed by Verse's own rules |
| an outer `class`, `struct`, `interface`, `enum`, `function` or `moduleImport` | the model has no namespaces, so a type name and a value name are indistinguishable |
| an ancestor declared after the inner binding | declaration order means it captured nothing |
| a `_`-prefixed inner name, or one in `[lint] shadow-allow` | deliberate convention, not a smell |
| a `for`/`if` binding that rebinds the immediate function's own parameter | idiomatic in Verse iteration |

## The `--dump-scopes` diagnostic surface

`verse-lint --dump-scopes <path>` prints the graph as JSON and exits 0 without
running any rule. Output is versioned (`schemaVersion`), deterministic, and
contains scopes (kind, parent), bindings (name, kind, scope, byte range,
mutable, exported), references (name, byte range, scope, resolved binding index
or null), the skipped-kind counts with `isComplete`, plus a `summary` section
that is the same coverage summary `--semantic-coverage` prints. See [CLI](cli.md).

**`--dump-scopes` is an unstable diagnostic surface for rule authors, not a
stable public contract.** Its shape may change without notice and without a
schema-version bump in a release note. Do not build tooling against it.

The path changes no guard. It reads each source under the same byte and total
limits as a lint run, requires the same `Document` coverage validation, and
fails closed — exit 2, no graph — on inputs the linter already refuses to
inspect. A refused file never contributes a partial entry that could look
complete.

## Coverage: how much the model actually saw

A clean result from a model that only half-understood the project is the failure
this tool must not produce. `--semantic-coverage` exists to make that
measurable: it prints the run's coverage and exits 0 without running a rule.

```text
verse-lint Content --semantic-coverage
verse-lint - --semantic-coverage < Content/device.verse
```

The document is stable and versioned (`docs/coverage.schema.json`, version 1):
`summary` plus the per-file `files` entries it was built from. Both are
aggregated by one function, so the total and the parts cannot disagree.

| summary field | meaning |
|---|---|
| `sourcesAnalyzed` | sources that passed every coverage guard and were walked |
| `completeSources` / `incompleteSources` | how many of those had `isComplete: true` / `false` |
| `skippedKinds` | unsupported CST kinds across the run, by count |
| `bindingsByKind` | bindings by kind (`variable`, `constant`, `parameter`, …) |
| `referencesByKind` | references by kind: `local`, `member` (`self.Field`), `extensionReceiver` |
| `resolvedReferences` / `unresolvedReferences` | reference resolution across the run; the two always sum to the `referencesByKind` total |

Each `files[]` entry carries the same fields for one source, plus its `path` and
`isComplete`. Counts are plain integers keyed by name, never arrays of unstable
indices, and the object is built only from `BTreeMap`s and ordered `Vec`s, so the
same input always produces the same bytes.

**Low coverage is information, not an error.** The exit code stays 0 for a
successful coverage report, because a number a CI reporting step reads is useless
if a low value fails the job. Coverage counts describe the *tool's* coverage of
the input — never the code's quality, and never a score to display as one.

`--require-complete-semantics` is the opt-in switch that changes the exit
contract: with it, any source whose graph is `isComplete: false` becomes an
execution error and the run exits 2, so a strict project can refuse to accept a
clean result from an incomplete model. It is **off by default** and is the strict
mode, not the normal one:

```text
verse-lint Content --require-complete-semantics
verse-lint Content --semantic-coverage --require-complete-semantics
verse-lint Content --select V3001 --require-complete-semantics
```

Without the flag the same sources still produce no semantic findings and exit 0.
With it the message names the file and the unsupported kinds, for example
`semantic model is incomplete (--require-complete-semantics); unsupported constructs: field_initializer (1)`,
so a reader can see what to model or exclude rather than only that something
failed. The flag refuses `--fix` and `--show-config` for the ordinary reason:
neither is a strict inspection run. Enabling it for an existing project will turn
every currently unsupported construct into a build failure, which is why it is
not the default.

A control-flow model would answer a different question — which statement
runs — and the scope graph cannot answer it. V3004 `unreachable-code` stays
unbuilt until the bounded [control-flow plan](control-flow-plan.md) is accepted:
that plan records which block and terminator shapes the pinned snapshot
proves, which it refuses (and would need an owner-approved snapshot expansion
to reach), and the decisions that are the owner's to make. The invariant does not
change for it: a rule may report only from a model it can prove complete.

## Non-goals

- No type inference, effect inference, or cross-file resolution.
- No further semantic rule in this layer without a written plan. V3001, V3002 and
  V3003 are the whole implemented layer; V3004 `unreachable-code` — the
  placeholder the vault design lists — may be built only from the bounded
  [control-flow plan](control-flow-plan.md), and any further consumer must use
  `reportable()` and preserve the no-finding behavior for incomplete graphs.
- No replacement of the lossless lexer or of strict coverage validation with
  tree-sitter error recovery.
- Coverage counts describe the *tool's* coverage. They are not a code-quality
  score and must not be presented as one. The semantic rules are opt-in and
  suppress their findings by design on an incomplete model, so an "all clean"
  semantic result never means the project was fully modelled — check
  `--semantic-coverage` for that.

## References

- [Parser design](parser-design.md)
- [Syntax snapshot](syntax-snapshot.md)
- [Control-flow plan for V3004](control-flow-plan.md)
- [CLI, configuration and JSON](cli.md)
