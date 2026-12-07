//! `--semantic-coverage` and `--require-complete-semantics` CLI contract:
//! versioned summary, no rules, exit 0 for low coverage, and a documented exit-2
//! switch for strict projects.
use serde_json::Value;
use std::{
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

#[path = "support/json_schema.rs"]
mod json_schema;

fn run(dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_verse-lint"));
    command
        .current_dir(dir)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match stdin {
        Some(bytes) => {
            let mut child = command.stdin(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(bytes).unwrap();
            child.wait_with_output().unwrap()
        }
        None => command.output().unwrap(),
    }
}

fn coverage_of(source: &str) -> (i32, Value) {
    let dir = tempfile::tempdir().unwrap();
    let out = run(
        dir.path(),
        &["-", "--semantic-coverage"],
        Some(source.as_bytes()),
    );
    let code = out.status.code().unwrap();
    let value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)));
    (code, value)
}

/// The summary is a stable contract, so it is validated against the pinned
/// document in `docs/coverage.schema.json` rather than only spot-checked.
fn schema() -> json_schema::Schema {
    json_schema::Schema::new(
        include_str!("../docs/coverage.schema.json"),
        "docs/coverage.schema.json",
    )
}

#[test]
fn coverage_prints_only_the_summary_runs_no_rule_and_exits_zero() {
    // The source carries a trailing-whitespace error, a bare TODO, and a
    // missing final newline: a lint run would exit 1. The coverage report must
    // still exit 0 and must not mention a rule or a diagnostic.
    let source = "F(X:int):void =\n\tPrint(\"x\")  \n# TODO later";
    let (code, value) = coverage_of(source);
    assert_eq!(code, 0, "{value}");
    let text = serde_json::to_string(&value).unwrap();
    for absent in ["diagnostics", "ruleId", "V1001", "V2002", "executionErrors"] {
        assert!(
            !text.contains(absent),
            "coverage must not run rules: {absent}"
        );
    }
    assert_eq!(value["schemaVersion"], 1);
    // Only the summary and the per-file numbers it was made of.
    let keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["files", "schemaVersion", "summary"], "{value}");
    assert_eq!(value["files"][0]["path"], "<stdin>");
    assert_eq!(value["files"][0]["isComplete"], true);
    schema().validate(&value).expect("coverage document schema");
}

/// Low coverage is information, never an error: one incomplete source out of two
/// keeps the exit code at 0 and reports the number instead of failing.
#[test]
fn low_coverage_is_information_and_still_exits_zero() {
    let structural = "F():void =\n    P := point{X := 1}\n    Print(P)\n";
    let (code, value) = coverage_of(structural);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["summary"]["sourcesAnalyzed"], 1);
    assert_eq!(value["summary"]["completeSources"], 0);
    assert_eq!(value["summary"]["incompleteSources"], 1);
    assert_eq!(value["summary"]["skippedKinds"]["field_initializer"], 1);
    assert_eq!(value["files"][0]["isComplete"], false);
    schema().validate(&value).expect("coverage document schema");
}

/// A hand-built fixture with answers read off the source by hand: three
/// bindings, three references, two of them resolved. Nothing here is a snapshot.
#[test]
fn summary_counts_a_known_fixture_exactly() {
    let source = "F(X:int):void =\n    Local := X\n    Print(Local)\n";
    let (code, value) = coverage_of(source);
    assert_eq!(code, 0, "{value}");
    let summary = &value["summary"];
    assert_eq!(summary["sourcesAnalyzed"], 1);
    assert_eq!(summary["completeSources"], 1);
    assert_eq!(summary["incompleteSources"], 0);
    // `F` is a function, `X` a parameter, `Local` a constant.
    assert_eq!(summary["bindingsByKind"]["function"], 1);
    assert_eq!(summary["bindingsByKind"]["parameter"], 1);
    assert_eq!(summary["bindingsByKind"]["constant"], 1);
    // `X` resolves, `Local` resolves, `Print` is an external name this model
    // cannot see. All three are ordinary local references.
    assert_eq!(summary["referencesByKind"]["local"], 3);
    assert_eq!(summary["resolvedReferences"], 2);
    assert_eq!(summary["unresolvedReferences"], 1);
    assert_eq!(summary["skippedKinds"], serde_json::json!({}));
    schema().validate(&value).expect("coverage document schema");
}

