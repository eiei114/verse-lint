use std::ops::Range;

use serde::Serialize;

use crate::{
    rules::{Rule, Severity},
    source::Source,
    suppressions::{Directive, Mode},
};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub byte_offset: usize,
    pub line: usize,
    pub column: usize,
}

impl Position {
    fn at(source: &Source, byte_offset: usize) -> Self {
        let (line, column) = source.position(byte_offset);
        Self {
            byte_offset,
            line,
            column,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SourceRange {
    pub start: Position,
    pub end: Position,
}

/// The directive that removed a finding, serialized as `suppressedBy`: its mode
/// and the position of its `#` token start, in the same half-open byte-offset
/// and one-based line/Unicode-scalar column terms as the finding's `range`. A
/// reviewer reads the provenance from the field instead of re-reading the file.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuppressedBy {
    pub mode: Mode,
    pub position: Position,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub path: String,
    pub rule_id: &'static str,
    /// Effective severity: the registry default unless `[lint.severity]`
    /// overrides this rule for the current project.
    pub severity: Severity,
    pub message: &'static str,
    pub range: SourceRange,
    pub fixable: bool,
    /// Set when a suppression directive removed this finding from ordinary
    /// output. Present on every diagnostic in JSON so a consumer can filter
    /// without inferring intent from which run produced the object.
    pub suppressed: bool,
    /// The directive that removed this finding, or `None` for an active one.
    /// Present on every diagnostic in JSON like `suppressed` and set in the same
    /// place, so the two can never disagree.
    pub suppressed_by: Option<SuppressedBy>,
}

impl Diagnostic {
    pub fn new(
        path: &str,
        source: &Source,
        range: Range<usize>,
        rule: &Rule,
        severity: Option<Severity>,
    ) -> Self {
        Self {
            path: path.into(),
            rule_id: rule.id,
            severity: severity.unwrap_or(rule.severity),
            message: rule.message,
            range: SourceRange {
                start: Position::at(source, range.start),
                end: Position::at(source, range.end),
            },
            fixable: rule.fixable,
            suppressed: false,
            suppressed_by: None,
        }
    }

    /// Mark this finding as removed by `directive`. `source` must be the document
    /// this diagnostic's `range` describes: a `--fix` run re-lints the saved
    /// source, so a shown suppressed finding and its directive stay in the same
    /// coordinate system. Text, JSON, SARIF and GitHub read this one field and
    /// cannot disagree.
    pub fn suppress(&mut self, source: &Source, directive: &Directive) {
        self.suppressed = true;
        self.suppressed_by = Some(SuppressedBy {
            mode: directive.mode,
            position: Position::at(source, directive.offset),
        });
    }
}
