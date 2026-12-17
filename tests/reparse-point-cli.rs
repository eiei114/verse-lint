#![cfg(windows)]
//! The documented reparse-point contract: `docs/cli.md:272-273` ("Recursive
//! links/junctions are skipped; explicit reparse paths or parents fail") and
//! `docs/fixes.md:29` ("Read-only files, hardlinks and reparse paths are refused
//! for changed sources").
//!
//! The fixture creates a real NTFS junction with `mklink /J`: a junction needs no
//! `SeCreateSymbolicLinkPrivilege`, so this file must pass on Developer-Mode-off
//! and unelevated runners. The whole target is Windows-only on purpose, because
//! the reparse branch of the guard is `#[cfg(windows)]` (`src/files.rs:162-172`);
//! a POSIX symlink would exercise only `file_type().is_symlink()`.
use serde_json::Value;
use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// The one refusal `guard_path` (`src/files.rs:174-187`) produces for a reparse
/// path or for any reparse ancestor of it. The literal was read from the
/// behaviour the two documents promise, not guessed: if the message ever
/// changes, this file fails loudly instead of quietly matching something else.
const REFUSAL: &str = "symlinks/junctions/reparse points are unsupported";

/// The walker's exclusion reason (`src/files.rs:279`) as `--verbose` prints it.
const WALK_EXCLUSION: &str = "excluded (symlink/junction/reparse point)";

/// The bytes behind the junction that V1001 and V1002 can fix. A write through
/// the link would replace them, so they are also the "never rewritten" proof.
const FIXABLE: &[u8] = b"A := 1  ";
const FIXED: &[u8] = b"A := 1\n";

/// One temp tree: a project with a clean source, a junction inside it, and a
/// target outside it holding a fixable source plus a real directory.
struct Fixture {
    _dir: tempfile::TempDir,
    project: PathBuf,
    target: PathBuf,
    junction: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let target = dir.path().join("target");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&target).unwrap();
        // Clean, so a walk that follows the junction shows up as an extra
        // inspected file plus diagnostics that belong to another tree.
        fs::write(project.join("main.verse"), b"B := 2\n").unwrap();
        fs::write(target.join("fixable.verse"), FIXABLE).unwrap();
        // A real directory behind the junction whose own entry is not a link:
        // that is the named input of the "reparse parent" case.
        fs::create_dir(target.join("nested")).unwrap();
        fs::write(target.join("nested").join("inner.verse"), b"C := 3\n").unwrap();

        let junction = project.join("linked");
        let made = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&junction)
            .arg(&target)
            .output()
            .expect("cmd is available on a supported Windows target");
        assert!(
            made.status.success(),
            "mklink /J failed: {} {}",
            String::from_utf8_lossy(&made.stdout),
            String::from_utf8_lossy(&made.stderr)
        );
        // A plain directory here would make every case below pass for the wrong
        // reason, so the fixture refuses to run without the reparse bit.
        assert_ne!(
            fs::symlink_metadata(&junction).unwrap().file_attributes() & 0x400,
            0,
            "the fixture did not create a reparse point at {}",
            junction.display()
        );

        Self {
            _dir: dir,
            project,
            target,
            junction,
        }
    }

    /// Remove the link itself. `rmdir` on a junction deletes the link, never the
    /// target's contents — the only cleanup allowed here, because a recursive
    /// delete would walk into the target.
    fn unlink(&self) -> Output {
        Command::new("cmd")
            .args(["/c", "rmdir"])
            .arg(&self.junction)
            .output()
            .expect("cmd is available on a supported Windows target")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Runs before the `TempDir` field drops, so the junction is never left
        // for a recursive delete that would delete through it.
        if fs::symlink_metadata(&self.junction).is_ok() {
            let _ = self.unlink();
        }
    }
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_verse-lint"))
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn report(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)))
}

/// The stderr line that carries the guard's refusal, so each case asserts on the
/// refusal itself and not on some other error that happened to exit 2.
fn refusal_line(err: &str) -> String {
    err.lines()
        .find(|line| line.contains(REFUSAL))
        .unwrap_or_else(|| panic!("no reparse refusal on stderr: {err}"))
        .to_owned()
}

/// Recovery residue a committed or staged write would leave beside the source
/// (`src/write.rs:162-178`).
fn leftovers(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".verse-write-") || name.starts_with(".verse-backup-"))
        .collect()
}