#[test]
fn coverage_is_deterministic_for_the_same_input() {
    let source = "using { Helpers }\nF(X:int):void =\n    Local := X\n    Print(Local)\n";
    let (_, first) = coverage_of(source);
    let (_, second) = coverage_of(source);
    assert_eq!(first, second);
}

/// `--dump-scopes` keeps the graph and adds the same summary section, computed by
/// the same aggregation, so the two surfaces cannot disagree.
#[test]
fn dump_scopes_includes_the_summary_section() {
    let source = "F(X:int):void =\n    Local := X\n    Print(Local)\n";
    let dir = tempfile::tempdir().unwrap();
    let out = run(dir.path(), &["-", "--dump-scopes"], Some(source.as_bytes()));
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let dumped: Value = serde_json::from_slice(&out.stdout).unwrap();
    let (_, coverage) = coverage_of(source);
    // The graph is still there, unchanged.
    assert!(dumped["files"][0]["scopes"].as_array().unwrap().len() > 1);
    assert!(dumped["files"][0]["bindings"].is_array());
    // The summary is byte-for-byte the same object `--semantic-coverage` prints,
    // because both are built from the same per-file counts.
    assert_eq!(dumped["summary"], coverage["summary"], "{dumped}");
    assert_eq!(dumped["schemaVersion"], 1);
}

/// Strict mode is opt-in and changes only the exit contract: the same run without
/// it exits 0, with it the incomplete source becomes an execution error and exit 2.
#[test]
fn require_complete_semantics_turns_an_incomplete_model_into_exit_two() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("incomplete.verse"),
        "F():void =\n    P := point{X := 1}\n    Print(P)\n",
    )
    .unwrap();
    for args in [
        vec!["incomplete.verse", "--select", "V3001"],
        vec!["incomplete.verse", "--semantic-coverage"],
        vec!["incomplete.verse", "--dump-scopes"],
    ] {
        let relaxed = run(dir.path(), &args, None);
        assert_eq!(relaxed.status.code(), Some(0), "{args:?}: {relaxed:?}");
        let strict = run(
            dir.path(),
            &[&args[..], &["--require-complete-semantics"][..]].concat(),
            None,
        );
        assert_eq!(strict.status.code(), Some(2), "{args:?}: {strict:?}");
        // A strict failure emits no partial document and names the unmodelled kind.
        assert!(strict.stdout.is_empty(), "{args:?} wrote stdout");
        let message = String::from_utf8_lossy(&strict.stderr);
        assert!(message.contains("incomplete.verse"), "{args:?}: {message}");
        assert!(message.contains("field_initializer"), "{args:?}: {message}");
        assert!(
            message.contains("--require-complete-semantics"),
            "{args:?}: {message}"
        );
    }

    // A complete project passes the strict switch untouched, so the refusal above
    // is about incompleteness and not about the flag itself.
    std::fs::write(
        dir.path().join("complete.verse"),
        "F(X:int):void =\n    Print(X)\n",
    )
    .unwrap();
    for args in [
        vec!["complete.verse", "--semantic-coverage"],
        vec!["complete.verse", "--dump-scopes"],
        vec!["complete.verse", "--select", "V3001"],
    ] {
        let strict = run(
            dir.path(),
            &[&args[..], &["--require-complete-semantics"][..]].concat(),
            None,
        );
        assert_eq!(strict.status.code(), Some(0), "{args:?}: {strict:?}");
        assert!(strict.stderr.is_empty(), "{args:?}: {strict:?}");
    }
}

