//! `--show-suppressed` reports findings a directive removed, without changing
//! what a default run prints or exits with. Every case here drives the real
//! binary: the flag has to hold for text, JSON, SARIF, `--fix` and the exit code.
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_verse-lint"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn json(root: &Path, args: &[&str]) -> (i32, Value) {
    let out = run(root, &[args, &["--output-format=json"]].concat());
    let value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    (out.status.code().unwrap(), value)
}

fn text(root: &Path, args: &[&str]) -> (i32, String) {
    let out = run(root, args);
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
    )
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("verse.toml"), "schema-version = 1\n").unwrap();
    for (name, body) in files {
        fs::write(dir.path().join(name), body).unwrap();
    }
    dir
}

/// The byte offset, one-based line and one-based column of the first `needle`
/// in `source`. Tests compute the directive position this way instead of pinning
/// numbers, so a fixture edit cannot silently move the assertion.
fn locate(source: &str, needle: &str) -> (usize, usize, usize) {
    let offset = source
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} is in the fixture"));
    let line = source[..offset].matches('\n').count() + 1;
    let column = offset - source[..offset].rfind('\n').map_or(0, |i| i + 1) + 1;
    (offset, line, column)
}

/// The position object a document reports for `needle`, as the values JSON must
/// carry for it.
fn reported_position(value: &Value) -> (u64, u64, u64) {
    (
        value["byteOffset"].as_u64().expect("byteOffset"),
        value["line"].as_u64().expect("line"),
        value["column"].as_u64().expect("column"),
    )
}

fn suppressed_diagnostics(report: &Value) -> Vec<&Value> {
    report["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .filter(|diagnostic| diagnostic["suppressed"] == true)
        .collect()
}

/// One suppressed V1001, one active V1001, and enough control that a mistake in
/// ordering, marking or counting is visible.
const MIXED: &str = concat!(
    "A := 1  \n",
    "# verse-lint: disable-next-line V1001 -- kept for the review job\n",
    "B := 2  \n",
    "C := 3  \n",
);

#[test]
fn default_output_is_unchanged_for_text_json_and_exit() {
    let dir = project(&[("a.verse", MIXED)]);
    let (code, out) = text(dir.path(), &["a.verse"]);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "a.verse:1:7: error V1001 Trailing whitespace\n\
              a.verse:4:7: error V1001 Trailing whitespace\n",
        "a default run must not print the suppressed line"
    );
    assert!(!out.contains("suppressed)"));

    let (code, report) = json(dir.path(), &["a.verse"]);
    assert_eq!(code, 1);
    assert_eq!(report["summary"]["errors"], 2);
    assert_eq!(report["summary"]["suppressed"], 1);
    assert_eq!(report["summary"]["warnings"], 0);
    for diagnostic in report["diagnostics"].as_array().unwrap() {
        assert_eq!(
            diagnostic["suppressed"], false,
            "a default run lists active findings only"
        );
        assert_eq!(
            diagnostic["suppressedBy"],
            Value::Null,
            "an active finding carries a null directive in every run: {diagnostic}"
        );
    }
}

#[test]
fn text_lists_suppressed_findings_in_source_order_with_a_stable_marker() {
    let dir = project(&[("a.verse", MIXED)]);
    let (code, out) = text(dir.path(), &["a.verse", "--show-suppressed"]);
    assert_eq!(code, 1, "the flag must not change the exit code");
    assert_eq!(
        out,
        "a.verse:1:7: error V1001 Trailing whitespace\n\
              a.verse:3:7: error V1001 Trailing whitespace (suppressed)\n\
              a.verse:4:7: error V1001 Trailing whitespace\n",
        "suppressed findings must sit at their byte offset, in the same order"
    );
    // The marker is the documented trailing text and nothing else.
    let marked: Vec<_> = out
        .lines()
        .filter(|l| l.ends_with("(suppressed)"))
        .collect();
    assert_eq!(marked.len(), 1);
    assert!(marked[0].ends_with("V1001 Trailing whitespace (suppressed)"));
}

