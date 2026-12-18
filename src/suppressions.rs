use crate::{
    lex::{Kind, Token},
    rules,
    source::{Failure, Source},
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// The two modes `parse` accepts. The serialized spelling is the documented
/// `suppressedBy.mode` value, so the token a user wrote and the value a JSON
/// consumer reads cannot drift apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    DisableLine,
    DisableNextLine,
}

/// One directive that removes a finding: its mode and the byte offset of the
/// directive comment's `#` token start, which is what `suppressedBy` reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Directive {
    pub mode: Mode,
    pub offset: usize,
}

#[derive(Default)]
pub struct Suppressions {
    /// Target line, then rule ID, then the directive that removes that finding.
    /// A target line and ID can be reached by two directives at once
    /// (`disable-next-line` from the line above and `disable-line` on the
    /// finding's own line), so the earliest byte offset is kept. Keeping it here
    /// rather than deriving it later is what makes one finding report one
    /// directive regardless of parse order; `docs/suppressions.md` states the
    /// rule.
    lines: BTreeMap<usize, BTreeMap<String, Directive>>,
    pub directive_offsets: BTreeSet<usize>,
}

impl Suppressions {
    pub fn parse(source: &Source, tokens: &[Token]) -> Result<Self, Failure> {
        let mut result = Self::default();
        for (index, token) in tokens.iter().enumerate() {
            if token.kind != Kind::LineComment {
                continue;
            }
            let text = token.text(source)[1..].trim_start();
            if !text.starts_with("verse-lint:") {
                continue;
            }
            let invalid = |message| Failure::new(token.range.start, message);
            let body = text
                .strip_prefix("verse-lint:")
                .ok_or_else(|| invalid("invalid verse-lint directive prefix"))?
                .trim();
            let (command, reason) = body
                .split_once("--")
                .ok_or_else(|| invalid("suppression requires '-- reason'"))?;
            if !command.ends_with(char::is_whitespace)
                || !reason.starts_with(char::is_whitespace)
                || reason.trim().is_empty()
            {
                return Err(invalid(
                    "suppression requires a nonempty reason separated by ' -- '",
                ));
            }
            let (mode, ids) = command
                .trim()
                .split_once(char::is_whitespace)
                .ok_or_else(|| invalid("suppression requires mode and complete rule IDs"))?;
            let (line, _) = source.position(token.range.start);
            let (mode, target) = match mode {
                "disable-next-line" => (Mode::DisableNextLine, line + 1),
                "disable-line" => {
                    let start = source.line_start(token.range.start);
                    let has_code = tokens[..index]
                        .iter()
                        .rev()
                        .take_while(|t| t.range.end > start)
                        .any(|t| !t.kind.is_trivia() && !t.kind.is_comment());
                    if !has_code {
                        return Err(invalid(
                            "disable-line requires preceding code on the same physical line",
                        ));
                    }
                    (Mode::DisableLine, line)
                }
                _ => {
                    return Err(invalid(
                        "unsupported suppression mode; use disable-line or disable-next-line",
                    ));
                }
            };
            for id in ids.trim().split(',').map(str::trim) {
                if !rules::REGISTRY.iter().any(|r| r.id == id) {
                    return Err(invalid("suppression contains an unknown or empty rule ID"));
                }
                if id == rules::V1002 || id == rules::V1005 {
                    return Err(invalid(&format!(
                        "file-level {id} cannot be suppressed by a line directive; use config ignore"
                    )));
                }
                let directive = Directive {
                    mode,
                    offset: token.range.start,
                };
                // The earlier directive wins so two directives that reach one
                // finding report the same one to every finder. One directive
                // naming several IDs inserts the same value for each, so they
                // report one identical `mode` and `position` too.
                result
                    .lines
                    .entry(target)
                    .or_default()
                    .entry(id.into())
                    .and_modify(|existing| {
                        if directive.offset < existing.offset {
                            *existing = directive;
                        }
                    })
                    .or_insert(directive);
            }
            result.directive_offsets.insert(token.range.start);
        }
        Ok(result)
    }

    /// The directive that removes a finding of `id` on `line`, if any. Returning
    /// the directive instead of a bare `true` is what keeps its identity
    /// available at the one place that marks a finding.
    pub fn directive(&self, line: usize, id: &str) -> Option<&Directive> {
        self.lines.get(&line)?.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Document;

    fn parse(text: &str) -> Suppressions {
        let source = Source::from_bytes(text.as_bytes()).expect("valid UTF-8 source");
        let document = Document::parse(&source).expect("parseable source");
        Suppressions::parse(&source, &document.tokens).expect("valid directives")
    }

    #[test]
    fn two_directives_reaching_one_finding_report_the_earlier_one() {
        // `disable-next-line` on line 1 and `disable-line` on line 2 both target
        // line 2's V1001. The earlier byte offset wins, so every finder of this
        // finding names the same directive.
        let text = concat!(
            "# verse-lint: disable-next-line V1001 -- earlier\n",
            "A := 1  # verse-lint: disable-line V1001 -- later\n",
        );
        let suppressions = parse(text);
        let directive = suppressions.directive(2, rules::V1001).expect("suppressed");
        assert_eq!(directive.mode, Mode::DisableNextLine);
        assert_eq!(directive.offset, 0, "the `#` of the earlier directive");
        // Both directives stay recorded as directive lines, so neither becomes
        // a `TODO` finding.
        assert_eq!(suppressions.directive_offsets.len(), 2);
    }

    #[test]
    fn one_directive_naming_several_ids_reports_the_same_suppression_to_each() {
        let text = "A := 1  # verse-lint: disable-line V1001,V2001 -- shared\n";
        let suppressions = parse(text);
        let first = suppressions.directive(1, rules::V1001).expect("suppressed");
        let second = suppressions.directive(1, rules::V2001).expect("suppressed");
        assert_eq!(first, second);
        assert_eq!(first.mode, Mode::DisableLine);
        assert_eq!(first.offset, 8, "the `#` token start of the one directive");
    }

    #[test]
    fn a_line_without_a_directive_reports_none() {
        let text = "A := 1\n# verse-lint: disable-next-line V1001 -- next only\nB := 2  \n";
        let suppressions = parse(text);
        assert!(suppressions.directive(1, rules::V1001).is_none());
        let directive = suppressions.directive(3, rules::V1001).expect("suppressed");
        assert_eq!(directive.mode, Mode::DisableNextLine);
        assert_eq!(directive.offset, 7);
    }
}