/// The documented conflicts: each surface refuses a write run and a
/// configuration print before any source is read, with a message naming the flag.
#[test]
fn both_flags_refuse_fix_and_show_config_with_exit_two() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.verse"), b"A := 1\n").unwrap();
    for surface in [
        "--semantic-coverage",
        "--dump-scopes",
        "--require-complete-semantics",
    ] {
        for args in [
            // A write run and a configuration print are both refused before any
            // source is read, whichever spelling reaches the surface first.
            vec!["a.verse", surface, "--fix"],
            vec!["a.verse", surface, "--fix", "--diff"],
            vec!["a.verse", surface, "--show-config"],
        ] {
            let out = run(dir.path(), &args, None);
            assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
            assert!(out.stdout.is_empty(), "{args:?} wrote stdout");
            let message = String::from_utf8_lossy(&out.stderr);
            assert!(message.contains(surface), "{args:?}: {message}");
            let refused = if args.contains(&"--show-config") {
                "--show-config"
            } else {
                "--fix"
            };
            assert!(message.contains(refused), "{args:?}: {message}");
        }
    }

    // Both JSON surfaces write a document to stdout, so they cannot run together.
    // `docs/cli.md` documents the conflict in both surface sections; pinned here
    // is today's wording and the fact that no surface wins by being named first.
    // A machine format is refused before this pair is, and names only
    // `--output-format`; that path is the test below.
    for args in [
        vec!["a.verse", "--dump-scopes", "--semantic-coverage"],
        vec!["a.verse", "--semantic-coverage", "--dump-scopes"],
        vec![
            "a.verse",
            "--dump-scopes",
            "--semantic-coverage",
            "--output-format=text",
        ],
    ] {
        let out = run(dir.path(), &args, None);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?} wrote stdout");
        let message = String::from_utf8_lossy(&out.stderr);
        assert!(message.contains("--dump-scopes"), "{args:?}: {message}");
        assert!(
            message.contains("--semantic-coverage"),
            "{args:?}: {message}"
        );
    }
}

/// A machine format keeps being reported through its own envelope: the conflict
/// message must not be swallowed into a scope graph or a coverage summary, and it
/// must name both the surface and `--output-format` so a CI author can see which
/// flag to drop. `github` annotates findings only, so an execution error leaves
/// its stdout empty and the wording reaches stderr, as `docs/cli.md` states.
#[test]
fn machine_formats_report_the_conflict_without_emitting_a_document() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.verse"), b"A := 1\n").unwrap();
    for format in ["json", "sarif", "github"] {
        for surface in ["--semantic-coverage", "--dump-scopes"] {
            let flag = format!("--output-format={format}");
            let args = ["a.verse", surface, flag.as_str()];
            let out = run(dir.path(), &args, None);
            assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
            // The documented wording, naming the surface and the refused flag.
            let expected = format!(
                "{surface} emits its own JSON; drop --output-format \
                 (only the default text setting is accepted)"
            );
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(stderr.trim(), format!("verse-lint: {expected}"), "{args:?}");
            let stdout = String::from_utf8(out.stdout).unwrap();
            match format {
                // A workflow command is only ever a finding, so this format has
                // no envelope to carry the refusal and stdout stays empty.
                "github" => assert!(stdout.is_empty(), "{args:?} wrote stdout"),
                "json" => {
                    let value: Value =
                        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{args:?}: {e}"));
                    assert_eq!(
                        value["executionErrors"][0]["message"].as_str(),
                        Some(expected.as_str()),
                        "{args:?}"
                    );
                    assert_eq!(
                        value["diagnostics"],
                        serde_json::json!([]),
                        "{args:?} reported a finding"
                    );
                    assert_eq!(value["summary"]["complete"], false, "{args:?}");
                }
                _ => {
                    let value: Value =
                        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{args:?}: {e}"));
                    let invocation = &value["runs"][0]["invocations"][0];
                    assert_eq!(invocation["executionSuccessful"], false, "{args:?}");
                    assert_eq!(invocation["exitCode"], 2, "{args:?}");
                    assert_eq!(
                        invocation["toolExecutionNotifications"][0]["message"]["text"].as_str(),
                        Some(expected.as_str()),
                        "{args:?}"
                    );
                    assert_eq!(
                        value["runs"][0]["results"],
                        serde_json::json!([]),
                        "{args:?} reported a finding"
                    );
                }
            }
            // A coverage summary or a scope graph must never appear where the
            // consumer expects the format it asked for.
            for absent in [
                "sourcesAnalyzed",
                "\"scopes\"",
                "\"bindings\"",
                "\"isComplete\"",
            ] {
                assert!(
                    !stdout.contains(absent),
                    "{args:?} emitted a document: {absent}"
                );
            }
        }
    }
}