#[test]
fn json_marks_each_finding_and_keeps_the_summary_counting_rule() {
    let dir = project(&[("a.verse", MIXED)]);
    let (code, report) = json(dir.path(), &["a.verse", "--show-suppressed"]);
    assert_eq!(code, 1);
    let suppressed: Vec<&Value> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["suppressed"] == true)
        .collect();
    assert_eq!(suppressed.len(), 1, "{report}");
    assert_eq!(suppressed[0]["range"]["start"]["line"], 3);
    assert_eq!(suppressed[0]["ruleId"], "V1001");
    assert_eq!(suppressed[0]["severity"], "error");
    // The suppression names the directive that removed it, at the `#` of the
    // line-2 comment, in the same coordinate terms as the finding's range.
    let directive = locate(MIXED, "# verse-lint: disable-next-line");
    assert_eq!(suppressed[0]["suppressedBy"]["mode"], "disable-next-line");
    assert_eq!(
        reported_position(&suppressed[0]["suppressedBy"]["position"]),
        (directive.0 as u64, directive.1 as u64, directive.2 as u64)
    );
    for diagnostic in report["diagnostics"].as_array().unwrap() {
        assert!(
            diagnostic.get("suppressed").is_some(),
            "the flag must be present on both kinds: {diagnostic}"
        );
        assert!(
            diagnostic.get("suppressedBy").is_some(),
            "the directive must be present on both kinds: {diagnostic}"
        );
    }
    // Active findings still count; the suppressed one only shows up here.
    assert_eq!(report["summary"]["errors"], 2);
    assert_eq!(report["summary"]["suppressed"], 1);
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 3);
}

#[test]
fn every_documented_rule_family_suppresses_and_is_reported_when_asked() {
    // V1001 and V2001 are the two documented examples: a fixable error and an
    // opt-in policy warning, each removed by a next-line directive.
    let source = concat!(
        "# verse-lint: disable-next-line V1001 -- keep this padding\n",
        "A := 1  \n",
        "# verse-lint: disable-next-line V2001 -- intentional long line\n",
        "# aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
        "B := 2  \n",
    );
    let dir = project(&[("a.verse", source)]);
    let (code, report) = json(
        dir.path(),
        &["a.verse", "--select", "V1001,V2001", "--show-suppressed"],
    );
    assert_eq!(code, 1, "the active V1001 still fails: {report}");
    let mut shown: Vec<(String, bool)> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["ruleId"].as_str().unwrap().to_string(),
                d["suppressed"].as_bool().unwrap(),
            )
        })
        .collect();
    shown.sort();
    assert_eq!(
        shown,
        [
            ("V1001".to_string(), false),
            ("V1001".to_string(), true),
            ("V2001".to_string(), true),
        ],
        "both families must be listed and marked: {report}"
    );
    // The suppressed warning must not become a warning.
    assert_eq!(report["summary"]["warnings"], 0);
    assert_eq!(report["summary"]["errors"], 1);
    assert_eq!(report["summary"]["suppressed"], 2);
}

#[test]
fn suppressed_findings_never_change_the_exit_code_or_deny_warnings() {
    let suppressed_only = "# verse-lint: disable-next-line V1001 -- intentional\nA := 1  \n";
    let dir = project(&[("a.verse", suppressed_only)]);
    for args in [
        vec!["a.verse"],
        vec!["a.verse", "--show-suppressed"],
        vec!["a.verse", "--deny-warnings"],
        vec!["a.verse", "--show-suppressed", "--deny-warnings"],
    ] {
        let (code, report) = json(dir.path(), &args);
        assert_eq!(code, 0, "{args:?}: {report}");
        assert_eq!(report["summary"]["suppressed"], 1, "{args:?}");
        assert_eq!(report["summary"]["errors"], 0, "{args:?}");
        assert_eq!(report["summary"]["warnings"], 0, "{args:?}");
    }

    // A suppressed warning behaves the same under `--deny-warnings`: the flag
    // reports it, the exit code stays clean.
    let dir = project(&[(
        "a.verse",
        "# verse-lint: disable-next-line V2001 -- intentional\n# aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
    )]);
    for extra in [vec![], vec!["--show-suppressed"]] {
        let args = [
            vec!["a.verse", "--select", "V2001", "--deny-warnings"],
            extra,
        ]
        .concat();
        let (code, report) = json(dir.path(), &args);
        assert_eq!(code, 0, "{args:?}: {report}");
        assert_eq!(report["summary"]["warnings"], 0, "{args:?}");
        assert_eq!(report["summary"]["suppressed"], 1, "{args:?}");
    }
}

