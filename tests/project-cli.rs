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
fn json(root: &Path, args: &[&str]) -> (Output, Value) {
    let mut full = args.to_vec();
    full.push("--output-format=json");
    let out = run(root, &full);
    let value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    (out, value)
}
fn stdin_run(root: &Path, bytes: &[u8], args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_verse-lint"))
        .current_dir(root)
        .arg("-")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    child.wait_with_output().unwrap()
}
fn text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn default_project_is_sorted_deduplicated_and_obeys_exclusions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Saved")).unwrap();
    for name in [
        "z.verse",
        "a.verse",
        ".hidden.verse",
        "auto.digest.verse",
        "skip.verse",
        "config.verse",
        "Saved/x.verse",
    ] {
        fs::write(root.join(name), "A := 1 \n").unwrap();
    }
    fs::write(root.join(".gitignore"), "skip.verse\n").unwrap();
    fs::write(
        root.join("verse.toml"),
        "[files]\nexclude = ['config.verse']\n[format]\nfuture-setting = 123\n",
    )
    .unwrap();
    let (out, value) = json(root, &[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(value["summary"]["filesChecked"], 2);
    assert_eq!(value["diagnostics"][0]["path"], "a.verse");
    assert_eq!(value["diagnostics"][1]["path"], "z.verse");
    let (_, duplicates) = json(root, &["a.verse", "./a.verse", "A.VERSE"]);
    #[cfg(windows)]
    assert_eq!(duplicates["summary"]["filesChecked"], 1);
    let (explicit, value) = json(root, &["skip.verse", ".hidden.verse"]);
    assert_eq!(explicit.status.code(), Some(1));
    assert_eq!(value["summary"]["filesChecked"], 2);
    let (excluded, _) = json(root, &["config.verse"]);
    assert_eq!(excluded.status.code(), Some(2));
}

#[test]
fn project_nested_under_saved_parent_is_not_itself_protected() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Saved").join("MyIsland");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("device.verse"), "A := 1 \n").unwrap();

    let (out, report) = json(&root, &["."]);
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert_eq!(report["summary"]["filesChecked"], 1);
    assert_eq!(report["diagnostics"][0]["path"], "device.verse");
}

#[test]
fn partial_failures_keep_readable_diagnostics_but_never_claim_complete() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("good.verse"), "A := 1 \n").unwrap();
    fs::write(root.join("bad.verse"), "<# unfinished").unwrap();
    let (out, value) = json(root, &[".", "absent.verse"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(value["summary"]["filesChecked"], 1);
    assert_eq!(value["summary"]["errors"], 1);
    assert_eq!(value["summary"]["complete"], false);
    assert_eq!(value["executionErrors"].as_array().unwrap().len(), 2);
    assert_eq!(value["diagnostics"][0]["path"], "good.verse");
    assert_eq!(fs::read(root.join("good.verse")).unwrap(), b"A := 1 \n");
}

#[test]
fn selection_unknown_rules_and_empty_effective_selection_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.verse"), "A := 1 \n").unwrap();
    fs::write(
        root.join("verse.toml"),
        "[lint]\nselect=['V1001']\nignore=['V1001']\n",
    )
    .unwrap();
    let (out, _) = json(root, &[]);
    assert_eq!(out.status.code(), Some(2));
    // Empty CLI list replaces the config list (it is not unioned).
    let (out, _) = json(root, &["--ignore="]);
    assert_eq!(out.status.code(), Some(2)); // empty string is not a rule ID
    fs::write(root.join("verse.toml"), "[lint]\nselect=[]\n").unwrap();
    let (out, _) = json(root, &["--select", "V1001,V1001"]);
    assert_eq!(out.status.code(), Some(1));
    // `V1` is now a valid family prefix, so it reaches the default selection's
    // V1001 and still reports the trailing whitespace.
    let (out, _) = json(root, &["--select", "V1"]);
    assert_eq!(out.status.code(), Some(1));
    // A registered prefix that names nothing, and an empty effective set, stay
    // failures; prefix support must not turn a typo into a passing run.
    for args in [
        vec!["--ignore", "V9999"],
        vec!["--select", "V9"],
        vec!["--select", "V1001", "--ignore", "V1001"],
        vec!["--select", "v1"],
    ] {
        assert_eq!(json(root, &args).0.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn config_search_git_boundary_explicit_override_and_show_config() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = root.join("project");
    let child = project.join("child");
    fs::create_dir_all(&child).unwrap();
    fs::create_dir(project.join(".git")).unwrap();
    fs::write(root.join("verse.toml"), "unknown=true\n").unwrap();
    fs::write(child.join("a.verse"), "A := 1\n").unwrap();
    assert!(run(&child, &["--show-config"]).status.success());
    fs::write(project.join("verse.toml"), "[lint]\nmax-line-length=99\n").unwrap();
    let out = run(&child, &["--show-config"]);
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("max-line-length = 99")
    );
    fs::write(child.join("override.toml"), "[lint]\nmax-line-length=88\n").unwrap();
    let out = run(&child, &["--config", "override.toml", "--show-config"]);
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("max-line-length = 88")
    );
    assert!(run(&child, &["--help"]).status.success());
}