/// `text` is the default setting both surfaces accept, so naming it explicitly
/// must be the same run: `docs/cli.md` promises this for `--dump-scopes`
/// ("naming `text` explicitly is accepted") and for `--semantic-coverage`
/// ("accepts only the default text setting"). The promise is checked byte for
/// byte instead of assumed, in both spellings clap accepts.
#[test]
fn an_explicit_text_output_format_prints_the_same_document_as_the_default() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("a.verse"),
        "F(X:int):void =\n    Print(X)\n",
    )
    .unwrap();
    for surface in ["--semantic-coverage", "--dump-scopes"] {
        let default = run(dir.path(), &["a.verse", surface], None);
        assert_eq!(default.status.code(), Some(0), "{surface}: {default:?}");
        assert!(default.stderr.is_empty(), "{surface}: {default:?}");
        for args in [
            vec!["a.verse", surface, "--output-format=text"],
            vec!["a.verse", surface, "--output-format", "text"],
        ] {
            let out = run(dir.path(), &args, None);
            assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
            assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
            assert_eq!(
                out.stdout, default.stdout,
                "{args:?} differs from the default spelling"
            );
            // The bytes agree because both runs printed a document, not because
            // both printed nothing.
            let value: Value =
                serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert_eq!(value["schemaVersion"], 1, "{args:?}: {value}");
            assert_eq!(value["files"][0]["path"], "a.verse", "{args:?}: {value}");
            if surface == "--semantic-coverage" {
                schema().validate(&value).expect("coverage document schema");
            } else {
                assert!(
                    value["files"][0]["scopes"].as_array().unwrap().len() > 1,
                    "{args:?}: {value}"
                );
            }
        }
    }
}

/// A file the tool refuses to parse stays an execution error with no JSON
/// document, exactly as `--dump-scopes` already behaves: a partial summary would
/// look like a complete measurement of an incomplete run.
#[test]
fn unparseable_input_fails_closed_with_no_summary() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("markup.verse", "A := <p>text</p>\n"),
        ("unicode.verse", "得点 := 1\n"),
        ("incomplete.verse", "A:int=\n"),
        ("digest.verse", "<#> digest\n    detail\nA := 1\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
        for surface in ["--semantic-coverage", "--dump-scopes"] {
            let out = run(dir.path(), &[name, surface], None);
            assert_eq!(out.status.code(), Some(2), "{name} {surface}: {out:?}");
            assert!(out.stdout.is_empty(), "{name} {surface} printed a document");
            assert!(!out.stderr.is_empty(), "{name} {surface} was silent");
        }
    }
}

#[test]
fn later_source_decode_failure_discards_partial_semantic_dumps() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let good = "a-good.verse";
    let bad = "z-invalid-utf8.verse";
    std::fs::write(root.join("verse.toml"), "").unwrap();
    std::fs::write(root.join(good), "F(X:int):void =\n    Print(X)\n").unwrap();
    std::fs::write(root.join(bad), b"# invalid byte: \xff\n").unwrap();

    for surface in ["--dump-scopes", "--semantic-coverage"] {
        let out = run(root, &[good, surface], None);
        assert_eq!(out.status.code(), Some(0), "{surface}: {out:?}");
        assert!(out.stderr.is_empty(), "{surface}: {out:?}");
        let document: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{surface}: {e}: {out:?}"));
        assert_eq!(document["schemaVersion"], 1, "{surface}: {document}");
        assert_eq!(
            document["summary"]["sourcesAnalyzed"], 1,
            "{surface}: {document}"
        );
        let files = document["files"].as_array().unwrap();
        assert_eq!(files.len(), 1, "{surface}: {document}");
        assert_eq!(files[0]["path"], good, "{surface}: {document}");
        if surface == "--dump-scopes" {
            assert!(files[0]["scopes"].as_array().unwrap().len() > 1);
        } else {
            schema()
                .validate(&document)
                .expect("coverage document schema");
        }

        // Discovery sorts by project-relative label, so the good source has
        // already contributed to the collector when the bad source fails.
        let out = run(root, &[good, bad, surface], None);
        assert_eq!(out.status.code(), Some(2), "{surface}: {out:?}");
        assert!(out.stdout.is_empty(), "{surface} leaked stdout: {out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr
                .lines()
                .any(|line| line.contains(bad) && line.contains("source must be valid UTF-8")),
            "{surface}: {stderr}"
        );
    }
}