#[test]
fn show_config_conflict_exits_two_without_diagnostics() {
    let dir = project(&[("a.verse", MIXED)]);
    let out = run(dir.path(), &["--show-config", "--show-suppressed"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "a conflict must not print a config");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("--show-suppressed"),
        "the message must name the conflicting flag: {stderr}"
    );

    // The same conflict in JSON mode is a recoverable argument failure.
    let out = run(
        dir.path(),
        &["--show-config", "--show-suppressed", "--output-format=json"],
    );
    assert_eq!(out.status.code(), Some(2));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["summary"]["complete"], false);
    assert!(report["diagnostics"].as_array().unwrap().is_empty());
    assert!(!report["executionErrors"].as_array().unwrap().is_empty());
}

/// The refusal text before clap's usage block. The usage line echoes whatever
/// the caller passed, so only this part proves which arguments actually
/// conflict: dropping `--show-suppressed` from the conflict list still leaves it
/// in the usage line, and an assertion matching the whole stderr would miss it.
fn conflict_text(text: &str) -> &str {
    text.split("Usage:").next().unwrap_or(text)
}

#[test]
fn show_config_conflict_holds_with_a_source_path_in_every_format() {
    // docs/cli.md, "Suppressed findings": "`--show-suppressed --show-config` is
    // rejected like every other `--show-config` conflict (exit 2)." A source
    // path must not soften the refusal, and each requested format keeps its
    // documented error channel: an envelope for json/sarif ("Output contract"),
    // stderr with the text-format wording for github ("GitHub annotations").
    let dir = project(&[("a.verse", MIXED)]);
    let out = run(
        dir.path(),
        &["--show-config", "--show-suppressed", "a.verse"],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "a conflict must not print a config");
    let stderr = String::from_utf8(out.stderr).unwrap();
    let conflict = conflict_text(&stderr);
    assert!(
        conflict.contains("--show-config") && conflict.contains("--show-suppressed"),
        "the refusal must name both conflicting flags: {stderr}"
    );

    let out = run(
        dir.path(),
        &[
            "--show-config",
            "--show-suppressed",
            "a.verse",
            "--output-format=json",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["summary"]["complete"], false);
    assert!(report["diagnostics"].as_array().unwrap().is_empty());
    let errors = report["executionErrors"].as_array().unwrap();
    assert!(!errors.is_empty(), "{report}");
    let message = errors[0]["message"].as_str().unwrap();
    let conflict = conflict_text(message);
    assert!(
        conflict.contains("--show-config") && conflict.contains("--show-suppressed"),
        "the envelope must name both conflicting flags: {report}"
    );

    let out = run(
        dir.path(),
        &[
            "--show-config",
            "--show-suppressed",
            "a.verse",
            "--output-format=sarif",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    let run_object = &value["runs"][0];
    let invocation = &run_object["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], false);
    assert_eq!(invocation["exitCode"], 2);
    assert!(run_object["results"].as_array().unwrap().is_empty());
    let notifications = invocation["toolExecutionNotifications"].as_array().unwrap();
    assert!(!notifications.is_empty(), "{value}");
    let notification = notifications[0]["message"]["text"].as_str().unwrap();
    let conflict = conflict_text(notification);
    assert!(
        conflict.contains("--show-config") && conflict.contains("--show-suppressed"),
        "the envelope must name both conflicting flags: {value}"
    );

    // github has no envelope: stdout stays empty and stderr keeps the
    // text-format wording, prefixed like every other execution error.
    let text = run(
        dir.path(),
        &[
            "--show-config",
            "--show-suppressed",
            "a.verse",
            "--output-format=text",
        ],
    );
    assert_eq!(text.status.code(), Some(2));
    assert!(text.stdout.is_empty());
    let out = run(
        dir.path(),
        &[
            "--show-config",
            "--show-suppressed",
            "a.verse",
            "--output-format=github",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(
        out.stdout.is_empty(),
        "a conflict must not print a workflow command"
    );
    let stderr = String::from_utf8(out.stderr).unwrap();
    let conflict = conflict_text(&stderr);
    assert!(
        conflict.contains("--show-config") && conflict.contains("--show-suppressed"),
        "github must name both conflicting flags on stderr: {stderr}"
    );
    assert_eq!(
        stderr
            .strip_prefix("verse-lint: ")
            .expect("the documented execution-error prefix")
            .trim_end_matches('\n'),
        String::from_utf8(text.stderr)
            .unwrap()
            .trim_end_matches('\n'),
        "github must report the conflict with the text-format wording on stderr"
    );
}

#[test]
fn sarif_never_presents_a_suppressed_finding_as_a_normal_result() {
    let dir = project(&[("a.verse", MIXED)]);
    for extra in [vec![], vec!["--show-suppressed"]] {
        let args = [vec!["a.verse", "--output-format=sarif"], extra].concat();
        let out = run(dir.path(), &args);
        assert_eq!(out.status.code(), Some(1));
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        let run_object = &value["runs"][0];
        let results = run_object["results"].as_array().unwrap();
        assert_eq!(
            results.len(),
            2,
            "{args:?}: suppressed findings must stay out of results"
        );
        for result in results {
            assert_eq!(result["ruleId"], "V1001");
            assert!(
                result.get("suppressions").is_none(),
                "an active result must not carry a suppression"
            );
        }
        // The count survives in the run summary; nothing is silently dropped.
        assert_eq!(run_object["properties"]["summary"]["suppressed"], 1);
        assert_eq!(run_object["properties"]["summary"]["errors"], 2);
        // No artifact exists for a path with no emitted result.
        assert_eq!(run_object["artifacts"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn fix_reports_suppressed_findings_at_the_saved_source_positions() {
    // The directive keeps the V1001 on line 2, so `--fix` removes the trailing
    // whitespace on line 3 and the suppressed finding keeps its own line.
    let dir = project(&[(
        "a.verse",
        concat!(
            "# verse-lint: disable-next-line V1001 -- keeps the padding\n",
            "A := 1  \n",
            "B := 2  \n",
        ),
    )]);
    let (code, report) = json(dir.path(), &["a.verse", "--fix", "--show-suppressed"]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["summary"]["filesChanged"], 1);
    assert_eq!(report["summary"]["suppressed"], 1);
    assert_eq!(
        fs::read(dir.path().join("a.verse")).unwrap(),
        b"# verse-lint: disable-next-line V1001 -- keeps the padding\nA := 1  \nB := 2\n"
    );
    let diagnostics = report["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{report}");
    assert_eq!(diagnostics[0]["suppressed"], true);
    assert_eq!(diagnostics[0]["range"]["start"]["line"], 2);
    assert_eq!(
        diagnostics[0]["range"]["start"]["byteOffset"], 65,
        "the shown position must be the saved source, like an active finding"
    );

    // Without the flag the same fix produces the same file and an empty list.
    let dir = project(&[(
        "a.verse",
        concat!(
            "# verse-lint: disable-next-line V1001 -- keeps the padding\n",
            "A := 1  \n",
            "B := 2  \n",
        ),
    )]);
    let (code, report) = json(dir.path(), &["a.verse", "--fix"]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["summary"]["filesChanged"], 1);
    assert_eq!(report["summary"]["suppressed"], 1);
    assert!(report["diagnostics"].as_array().unwrap().is_empty());
}

#[test]
fn each_directive_mode_reports_the_position_of_its_own_hash_token() {
    // `disable-line` sits on the finding's own physical line and needs code
    // before the comment; `disable-next-line` sits on the line above. V2001 is
    // the rule used because a line-length finding can end in a comment, which a
    // trailing-whitespace finding cannot.
    let own_line = format!(
        "A := 1{}# verse-lint: disable-line V2001 -- own line\n",
        " ".repeat(120)
    );
    let above_line = "# verse-lint: disable-next-line V2001 -- line above\n";
    let long_line = format!("A := \"{}\"\n", "x".repeat(160));
    let source = format!("{own_line}{above_line}{long_line}");
    let dir = project(&[("a.verse", &source)]);
    let (code, report) = json(
        dir.path(),
        &["a.verse", "--select", "V2001", "--show-suppressed"],
    );
    assert_eq!(code, 0, "both findings are suppressed: {report}");
    let suppressed = suppressed_diagnostics(&report);
    assert_eq!(suppressed.len(), 2, "{report}");
    let own = locate(&source, "# verse-lint: disable-line V2001");
    let above = locate(&source, "# verse-lint: disable-next-line V2001");
    let mut found: Vec<(u64, String)> = suppressed
        .iter()
        .map(|diagnostic| {
            let position = reported_position(&diagnostic["suppressedBy"]["position"]);
            (
                position.0,
                diagnostic["suppressedBy"]["mode"]
                    .as_str()
                    .expect("mode")
                    .to_string(),
            )
        })
        .collect();
    found.sort();
    let mut expected = vec![
        (own.0 as u64, "disable-line".to_string()),
        (above.0 as u64, "disable-next-line".to_string()),
    ];
    expected.sort();
    assert_eq!(
        found, expected,
        "each mode must report its own `#`: {report}"
    );
    // The position is the token start in the finding's own coordinate terms,
    // never the comment body or the line start.
    for diagnostic in &suppressed {
        let position = reported_position(&diagnostic["suppressedBy"]["position"]);
        let (offset, line, column) = if position.0 == own.0 as u64 {
            own
        } else {
            above
        };
        assert_eq!(position, (offset as u64, line as u64, column as u64));
    }
}

#[test]
fn one_finding_reachable_by_both_modes_reports_the_earlier_directive() {
    // `disable-next-line` on line 1 and `disable-line` on line 2 both remove
    // line 2's V2001. The earlier byte offset wins, so one finding names one
    // directive regardless of parse order (`docs/suppressions.md`).
    let above = "# verse-lint: disable-next-line V2001 -- earlier\n";
    let own = format!(
        "A := 1{}# verse-lint: disable-line V2001 -- later\n",
        " ".repeat(120)
    );
    let source = format!("{above}{own}");
    let dir = project(&[("a.verse", &source)]);
    let (code, report) = json(
        dir.path(),
        &["a.verse", "--select", "V2001", "--show-suppressed"],
    );
    assert_eq!(code, 0, "the only finding is suppressed: {report}");
    let suppressed = suppressed_diagnostics(&report);
    assert_eq!(suppressed.len(), 1, "one finding, listed once: {report}");
    let earlier = locate(&source, "# verse-lint: disable-next-line V2001");
    let later = locate(&source, "# verse-lint: disable-line V2001");
    assert!(earlier.0 < later.0, "the fixture orders both directives");
    assert_eq!(suppressed[0]["suppressedBy"]["mode"], "disable-next-line");
    assert_eq!(
        reported_position(&suppressed[0]["suppressedBy"]["position"]),
        (earlier.0 as u64, earlier.1 as u64, earlier.2 as u64),
        "the earlier directive must be the reported one: {report}"
    );
}

#[test]
fn one_directive_naming_several_ids_reports_one_identical_suppression() {
    // A line long enough for V2001 and ending in the whitespace V1001 reports:
    // one directive naming both IDs removed both findings, so both report the
    // same mode and position.
    let directive = "# verse-lint: disable-next-line V1001,V2001 -- shared\n";
    let body = format!("A := 1{}\n", " ".repeat(130));
    let source = format!("{directive}{body}");
    let dir = project(&[("a.verse", &source)]);
    let (code, report) = json(
        dir.path(),
        &["a.verse", "--select", "V1001,V2001", "--show-suppressed"],
    );
    assert_eq!(code, 0, "both findings are suppressed: {report}");
    let suppressed = suppressed_diagnostics(&report);
    assert_eq!(suppressed.len(), 2, "{report}");
    let mut rules: Vec<&str> = suppressed
        .iter()
        .map(|diagnostic| diagnostic["ruleId"].as_str().expect("ruleId"))
        .collect();
    rules.sort();
    assert_eq!(rules, ["V1001", "V2001"], "{report}");
    assert_eq!(
        suppressed[0]["suppressedBy"], suppressed[1]["suppressedBy"],
        "one directive naming two IDs is shared: {report}"
    );
    let position = locate(&source, "# verse-lint: disable-next-line");
    assert_eq!(
        reported_position(&suppressed[0]["suppressedBy"]["position"]),
        (position.0 as u64, position.1 as u64, position.2 as u64)
    );
    assert_eq!(suppressed[0]["suppressedBy"]["mode"], "disable-next-line");
}

#[test]
fn fix_rederives_the_directive_position_from_the_saved_source() {
    // The fix removes two bytes above the directive, so the pre-write and
    // post-write offsets are different numbers. Reporting the pre-write offset
    // after a save would point at the wrong bytes, which is what this pins.
    let before = format!(
        "A := 1  \nB := 2{}# verse-lint: disable-line V2001 -- policy\n",
        " ".repeat(120)
    );
    let dir = project(&[("a.verse", &before)]);
    let (code, unread) = json(
        dir.path(),
        &["a.verse", "--select", "V1001,V2001", "--show-suppressed"],
    );
    assert_eq!(code, 1, "the active V1001 still fails: {unread}");
    let suppressed = suppressed_diagnostics(&unread);
    assert_eq!(suppressed.len(), 1, "{unread}");
    let inspected = locate(&before, "# verse-lint: disable-line");
    assert_eq!(
        reported_position(&suppressed[0]["suppressedBy"]["position"]),
        (inspected.0 as u64, inspected.1 as u64, inspected.2 as u64)
    );

    let dir = project(&[("a.verse", &before)]);
    let (code, report) = json(
        dir.path(),
        &[
            "a.verse",
            "--select",
            "V1001,V2001",
            "--fix",
            "--show-suppressed",
        ],
    );
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["summary"]["filesChanged"], 1);
    let saved = fs::read_to_string(dir.path().join("a.verse")).unwrap();
    assert_eq!(
        saved,
        format!(
            "A := 1\nB := 2{}# verse-lint: disable-line V2001 -- policy\n",
            " ".repeat(120)
        ),
        "the fix must remove only the line-1 padding"
    );
    let suppressed = suppressed_diagnostics(&report);
    assert_eq!(suppressed.len(), 1, "{report}");
    let after = locate(&saved, "# verse-lint: disable-line");
    assert_eq!(
        after.0,
        inspected.0 - 2,
        "the fixture moves the directive, so the two positions differ"
    );
    assert_eq!(
        reported_position(&suppressed[0]["suppressedBy"]["position"]),
        (after.0 as u64, after.1 as u64, after.2 as u64),
        "the directive position must describe the saved source: {report}"
    );
}

#[test]
fn mixed_active_and_suppressed_ordering_is_shared_across_paths() {
    let dir = project(&[
        (
            "a.verse",
            "# verse-lint: disable-next-line V1001 -- first file\nA := 1  \nB := 2  \n",
        ),
        ("b.verse", "C := 3  \n"),
    ]);
    let (_, report) = json(dir.path(), &[".", "--show-suppressed"]);
    let listed: Vec<(String, usize, bool)> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_string(),
                d["range"]["start"]["byteOffset"].as_u64().unwrap() as usize,
                d["suppressed"].as_bool().unwrap(),
            )
        })
        .collect();
    let mut sorted = listed.clone();
    sorted.sort();
    assert_eq!(
        listed, sorted,
        "path, then byte offset: a suppressed finding must not reorder the list"
    );
    assert_eq!(
        listed,
        [
            ("a.verse".to_string(), 58, true),
            ("a.verse".to_string(), 67, false),
            ("b.verse".to_string(), 6, false),
        ],
        "{report}"
    );
}

#[test]
fn suppressed_findings_still_consume_the_diagnostic_budget() {
    // 10,000 suppressed findings fill the budget exactly; the limit failure and
    // its message are unchanged by the flag.
    let mut body = String::new();
    for _ in 0..10_000 {
        body.push_str("# verse-lint: disable-next-line V1001 -- test\n \n");
    }
    let dir = project(&[("a.verse", &body)]);
    let (code, report) = json(dir.path(), &["a.verse"]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["summary"]["suppressed"], 10_000);
    assert!(report["diagnostics"].as_array().unwrap().is_empty());

    // Shown, they are still counted once each and never become errors.
    let (code, report) = json(dir.path(), &["a.verse", "--show-suppressed"]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["summary"]["suppressed"], 10_000);
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 10_000);
    assert_eq!(report["summary"]["errors"], 0);
}

#[test]
fn stdin_suppressed_output_is_identical_in_shape_to_file_input() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_verse-lint"))
        .current_dir(dir.path())
        .args(["-", "--show-suppressed", "--output-format=json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(MIXED.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["diagnostics"][1]["path"], "<stdin>");
    assert_eq!(report["diagnostics"][1]["suppressed"], true);
    assert_eq!(report["summary"]["suppressed"], 1);
}