#[test]
fn config_utf8_bom_applies_non_default_setting() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("verse.toml"),
        b"\xEF\xBB\xBF[lint]\nmax-line-length=99\n",
    )
    .unwrap();

    let out = run(root, &["--show-config"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let effective: toml::Value = toml::from_str(std::str::from_utf8(&out.stdout).unwrap()).unwrap();
    assert_eq!(effective["lint"]["max-line-length"].as_integer(), Some(99));
}

#[test]
fn config_invalid_utf8_fails_before_linting() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.verse"), "A := 1\n").unwrap();
    // A lossy decoder would leave an otherwise valid TOML comment.
    fs::write(
        root.join("verse.toml"),
        b"[lint]\nmax-line-length=99\n# \xFF\n",
    )
    .unwrap();

    let (out, report) = json(root, &["a.verse"]);
    assert_eq!(out.status.code(), Some(2), "{report}");
    assert_eq!(report["summary"]["complete"], false);
    assert_eq!(report["summary"]["filesChecked"], 0);
    assert!(
        report["executionErrors"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|error| error["message"].as_str())
            .any(|message| message.contains("configuration must be UTF-8")),
        "{report}"
    );
}

#[test]
fn config_schema_and_sections_fail_closed_except_sibling_table() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.verse"), "A := 1\n").unwrap();
    for config in [
        "schema-version=2",
        "unknown=1",
        "[files]\nunknown=1",
        "[lint]\nunknown=1",
        "[lint]\nmax-line-length=0",
        "format=42",
        "[lint]\nselect=['BAD']",
    ] {
        fs::write(root.join("verse.toml"), config).unwrap();
        let (out, value) = json(root, &[]);
        assert_eq!(out.status.code(), Some(2), "{config}");
        assert_eq!(value["summary"]["complete"], false);
    }
    fs::write(
        root.join("verse.toml"),
        "[format]\nline-ending='future-value'\nunknown=true\n",
    )
    .unwrap();
    assert_eq!(json(root, &[]).0.status.code(), Some(0));
}

