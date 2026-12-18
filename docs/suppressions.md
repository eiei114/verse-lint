# Narrow line suppression

Only lexer-confirmed line comments whose content (after `#` and leading
whitespace) begins exactly `verse-lint:` are directives. Strings and block
comments never are. An ordinary comment mentioning `verse-lint` without the
colon prefix is not a directive.

```text
# verse-lint: disable-next-line V2001,V2002 -- intentional test data
Print("long text") # verse-lint: disable-line V2001 -- protocol constant
```

`disable-line` requires code before the comment on that same physical line.
`disable-next-line` targets exactly the next physical line, even if it is blank
or another comment. IDs are comma-separated complete IDs with optional
surrounding whitespace. Duplicate IDs collapse. A nonempty reason is mandatory;
`--` must be separated from both IDs and reason by whitespace.

Unknown/empty IDs, missing reasons, unsupported modes and V1002 line suppression
are execution failures, even if the referenced rule was not selected. V1002 and
V1005 are file-level: use config ignore. No all-rules, file-wide or
disable/enable regions.
Directives never suppress I/O, encoding, parser or invariant errors. Invalid
directives prevent every file's fix during preflight.

Only diagnostics from selected, non-ignored rules contribute to `suppressed`.
They are removed from ordinary output, but count toward the 10,000-finding
resource bound. `--show-suppressed` lists them again for review: text appends
` (suppressed)` after the message, JSON sets the per-diagnostic `suppressed`
boolean and also `suppressedBy`, and SARIF keeps them out of `results`. They
never affect the exit code.

`suppressedBy` names the directive that removed the finding, so a reviewer
jumps straight to it instead of re-reading the file:

```json
"suppressedBy": {
  "mode": "disable-line",
  "position": { "byteOffset": 120, "line": 4, "column": 18 }
}
```

`position` is the directive comment's `#` token start, in the same half-open
byte-offset and one-based line/Unicode-scalar column terms the diagnostic
`range` uses. `mode` is exactly `disable-line` or `disable-next-line`, the two
modes above. The field is `null` on every active finding and is set wherever
`suppressed` is set, so the two can never disagree; `--fix` re-derives both from
the **saved** source, which is the document a shown suppressed finding's own
position refers to.

Two directives can remove one finding at once: `disable-next-line` on the line
above and `disable-line` on the finding's own line. `suppressedBy` reports the
**earlier** directive, the smaller byte offset, so one finding names one
directive. A single directive naming several IDs (`V1001,V2001`) is shared: each
finding it removed reports the same `mode` and `position`.

There is no unused-directive cleanup and no automatic deletion of stale
suppressions; deciding that a directive is obsolete stays a human edit.