/// The coverage path runs no rule, so it validates rule IDs (`validate()`)
/// without requiring a non-empty effective selection (`active()`): an empty
/// `select` list, or an ignore list that subtracts everything, still reports
/// coverage. A mistyped rule ID stays an exit-2 error with no document, and
/// `--show-config` keeps the stricter contract that refuses an empty selection.
#[test]
fn coverage_accepts_an_empty_selection_but_still_rejects_unknown_rule_ids() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.verse"), "F(X:int):void =\n    Print(X)\n").unwrap();
    std::fs::write(root.join("verse.toml"), "[lint]\nselect=[]\n").unwrap();
    // An empty configured selection is accepted: coverage runs no rule.
    let out = run(root, &["a.verse", "--semantic-coverage"], None);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["schemaVersion"], 1);
    assert_eq!(value["files"][0]["path"], "a.verse");
    assert_eq!(value["summary"]["sourcesAnalyzed"], 1);
    schema().validate(&value).expect("coverage document schema");
    // CLI overrides that subtract every selected rule leave the same empty
    // effective selection, and coverage accepts them too.
    let out = run(
        root,
        &["a.verse", "--semantic-coverage", "--select=V", "--ignore=V"],
        None,
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["schemaVersion"], 1);
    schema().validate(&value).expect("coverage document schema");
    // `--show-config` keeps requiring an active selection: the same empty
    // selections are an error there, not a printed configuration.
    for args in [
        vec!["--show-config"],
        vec!["--show-config", "--select=V", "--ignore=V"],
    ] {
        let out = run(root, &args, None);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?} wrote stdout");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("no active lint rules"),
            "{args:?}: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // An unknown rule ID stays an error on the coverage path, whether it comes
    // from a CLI override or from the configuration itself. Since rule-family
    // prefixes, an unknown complete-looking ID is reported as a prefix that
    // matched no rule.
    std::fs::write(root.join("verse.toml"), "").unwrap();
    for args in [
        vec!["a.verse", "--semantic-coverage", "--select=V9999"],
        vec!["a.verse", "--semantic-coverage", "--ignore=V9999"],
    ] {
        let out = run(root, &args, None);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?} printed a summary");
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("\"V9999\" in select/ignore matched no registered rule"),
            "{args:?}: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    std::fs::write(root.join("verse.toml"), "[lint]\nignore=[\"V9999\"]\n").unwrap();
    let out = run(root, &["a.verse", "--semantic-coverage"], None);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        out.stdout.is_empty(),
        "configured unknown ID printed a summary"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("\"V9999\" in select/ignore matched no registered rule"),
        "{out:?}"
    );
    // A known ID is still accepted, so the refusals above are about the
    // unknown ID rather than about the override flags themselves.
    std::fs::write(root.join("verse.toml"), "").unwrap();
    let out = run(
        root,
        &["a.verse", "--semantic-coverage", "--select=V1001"],
        None,
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["schemaVersion"], 1);
    schema().validate(&value).expect("coverage document schema");
}

/// Discovery is shared with a lint run, so the reported file set follows
/// `[files] exclude`, `verse-lint.ignore` and `--no-ignore-file`.
#[test]
fn discovery_matches_a_lint_run_including_the_ignore_file() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("verse.toml"), "").unwrap();
    std::fs::write(root.join("verse-lint.ignore"), "Generated/**\n").unwrap();
    std::fs::create_dir(root.join("Generated")).unwrap();
    std::fs::write(root.join("kept.verse"), "F():void = {}\n").unwrap();
    std::fs::write(root.join("Generated/skipped.verse"), "G():void = {}\n").unwrap();
    let paths = |args: &[&str]| -> Vec<String> {
        let out = run(root, args, None);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        schema().validate(&value).expect("coverage document schema");
        value["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| file["path"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(paths(&["--semantic-coverage"]), ["kept.verse"]);
    assert_eq!(
        paths(&["--semantic-coverage", "--no-ignore-file"]),
        ["Generated/skipped.verse", "kept.verse"]
    );
}