#[test]
fn json_envelopes_cover_cli_errors_and_are_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.verse"), "A := 1 \n").unwrap();
    let (a, value) = json(root, &[]);
    let (b, _) = json(root, &[]);
    assert_eq!(a.stdout, b.stdout);
    assert_eq!(value["schemaVersion"], 1);
    for args in [
        vec!["--bad-flag"],
        vec!["-", "--fix"],
        vec!["--stdin-filepath", "virtual.verse"],
        vec!["--config", "absent.toml"],
        vec!["--color", "invalid"],
    ] {
        let (out, value) = json(root, &args);
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(value["summary"]["complete"], false);
        assert!(!value["executionErrors"].as_array().unwrap().is_empty());
    }
    let out = run(root, &["--output-format=xml"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[test]
fn clap_error_recovers_json_from_either_format_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // This source would produce a lint diagnostic if project discovery ran.
    fs::write(root.join("a.verse"), "A := 1 \n").unwrap();
    for args in [
        &["--bad-flag", "--output-format", "json"][..],
        &["--bad-flag", "--output-format=json"][..],
    ] {
        let out = run(root, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        // JSON reports also render execution errors on stderr. Parse all of
        // stdout so an extra envelope or text on that stream fails the test.
        let report: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|err| panic!("{args:?}: {err}: {out:?}"));
        assert_eq!(report["schemaVersion"], 1);
        assert_eq!(report["summary"]["complete"], false);
        assert_eq!(report["summary"]["filesChecked"], 0);
        assert!(report["diagnostics"].as_array().unwrap().is_empty());
        let errors = report["executionErrors"].as_array().unwrap();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].get("path").is_none());
        let message = errors[0]["message"].as_str().unwrap();
        assert!(message.contains("--bad-flag"), "{args:?}: {message}");
    }
}

#[test]
fn clap_error_ignores_conflicting_formats_and_format_shaped_filenames() {
    let dir = tempfile::tempdir().unwrap();
    // The bad flag precedes the formats or the `--` delimiter, so none of
    // those later arguments needs to be rejected for clap to fail.
    for args in [
        &[
            "--bad-flag",
            "--output-format=json",
            "--output-format",
            "sarif",
        ][..],
        &["--bad-flag", "--", "--output-format=json"][..],
        &["--bad-flag", "--", "--output-format", "json"][..],
    ] {
        let out = run(dir.path(), args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.starts_with("error:"), "{args:?}: {stderr}");
        assert!(stderr.contains("--bad-flag"), "{args:?}: {stderr}");
        assert!(stderr.contains("Usage:"), "{args:?}: {stderr}");
    }
}

#[test]
fn zero_sources_unexpanded_globs_and_diagnostic_limit_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert_eq!(json(root, &[]).0.status.code(), Some(2));
    assert_eq!(json(root, &["*.verse"]).0.status.code(), Some(2));
    fs::write(root.join("many.verse"), "# safe\n \n".repeat(10_001)).unwrap();
    let (out, value) = json(root, &[]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(value["summary"]["complete"], false);
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("diagnostic limit")
    );
    assert!(value["diagnostics"].as_array().unwrap().len() <= 10_000);
}

/// `--show-config` used to validate rule selection before printing. Moving the
/// `active()` call after the `--show-config` branch (for `--dump-scopes`) must
/// not let an invalid selection print a configuration and exit 0.
#[test]
fn show_config_still_validates_rule_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("verse.toml"), "[lint]\nselect=[]\n").unwrap();
    // No active rules: an error, not a printed configuration.
    let out = run(root, &["--show-config"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("no active lint rules")
    );
    // Unknown rule ID: also an error. Since rule-family prefixes, an unknown
    // complete-looking ID is reported as a prefix that matched no rule.
    let out = run(root, &["--show-config", "--select=V9999"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("\"V9999\" in select/ignore matched no registered rule")
    );
    // A valid selection still prints the configuration and exits 0.
    let out = run(root, &["--show-config", "--select=V1001"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8(out.stdout).unwrap().contains("select"));
}

/// `src/main.rs` resolves the configuration once, before the `--show-config`
/// branch, and `--stdin-filepath` is the documented virtual start of that search
/// (`docs/cli.md`: "With virtual stdin, start at the virtual parent"). The two
/// answers are kept apart so a resolver that stopped seeing the virtual path
/// would print CWD's configuration instead: the `verse.toml` above
/// `project/sub/` selects V1001, while the one at CWD selects V2001. `.git`
/// bounds the upward search, so nothing outside the tree can change an answer.
fn virtual_path_tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = root.join("project");
    fs::create_dir(root.join(".git")).unwrap();
    fs::create_dir_all(project.join("sub")).unwrap();
    fs::create_dir(root.join("elsewhere")).unwrap();
    fs::write(
        root.join("verse.toml"),
        "[lint]\nselect = ['V2001']\nmax-line-length = 120\n",
    )
    .unwrap();
    fs::write(root.join("verse-lint.ignore"), "root-ignored.verse\n").unwrap();
    fs::write(
        root.join("elsewhere").join("override.toml"),
        "[lint]\nselect = ['V1002']\nmax-line-length = 88\n",
    )
    .unwrap();
    fs::write(
        project.join("verse.toml"),
        "[lint]\nselect = ['V1001']\nmax-line-length = 99\n[files]\nexclude = ['configured.verse']\n",
    )
    .unwrap();
    fs::write(
        project.join("verse-lint.ignore"),
        "generated.verse\ncache.verse\n",
    )
    .unwrap();
    // A real finding at the virtual path: `--show-config` must never read it.
    fs::write(project.join("sub").join("virtual.verse"), "A := 1 \n").unwrap();
    dir
}

/// One `--show-config` header line, named by its prefix.
fn header<'a>(shown: &'a str, prefix: &str) -> &'a str {
    shown
        .lines()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} line in:\n{shown}"))
}

