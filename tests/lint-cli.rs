use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn stdin(bytes: &[u8], extra: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_verse-lint"))
        .current_dir(dir.path())
        .arg("-")
        .args(["--select", "V1001"])
        .args(extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn trailing_whitespace_has_stable_text_and_exit_codes() {
    let out = stdin(b"A := 1  \n", &[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "<stdin>:1:7: error V1001 Trailing whitespace\n"
    );
    assert!(out.stderr.is_empty());
    assert!(stdin(b"A := 1\n", &[]).status.success());
}

#[test]
fn strings_comments_and_interpolation_are_protected() {
    for source in [
        "A := \"spaces   \"\n",
        "# trailing comment spaces   \n",
        "<# nested <# comment #>   \n end #>\nA := 1\n",
        "A := \"{Foo(\"inside   \")}\"\n",
        "",
        "\u{feff}",
    ] {
        let out = stdin(source.as_bytes(), &[]);
        assert!(
            out.status.success(),
            "{source:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn pinned_shared_corpus_is_accepted_without_formatter_runtime() {
    for source in [
        include_bytes!("fixtures/device.input.verse").as_slice(),
        include_bytes!("fixtures/device.expected.verse").as_slice(),
    ] {
        let out = stdin(source, &[]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn trailing_trivia_variants_and_protected_counterexamples() {
    for (source, count) in [
        ("A := 1 \n", 1),
        ("A := 1\t\n", 1),
        ("A := 1 \t\r\n", 1),
        ("A := 1  ", 1),
        (" \n", 1),
        ("A := ' ' \n", 1),
        ("<# comment #> \n", 1),
        ("# comment   ", 0),
        ("<# protected   \n more #>\n", 0),
        ("A := \"\\t\"\n", 0),
        ("A := 1 \nB := 2 \n", 2),
    ] {
        let out = stdin(source.as_bytes(), &["--output-format=json"]);
        assert_eq!(
            out.status.code(),
            Some(u8::from(count > 0).into()),
            "{source:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            value["diagnostics"].as_array().unwrap().len(),
            count,
            "{source:?}"
        );
    }
}

#[test]
fn virtual_stdin_uses_parent_config_and_is_not_a_real_write_target() {
    use std::process::{Command, Stdio};
    let dir = tempfile::tempdir().unwrap();
    let child_dir = dir.path().join("nested");
    std::fs::create_dir(&child_dir).unwrap();
    std::fs::write(
        child_dir.join("verse.toml"),
        "[lint]\nselect=['V1001']\nignore=['V1001']\n",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_verse-lint"))
        .current_dir(dir.path())
        .args([
            "-",
            "--stdin-filepath",
            "nested/virtual.verse",
            "--output-format=json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"A := 1\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("no active lint rules")
    );
    assert!(!child_dir.join("virtual.verse").exists());
}

#[test]
fn stdin_virtual_filepath_labels_the_diagnostic_with_the_virtual_name() {
    // Piped stdin plus a virtual filename: the diagnostic path is the virtual
    // name, never a fabricated `<stdin>` label and never a write target.
    let out = stdin(b"A := 1  \n", &["--stdin-filepath", "virtual.verse"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "virtual.verse:1:7: error V1001 Trailing whitespace\n"
    );
    assert!(out.stderr.is_empty());
}

#[test]
fn json_range_counts_bytes_and_unicode_scalars_without_bom() {
    let source = "\u{feff}A := \"日😀e\u{301}\"  \r\n";
    let out = stdin(
        source.as_bytes(),
        &["--output-format", "json", "--color", "always"],
    );
    assert_eq!(out.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let diagnostic = &value["diagnostics"][0];
    assert_eq!(
        diagnostic["range"]["start"]["byteOffset"],
        source.find("  ").unwrap()
    );
    assert_eq!(diagnostic["range"]["start"]["column"], 12);
    assert_eq!(diagnostic["range"]["end"]["column"], 14);
    assert_eq!(diagnostic["fixable"], true);
    assert_eq!(value["summary"]["filesChecked"], 1);
    assert_eq!(value["summary"]["complete"], true);
    assert!(!out.stdout.contains(&27));
}

#[test]
fn malformed_input_is_execution_failure_not_a_lint_rule() {
    for source in [&b"A := \"unfinished"[..], b"<# never closed", b"\xff\xfe"] {
        let out = stdin(source, &["--output-format=json"]);
        assert_eq!(out.status.code(), Some(2));
        let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["summary"]["complete"], false);
        assert!(value["diagnostics"].as_array().unwrap().is_empty());
        assert!(!value["executionErrors"].as_array().unwrap().is_empty());
    }
}

#[test]
fn text_color_matrix_follows_the_documented_color_contract() {
    // docs/cli.md: "--color auto|always|never affects text only; auto respects
    // terminal detection and NO_COLOR". `always` is an explicit override and
    // never consults NO_COLOR; only `auto` does.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("verse.toml"),
        "schema-version = 1\n[lint]\nselect = ['V1001', 'V2001']\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("error.verse"), "A := 1  \n").unwrap();
    std::fs::write(
        dir.path().join("warn.verse"),
        format!("# {}\n", "a".repeat(121)),
    )
    .unwrap();

    let run = |color: &str, no_color: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_verse-lint"));
        cmd.current_dir(dir.path())
            .args(["error.verse", "warn.verse", "--color", color]);
        match no_color {
            Some(value) => cmd.env("NO_COLOR", value),
            None => cmd.env_remove("NO_COLOR"),
        };
        cmd.output().unwrap()
    };

    // Strip every `\x1b[…m` sequence, asserting each one is well formed.
    fn strip_ansi(text: &str) -> String {
        let mut plain = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('\x1b') {
            plain.push_str(&rest[..start]);
            let esc = &rest[start..];
            assert!(esc.starts_with("\x1b["), "{esc:?}");
            let end = esc.find('m').expect("unterminated escape");
            rest = &esc[end + 1..];
        }
        plain.push_str(rest);
        plain
    }

    let always = run("always", None);
    assert_eq!(always.status.code(), Some(1));
    let colored = String::from_utf8(always.stdout).unwrap();
    let lines: Vec<&str> = colored.lines().collect();
    assert_eq!(lines.len(), 2, "{colored:?}");
    for line in &lines {
        assert!(line.starts_with("\x1b[31m"), "{line:?}");
        assert!(line.ends_with("\x1b[0m"), "{line:?}");
    }
    // Colour is not severity-aware today: the V2001 warning is red too. This
    // pins current behaviour; severity-aware colour is a separate decision.
    assert!(
        lines.iter().any(|l| l.contains("error V1001")),
        "{colored:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("warning V2001")),
        "{colored:?}"
    );

    let never = run("never", None);
    assert_eq!(never.status.code(), Some(1));
    assert!(!never.stdout.contains(&27));
    assert!(!never.stderr.contains(&27));
    // The two runs differ in bytes only by the escape sequences.
    assert_eq!(strip_ansi(&colored).as_bytes(), never.stdout);

    // A captured pipe is never a terminal, so `auto` stays plain even with
    // NO_COLOR unset in the child environment.
    let auto = run("auto", None);
    assert_eq!(auto.status.code(), Some(1));
    assert!(!auto.stdout.contains(&27));
    assert!(!auto.stderr.contains(&27));
    assert_eq!(auto.stdout, never.stdout);
    // With NO_COLOR set, `auto` is plain for both reasons at once.
    let auto_no_color = run("auto", Some("1"));
    assert_eq!(auto_no_color.status.code(), Some(1));
    assert_eq!(auto_no_color.stdout, never.stdout);

    // Precedence pinned from today's behaviour: `always` overrides NO_COLOR;
    // only `auto` consults it.
    let always_no_color = run("always", Some("1"));
    assert_eq!(always_no_color.status.code(), Some(1));
    assert_eq!(always_no_color.stdout, colored.as_bytes());
}

#[test]
fn real_file_and_readonly_inspection_do_not_modify_bytes_or_mtime() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("日本語 space 😀.verse");
    std::fs::write(&path, "A := 1 \r\n").unwrap();
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_verse-lint"))
        .current_dir(dir.path())
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .starts_with("日本語 space 😀.verse:1:7:")
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"A := 1 \r\n");
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), time);
}
