//! Pure edit planning: no filesystem effects and no formatter layout pass.
use crate::{
    rules::{self, LintResult},
    source::{Failure, Source},
    syntax::Document,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, ops::Range};

#[derive(Clone, Debug)]
struct Edit {
    range: Range<usize>,
    expected: String,
    replacement: String,
    source_hash: [u8; 32],
}

pub struct Plan {
    pub original: LintResult,
    pub output: String,
    pub after: LintResult,
}

fn edits(source: &Source, lint: &LintResult) -> Result<Vec<Edit>, Failure> {
    let hash = Sha256::digest(source.text().as_bytes()).into();
    let mut edits = Vec::new();
    for diagnostic in &lint.diagnostics {
        if !diagnostic.fixable {
            continue;
        }
        let range = diagnostic.range.start.byte_offset..diagnostic.range.end.byte_offset;
        let expected = source
            .text()
            .get(range.clone())
            .ok_or_else(|| Failure::new(range.start, "invalid fix range"))?;
        let replacement = match diagnostic.rule_id {
            rules::V1001
                if !expected.is_empty() && expected.bytes().all(|b| matches!(b, b' ' | b'\t')) =>
            {
                ""
            }
            rules::V1002 if range.is_empty() && range.start == source.text().len() => {
                source.newline()
            }
            // V1005's range is the excess tail *after* the terminator that ends
            // the last content line, so deleting it leaves exactly that one
            // terminator, byte-identical, in the style the file already used.
            rules::V1005 if range.end == source.text().len() && only_terminators(expected) => "",
            _ => return Err(Failure::new(range.start, "unsafe or unknown edit refused")),
        };
        edits.push(Edit {
            range,
            expected: expected.into(),
            replacement: replacement.into(),
            source_hash: hash,
        });
    }
    Ok(edits)
}

/// True when `tail` is one or more complete LF/CRLF terminators and nothing else.
///
/// `rules::excess_final_blank_lines` only ever reports such a run, but the edit
/// is a byte deletion, so the shape is checked again here: a V1005 range that
/// holds anything else — a space, a comment byte, a bare CR — is refused instead
/// of deleted.
fn only_terminators(tail: &str) -> bool {
    let bytes = tail.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' => index += 1,
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => index += 2,
            _ => return false,
        }
    }
    !tail.is_empty()
}

fn apply(source: &Source, mut edits: Vec<Edit>) -> Result<String, Failure> {
    let hash: [u8; 32] = Sha256::digest(source.text().as_bytes()).into();
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    for (index, edit) in edits.iter().enumerate() {
        if edit.source_hash != hash
            || source.text().get(edit.range.clone()) != Some(edit.expected.as_str())
        {
            return Err(Failure::new(
                edit.range.start,
                "fix source hash/span changed",
            ));
        }
        if index > 0 {
            let previous = &edits[index - 1];
            if previous.range.end > edit.range.start || previous.range.start == edit.range.start {
                return Err(Failure::new(
                    edit.range.start,
                    "overlapping or same-position fixes refused",
                ));
            }
        }
    }
    let mut result = source.text().to_owned();
    for edit in edits.into_iter().rev() {
        result.replace_range(edit.range, &edit.replacement);
    }
    Ok(result)
}

/// How many planning passes one file may take before the run refuses it.
///
/// A single pass is not always a fixed point: V1001 deletes the whitespace of a
/// whitespace-only line, and when that line is the file's last one the deletion
/// leaves exactly the empty line V1005 reports. Planning again over the
/// candidate converges those two inside one run instead of refusing the file, and
/// the bound keeps a pair of rules that undo each other a refusal rather than a
/// loop. Every pass revalidates its candidate against the *original* document and
/// must reach one with no further safe edit, so the extra pass weakens no guard.
const MAX_FIX_PASSES: usize = 4;