/// The quoted path of a header line, with separators normalised so one assertion
/// reads the same on Windows and elsewhere: the debug format escapes a path
/// separator as two characters.
fn header_path(line: &str) -> String {
    line.split('"')
        .nth(1)
        .unwrap_or_else(|| panic!("no quoted path in {line:?}"))
        .replace("\\\\", "/")
}

/// The same normalisation for an expected path, so both sides are canonical.
fn canonical(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap()
        .to_str()
        .unwrap()
        .replace('\\', "/")
}

/// The virtual path of a stdin run below `project/`, whose `verse.toml` sits
/// above `sub/`.
const VIRTUAL: &str = "project/sub/virtual.verse";

/// `--show-config --stdin-filepath <virtual path>` answers "which configuration
/// would a stdin run as this virtual path use?", so it prints the configuration
/// above that path, and it reads no source file.
#[test]
fn show_config_resolves_the_configuration_of_the_virtual_stdin_path() {
    let dir = virtual_path_tree();
    let root = dir.path();
    let project = root.join("project");
    // Control: without a virtual path the search starts at CWD.
    let cwd = text(&run(root, &["--show-config"]));
    let at_cwd: toml::Value = toml::from_str(&cwd).unwrap();
    assert_eq!(at_cwd["lint"]["max-line-length"].as_integer(), Some(120));
    assert_eq!(at_cwd["lint"]["select"][0].as_str(), Some("V2001"));

    let out = run(root, &["--show-config", "--stdin-filepath", VIRTUAL]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let shown = text(&out);
    // The configuration above `sub/`: another source, root and selection.
    let effective: toml::Value = toml::from_str(&shown).unwrap();
    assert_eq!(effective["lint"]["max-line-length"].as_integer(), Some(99));
    assert_eq!(effective["lint"]["select"][0].as_str(), Some("V1001"));
    assert_eq!(
        effective["files"]["exclude"][0].as_str(),
        Some("configured.verse")
    );
    assert_eq!(
        header_path(header(&shown, "# source: ")),
        canonical(&project.join("verse.toml")),
        "{shown}"
    );
    assert_eq!(
        header_path(header(&shown, "# root: ")),
        canonical(&project),
        "{shown}"
    );
    // Byte-identical to a run rooted at the configuration the virtual path
    // selected, so the whole document is the one that root would print.
    assert_eq!(out.stdout, run(&project, &["--show-config"]).stdout);
    // Reads no source file: the finding on disk is never reported, and a virtual
    // path that exists nowhere resolves to the same bytes.
    assert!(!shown.contains("Trailing whitespace"), "{shown}");
    let absent = run(
        root,
        &[
            "--show-config",
            "--stdin-filepath",
            "project/sub/absent.verse",
        ],
    );
    assert_eq!(absent.status.code(), Some(0), "{absent:?}");
    assert_eq!(absent.stdout, out.stdout, "{shown}");
    // The same virtual path drives a real stdin run: V1001 comes from
    // `project/verse.toml`, which CWD's `select = ['V2001']` hides.
    let stdin = stdin_run(root, b"A := 1 \n", &["--stdin-filepath", VIRTUAL]);
    assert_eq!(stdin.status.code(), Some(1), "{stdin:?}");
    assert_eq!(
        text(&stdin),
        "project/sub/virtual.verse:1:7: error V1001 Trailing whitespace\n"
    );
    assert_eq!(stdin_run(root, b"A := 1 \n", &[]).status.code(), Some(0));
}

/// The ignore-file header names the file at the configuration root the virtual
/// path selected, with the merged count a run at that root applies.
#[test]
fn show_config_ignore_file_header_follows_the_virtual_stdin_path() {
    let dir = virtual_path_tree();
    let root = dir.path();
    let project = root.join("project");
    // CWD's own root, for contrast: one pattern and no `[files] exclude`.
    let cwd = text(&run(root, &["--show-config"]));
    let cwd_line = header(&cwd, "# ignore file: ");
    assert_eq!(
        header_path(cwd_line),
        canonical(&root.join("verse-lint.ignore")),
        "{cwd_line}"
    );
    assert!(cwd_line.contains("1 pattern(s), 1 effective"), "{cwd_line}");

    let shown = text(&run(root, &["--show-config", "--stdin-filepath", VIRTUAL]));
    let line = header(&shown, "# ignore file: ");
    assert_eq!(
        header_path(line),
        canonical(&project.join("verse-lint.ignore")),
        "{line}"
    );
    // Its own two patterns, plus the exclusion the same configuration adds.
    assert!(line.contains("2 pattern(s), 3 effective"), "{line}");
    // The same header a run rooted at that configuration prints.
    assert_eq!(
        line,
        header(&text(&run(&project, &["--show-config"])), "# ignore file: ")
    );
}

/// An explicit `--config` still wins over the virtual path, including for the
/// root that owns the ignore file.
#[test]
fn explicit_config_wins_over_the_virtual_stdin_path() {
    let dir = virtual_path_tree();
    let root = dir.path();
    let elsewhere = root.join("elsewhere");
    let args = [
        "--show-config",
        "--config",
        "elsewhere/override.toml",
        "--stdin-filepath",
        VIRTUAL,
    ];
    let out = run(root, &args);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let shown = text(&out);
    let effective: toml::Value = toml::from_str(&shown).unwrap();
    assert_eq!(effective["lint"]["max-line-length"].as_integer(), Some(88));
    assert_eq!(effective["lint"]["select"][0].as_str(), Some("V1002"));
    assert_eq!(
        header_path(header(&shown, "# source: ")),
        canonical(&elsewhere.join("override.toml")),
        "{shown}"
    );
    assert_eq!(
        header_path(header(&shown, "# root: ")),
        canonical(&elsewhere),
        "{shown}"
    );
    // The explicit configuration also moves the ignore-file root away from the
    // virtual path; the named file does not exist, so the expectation is built
    // from that root.
    let line = header(&shown, "# ignore file: ");
    assert!(line.starts_with("# ignore file: none at "), "{line}");
    assert_eq!(
        header_path(line),
        format!("{}/verse-lint.ignore", canonical(&elsewhere)),
        "{line}"
    );
    assert!(line.contains("0 pattern(s), 0 effective"), "{line}");
}

/// `--show-config` and `--explain` are the only exemptions: a normal run keeps
/// rejecting `--stdin-filepath` without stdin `-`, with the message it has
/// always used.
#[test]
fn stdin_filepath_without_stdin_stays_rejected_outside_show_config() {
    let dir = virtual_path_tree();
    let root = dir.path();
    for args in [
        vec!["--stdin-filepath", VIRTUAL],
        vec!["project/sub", "--stdin-filepath", VIRTUAL],
    ] {
        let out = run(root, &args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("--stdin-filepath requires stdin '-'"),
            "{args:?}: {stderr}"
        );
    }
}
