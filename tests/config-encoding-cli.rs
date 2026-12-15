//! A `verse.toml` written by a Windows editor is not always byte-plain: it can
//! start with a UTF-8 BOM, use CRLF terminators and end in a blank line. The
//! mixed case is the interesting one, because a loader that mishandles any of
//! the three either rejects a valid config or silently falls back to defaults.
//! These tests pin that acceptance, the refusal of a config whose bytes are not
//! valid UTF-8, and that `--show-config` reports the same settings for the BOM
//! and no-BOM spellings.
//!
//! `verse-lint` has no `[stage=…]` text marker, so the configuration stage is
//! identified by what it actually emits: an execution error that carries no
//! `path`, printed on stderr before any source is inspected. That path-less
//! entry is the marker asserted here; inventing a `[stage=config]` token would
//! be a shipped output change, which this tests-only slice must not make.
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

/// One config as a Windows editor writes it: BOM, CRLF and a trailing blank line.
/// Its `select` is deliberately not the default set, so a loader that fell back
/// to defaults is distinguishable from one that read these bytes.
fn bom_crlf_config() -> Vec<u8> {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(b"schema-version = 1\r\n[lint]\r\nselect = [\"V1001\"]\r\n\r\n");
    bytes
}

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

#[test]
fn bom_crlf_trailing_blank_config_loads_and_takes_effect() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("verse.toml"), bom_crlf_config()).unwrap();
    // No final newline on purpose: under the default selection V1002 reports it,
    // so exit 0 with no diagnostic can only mean this file's `select` applied.
    fs::write(root.join("a.verse"), "A := 1").unwrap();

    let (out, report) = json(root, &["."]);
    assert_eq!(out.status.code(), Some(0), "{report}");
    assert_eq!(report["summary"]["complete"], true, "{report}");
    assert_eq!(report["summary"]["filesChecked"], 1, "{report}");
    assert!(
        report["diagnostics"].as_array().unwrap().is_empty(),
        "the accepted config must leave V1002 inactive: {report}"
    );
    assert!(
        report["executionErrors"].as_array().unwrap().is_empty(),
        "{report}"
    );

    // The text path accepts the same file and prints no failure.
    let out = run(root, &["."]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn invalid_utf8_config_refuses_with_exit_two_before_any_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // A lossy decoder would leave an otherwise valid TOML comment and lint the
    // source cleanly under the settings the file appears to carry.
    fs::write(
        root.join("verse.toml"),
        b"schema-version = 1\r\n[lint]\r\nselect = [\"V1001\"]\r\n# \xFF\r\n",
    )
    .unwrap();
    fs::write(root.join("a.verse"), "A := 1\n").unwrap();

    let (out, report) = json(root, &["."]);
    assert_eq!(out.status.code(), Some(2), "{report}");
    assert_eq!(report["summary"]["complete"], false, "{report}");
    assert_eq!(report["summary"]["filesChecked"], 0, "{report}");
    assert!(
        report["diagnostics"].as_array().unwrap().is_empty(),
        "{report}"
    );
    let errors = report["executionErrors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{report}");
    // The configuration stage: this entry names no source path, while every
    // source-stage failure carries the source it failed on.
    assert!(errors[0].get("path").is_none(), "{report}");
    let message = errors[0]["message"].as_str().unwrap();
    assert!(message.contains("configuration must be UTF-8"), "{report}");

    // The text path states exactly that one execution error on stderr, prints
    // no diagnostic on stdout and keeps the documented exit 2.
    let out = run(root, &["."]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        "verse-lint: configuration must be UTF-8",
    );

    // `--show-config` decodes the same config, so it fails the same way instead
    // of printing settings from bytes it could not read.
    let (out, report) = json(root, &["--show-config"]);
    assert_eq!(out.status.code(), Some(2), "{report}");
    assert_eq!(report["summary"]["complete"], false, "{report}");
    assert_eq!(
        report["executionErrors"].as_array().unwrap().len(),
        1,
        "{report}"
    );
}

#[test]
fn show_config_is_identical_with_and_without_the_bom() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("verse.toml");
    fs::write(&path, bom_crlf_config()).unwrap();
    let with_bom = run(root, &["--show-config"]);
    assert_eq!(with_bom.status.code(), Some(0), "{with_bom:?}");

    // The same file, byte-identical except for the leading BOM, so the printed
    // source path cannot account for any difference between the two runs.
    let plain = bom_crlf_config()[3..].to_vec();
    fs::write(&path, plain).unwrap();
    let without_bom = run(root, &["--show-config"]);
    assert_eq!(without_bom.status.code(), Some(0), "{without_bom:?}");

    assert_eq!(with_bom.stdout, without_bom.stdout);

    // Not a rendering of defaults: the BOM variant's own settings were read, and
    // the header still names the file they came from.
    let shown = String::from_utf8(with_bom.stdout).unwrap();
    assert!(shown.contains("select = [\"V1001\"]"), "{shown}");
    assert!(
        shown.contains(&format!("# source: {:?}", fs::canonicalize(&path).unwrap())),
        "{shown}"
    );
}