pub fn plan(
    source: &Source,
    path: &str,
    active: &BTreeSet<String>,
    severities: &rules::SeverityOverrides,
    options: rules::Options,
    budget: usize,
) -> Result<Plan, Failure> {
    let original = rules::lint(source, path, active, severities, options.clone(), budget)?;
    let mut output = apply(source, edits(source, &original)?)?;
    if output == source.text() {
        return Ok(Plan {
            after: original.clone(),
            original,
            output,
        });
    }
    let before = Document::parse(source)?;
    for _ in 0..MAX_FIX_PASSES {
        let candidate = Source::from_bytes(output.as_bytes())?;
        let after = Document::parse(&candidate)?;
        if !before.equivalent(source, &after, &candidate) {
            return Err(Failure::new(
                0,
                "fix failed token/structure/protected-span preservation",
            ));
        }
        let result = rules::lint(
            &candidate,
            path,
            active,
            severities,
            options.clone(),
            budget,
        )?;
        let next = apply(&candidate, edits(&candidate, &result)?)?;
        if next == candidate.text() {
            return Ok(Plan {
                original,
                output,
                after: result,
            });
        }
        output = next;
    }
    Err(Failure::new(
        0,
        format!("safe fixes did not converge in {MAX_FIX_PASSES} passes"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The candidate bytes one planned run produces.
    ///
    /// Planning is pure, so these cases need no filesystem and no write adapter:
    /// they assert the exact bytes a `--fix` would commit.
    fn planned(bytes: &[u8], ids: &[&str]) -> String {
        let active = ids.iter().map(|id| (*id).to_string()).collect();
        planned_with(bytes, &active)
    }

    fn planned_with(bytes: &[u8], active: &BTreeSet<String>) -> String {
        let source = Source::from_bytes(bytes).expect("source");
        plan(
            &source,
            "a.verse",
            active,
            &rules::SeverityOverrides::new(),
            rules::Options::default(),
            rules::MAX_DIAGNOSTICS,
        )
        .unwrap_or_else(|e| panic!("{bytes:?}: {e}"))
        .output
    }

    #[test]
    fn rejects_overlap_duplicate_insertions_hash_and_expected_span_mismatch() {
        let source = Source::from_bytes(b"A := 1  ").unwrap();
        let result = rules::lint(
            &source,
            "a",
            &rules::Settings::default().active().unwrap(),
            &rules::SeverityOverrides::new(),
            rules::Options::default(),
            100,
        )
        .unwrap();
        let edits = edits(&source, &result).unwrap();
        assert_eq!(apply(&source, edits.clone()).unwrap(), "A := 1\n");
        let mut duplicate = edits.clone();
        duplicate.push(edits[1].clone());
        assert!(apply(&source, duplicate).is_err());
        let mut overlap = edits.clone();
        overlap[1].range = 7..8;
        overlap[1].expected = " ".into();
        assert!(apply(&source, overlap).is_err());
        let mut wrong = edits.clone();
        wrong[0].expected = "x".into();
        assert!(apply(&source, wrong).is_err());
        assert!(apply(&Source::from_bytes(b"B := 1  ").unwrap(), edits).is_err());
    }

    /// The V1005 edit deletes the reported tail and nothing else, so the one
    /// terminator that ended the last content line survives byte-identical: the
    /// file keeps its own style, its BOM and every protected byte.
    #[test]
    fn the_excess_tail_fix_keeps_one_terminator_in_the_files_own_style() {
        for (bytes, expected) in [
            // One blank line, and a long tail: both end at exactly one terminator.
            (&b"A := 1\n\n"[..], "A := 1\n"),
            (b"A := 1\n\n\n\n".as_slice(), "A := 1\n"),
            // CRLF keeps CRLF, because the surviving terminator is untouched.
            (b"A := 1\r\n\r\n".as_slice(), "A := 1\r\n"),
            (b"A := 1\r\n\r\n\r\n\r\n".as_slice(), "A := 1\r\n"),
            // A mixed tail loses only its excess: the CRLF that ends the content
            // line stays, and no terminator is rewritten to another style.
            (b"A := 1\r\n\n\n".as_slice(), "A := 1\r\n"),
            // A BOM is trivia before the content and stays where it is.
            (b"\xef\xbb\xbfA := 1\n\n".as_slice(), "\u{feff}A := 1\n"),
            // A final comment line is content, so it anchors the tail after itself.
            (b"A := 1\n# note\n\n".as_slice(), "A := 1\n# note\n"),
            (
                b"f():void =\n    Print(\"x\")\n<# trailer #>\n\n".as_slice(),
                "f():void =\n    Print(\"x\")\n<# trailer #>\n",
            ),
        ] {
            assert_eq!(planned(bytes, &[rules::V1005]), expected, "{bytes:?}");
            // Idempotence: the candidate has no V1005 finding, so a second run
            // plans no edit at all.
            assert_eq!(
                planned(expected.as_bytes(), &[rules::V1005]),
                expected,
                "{bytes:?} second pass"
            );
        }
    }

    /// The tails the rule does not report are the tails the fix does not touch:
    /// a protected span's interior, a whitespace-only trailing line (V1001's
    /// finding) and a file the rule was never selected for.
    #[test]
    fn the_tail_fix_leaves_protected_whitespace_only_and_unselected_files_alone() {
        for bytes in [
            // Blank lines inside a block comment belong to that token.
            &b"f():void =\n    Print(\"x\")\n<# x\n\ny #>\n"[..],
            // A whitespace-only trailing line is V1001's finding, not V1005's.
            b"A := 1\n  \n".as_slice(),
            b"A := 1\n\n  \n".as_slice(),
            // Already clean, and content-free.
            b"A := 1\n".as_slice(),
            b"\n\n".as_slice(),
        ] {
            assert_eq!(
                planned(bytes, &[rules::V1005]),
                String::from_utf8(bytes.to_vec()).unwrap(),
                "{bytes:?} must not change"
            );
        }

        // Severity and selection stay independent of fixability: the default
        // family does not select V1005, so the tail is not a finding and no edit
        // is planned for it.
        assert_eq!(planned(b"A := 1\n\n", &[]), "A := 1\n\n");
        let defaults = rules::Settings::default().active().unwrap();
        assert!(!defaults.contains(rules::V1005));
        assert_eq!(
            planned_with(b"A := 1\n\n", &defaults),
            "A := 1\n\n",
            "the default selection must not fix a tail it never reports"
        );
    }

    /// V1001 emptying a whitespace-only last line creates the empty line V1005
    /// reports, so the two have to reach their fixed point inside one run rather
    /// than refuse the file.
    #[test]
    fn the_whitespace_fix_and_the_tail_fix_converge_in_one_plan() {
        for (bytes, expected) in [
            (&b"A := 1\n  \n"[..], "A := 1\n"),
            (b"A := 1\n\n  \n".as_slice(), "A := 1\n"),
            (b"A := 1\n  \n  \n".as_slice(), "A := 1\n"),
            (b"A := 1  \n\n".as_slice(), "A := 1\n"),
            (b"A := 1\r\n  \r\n".as_slice(), "A := 1\r\n"),
        ] {
            let ids = [rules::V1001, rules::V1005];
            assert_eq!(planned(bytes, &ids), expected, "{bytes:?}");
            assert_eq!(planned(expected.as_bytes(), &ids), expected, "{bytes:?}");
        }
        // V1002 joins the same tail: whitespace, a missing terminator and excess
        // blank lines in one file still converge.
        assert_eq!(
            planned(b"A := 1\n  ", &[rules::V1001, rules::V1002, rules::V1005]),
            "A := 1\n"
        );
    }

    #[test]
    fn a_tail_edit_is_refused_unless_the_range_holds_only_terminators() {
        assert!(only_terminators("\n"));
        assert!(only_terminators("\r\n\r\n"));
        for tail in [
            "",
            " ",
            "\n ",
            " \n",
            "\t\n",
            "\r",
            "\r\r\n",
            "\n# note\n",
            "\n\ny",
        ] {
            assert!(!only_terminators(tail), "{tail:?} is not a blank-line tail");
        }
    }
}