/// `docs/cli.md:272`: a junction inside the project is skipped by a `.` walk, and
/// `--verbose` names the reason. The control run proves the file behind the
/// link is genuinely lintable, so "not checked" is the exclusion and not an
/// empty fixture.
#[test]
fn a_junction_inside_the_project_is_skipped_and_verbose_names_the_reason() {
    let fx = Fixture::new();

    let control = run(
        &fx.project,
        &[
            fx.target.join("fixable.verse").to_str().unwrap(),
            "--output-format=json",
        ],
    );
    assert_eq!(control.status.code(), Some(1), "{}", stderr(&control));
    let control = report(&control);
    assert_eq!(control["diagnostics"].as_array().unwrap().len(), 2);

    let out = run(&fx.project, &[".", "--verbose", "--output-format=json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let value = report(&out);
    assert_eq!(value["summary"]["filesChecked"], 1, "{value}");
    assert_eq!(value["summary"]["complete"], true, "{value}");
    assert!(
        value["diagnostics"].as_array().unwrap().is_empty(),
        "the fixable source behind the junction was linted: {value}"
    );
    let explained = stderr(&out);
    assert!(
        explained.contains(&format!("linked: {WALK_EXCLUSION}")),
        "{explained}"
    );
    assert!(
        explained.contains("1 eligible .verse file(s)"),
        "{explained}"
    );
}

/// `docs/cli.md:273`: an explicit reparse path fails, and it fails as an
/// execution error with exit 2 rather than as a silent skip.
#[test]
fn an_explicit_source_behind_the_junction_is_refused_with_exit_two() {
    let fx = Fixture::new();
    let out = run(
        &fx.project,
        &["linked/fixable.verse", "--output-format=json"],
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(refusal_line(&err).contains("linked"), "{err}");

    let value = report(&out);
    assert_eq!(value["summary"]["filesChecked"], 0, "{value}");
    assert_eq!(value["summary"]["complete"], false, "{value}");
    let errors = value["executionErrors"].as_array().unwrap();
    assert!(
        errors
            .iter()
            .any(|error| error["message"].as_str().unwrap_or_default()
                == refusal_line(&err).trim_start_matches("verse-lint: ")),
        "the refusal never reached the report: {value}"
    );
}

/// `docs/fixes.md:29`: a `--fix` target behind the junction is refused, and the
/// control at the end proves the same bytes and the same run *do* change
/// outside the link — so the unchanged target really means the write was
/// refused (`src/write.rs:86,136,221` are the guards behind that).
#[test]
fn a_fix_through_the_junction_is_refused_and_leaves_no_residue() {
    let fx = Fixture::new();
    let source = fx.target.join("fixable.verse");
    assert_eq!(fs::read(&source).unwrap(), FIXABLE);

    // An explicit target inside the link.
    let out = run(
        &fx.project,
        &["linked/fixable.verse", "--fix", "--output-format=json"],
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(refusal_line(&err).contains("linked"), "{err}");
    let value = report(&out);
    assert_eq!(value["summary"]["filesChecked"], 0, "{value}");
    assert_eq!(value["summary"]["filesChanged"], 0, "{value}");
    assert_eq!(value["summary"]["complete"], false, "{value}");

    // A fix run whose own directory is the link: the walker would see a normal
    // directory here if the ancestor guard were removed.
    let out = run(&fx.junction, &["--fix", "--output-format=json"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(refusal_line(&err).contains("linked"), "{err}");
    let value = report(&out);
    assert_eq!(value["summary"]["filesChecked"], 0, "{value}");
    assert_eq!(value["summary"]["filesChanged"], 0, "{value}");

    assert_eq!(
        fs::read(&source).unwrap(),
        FIXABLE,
        "a fix wrote through the junction"
    );
    for dir in [&fx.project, &fx.target] {
        assert!(
            leftovers(dir).is_empty(),
            "write residue in {}: {:?}",
            dir.display(),
            leftovers(dir)
        );
    }

    // Control: the same fixable bytes, reached without a link, do change.
    let out = run(&fx.target, &[".", "--fix", "--output-format=json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let value = report(&out);
    assert_eq!(value["summary"]["filesChanged"], 1, "{value}");
    assert_eq!(fs::read(&source).unwrap(), FIXED);
    assert!(
        leftovers(&fx.target).is_empty(),
        "{:?}",
        leftovers(&fx.target)
    );
}

/// `src/dump.rs:105` guards both run-free surfaces with the same refusal, and a
/// refusal is total: no partial document reaches stdout.
#[test]
fn both_json_dump_surfaces_refuse_the_path_with_exit_two() {
    let fx = Fixture::new();
    for surface in ["--dump-scopes", "--semantic-coverage"] {
        let out = run(&fx.project, &["linked/fixable.verse", surface]);
        assert_eq!(out.status.code(), Some(2), "{surface}: {}", stderr(&out));
        assert!(
            out.stdout.is_empty(),
            "{surface} emitted a partial document: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        let err = stderr(&out);
        assert!(refusal_line(&err).contains("linked"), "{surface}: {err}");
    }
}

/// `docs/cli.md:273` says "explicit reparse paths **or parents** fail": the
/// refused path is the link above the input, not the named directory, and not
/// only something reachable below it.
#[test]
fn a_reparse_ancestor_of_the_input_directory_is_refused_too() {
    let fx = Fixture::new();

    // (a) A named directory that is itself an ordinary directory, with the link
    // above it.
    let nested = fx.junction.join("nested");
    let out = run(
        &fx.project,
        &[nested.to_str().unwrap(), "--output-format=json"],
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    let line = refusal_line(&err);
    assert!(
        line.contains("linked"),
        "the ancestor was not named: {line}"
    );
    assert!(
        !line.contains("nested"),
        "the named directory was refused instead of its link ancestor: {line}"
    );
    assert_eq!(report(&out)["summary"]["filesChecked"], 0);

    // (b) The run's working directory is the link, so "." itself has a reparse
    // ancestor: nothing started inside the linked folder may inspect it.
    let out = run(&fx.junction, &["--output-format=json"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(refusal_line(&err).contains("linked"), "{err}");
    assert_eq!(report(&out)["summary"]["filesChecked"], 0);

    // Cleanup: `rmdir` removes the link and leaves the target's bytes intact.
    let removed = fx.unlink();
    assert!(
        removed.status.success(),
        "rmdir of the junction failed: {} {}",
        String::from_utf8_lossy(&removed.stdout),
        String::from_utf8_lossy(&removed.stderr)
    );
    assert!(
        fs::symlink_metadata(&fx.junction).is_err(),
        "the junction survived rmdir"
    );
    assert_eq!(
        fs::read(fx.target.join("fixable.verse")).unwrap(),
        FIXABLE,
        "the cleanup deleted through the link"
    );
}
