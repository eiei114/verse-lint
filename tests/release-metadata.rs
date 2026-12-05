//! Guards the crate metadata and install documentation a publish depends on.
//!
//! `docs/release-checklist.md` lists what a human does at a release boundary.
//! This module keeps the parts a test can check from silently rotting in
//! between: the README must not lie about what is installable, its links must
//! survive crates.io (which does not serve `docs/`), `[package] exclude` must
//! not drop a file the build or a test reads, and no workflow may publish.
//!
//! It never publishes, tags or authenticates: those stay human actions.

use std::{
    fs,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(name: &str) -> String {
    let path = root().join(name);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {name} ({}): {e}", path.display()))
}

/// Markdown inline link and image targets in `document`, in order.
fn link_targets(document: &str) -> Vec<&str> {
    let mut targets = Vec::new();
    let mut rest = document;
    while let Some(start) = rest.find("](") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find(')') else { break };
        targets.push(&rest[..end]);
        rest = &rest[end + 1..];
    }
    targets
}

/// Removes fenced code blocks and inline code spans, whose brackets are literal
/// text a reader sees, not links.
fn prose_only(document: &str) -> String {
    let mut prose = String::with_capacity(document.len());
    let mut fenced = false;
    for line in document.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            prose.push('\n');
            continue;
        }
        if fenced {
            prose.push('\n');
            continue;
        }
        let mut rest = line;
        while let Some(start) = rest.find('`') {
            prose.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            match after.find('`') {
                Some(end) => rest = &after[end + 1..],
                None => {
                    break;
                }
            }
        }
        prose.push_str(rest);
        prose.push('\n');
    }
    prose
}

/// Reference-style link labels the body uses, e.g. `[cli]` or `[safe fixes][cli]`.
///
/// A label that resolves to no definition renders as literal text, which is a
/// broken link crates.io shows to a reader, so the definitions are checked too.
fn reference_labels(document: &str) -> Vec<String> {
    let prose = prose_only(document);
    let mut labels = Vec::new();
    let mut rest = prose.as_str();
    while let Some(start) = rest.find('[') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find(']') else { break };
        let label = &rest[..end];
        let after = &rest[end + 1..];
        // `[text][label]` names the definition explicitly. A bare `[label]` is a
        // shortcut reference only when it looks like a label; `[x](url)` is an
        // inline link and `[x]: url` is the definition itself.
        let target = match after.strip_prefix('[') {
            Some(rest) => rest.split_once(']').map(|(label, _)| label.to_string()),
            None => {
                let shortcut = !after.starts_with('(')
                    && !after.starts_with(':')
                    && !label.is_empty()
                    && label
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    && label.chars().any(|c| c.is_ascii_alphabetic());
                shortcut.then(|| label.to_string())
            }
        };
        if let Some(target) = target.filter(|target| !target.is_empty()) {
            labels.push(target);
        }
    }
    labels
}

/// `[label]: target` definitions, keyed by lowercased label.
fn reference_definitions(document: &str) -> Vec<(String, String)> {
    document
        .lines()
        .filter_map(|line| {
            let (label, target) = line.strip_prefix('[')?.split_once("]: ")?;
            Some((label.to_ascii_lowercase(), target.trim().to_string()))
        })
        .collect()
}

/// crates.io renders `README.md` alone: a relative target resolves nowhere.
#[test]
fn readme_links_are_absolute_so_crates_io_can_serve_them() {
    let readme = read("README.md");
    let definitions = reference_definitions(&readme);
    let relative: Vec<_> = link_targets(&readme)
        .into_iter()
        .chain(definitions.iter().map(|(_, target)| target.as_str()))
        .filter(|target| {
            let target = target.trim();
            !target.starts_with("http://")
                && !target.starts_with("https://")
                && !target.starts_with("mailto:")
                && !target.starts_with('#')
        })
        .collect();
    assert!(
        relative.is_empty(),
        "README.md is rendered on crates.io, which does not serve this repository's docs/ \
         directory, so every relative link is broken there. Use an absolute \
         https://github.com/eiei114/verse-lint/blob/main/... URL instead: {relative:?}"
    );
}

/// Every reference-style usage must have a definition, or it renders as text.
#[test]
fn readme_reference_links_all_resolve() {
    let readme = read("README.md");
    let defined: Vec<String> = reference_definitions(&readme)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    let mut missing: Vec<String> = reference_labels(&readme)
        .into_iter()
        .filter(|label| {
            !defined
                .iter()
                .any(|defined| defined == &label.to_ascii_lowercase())
        })
        .collect();
    missing.sort_unstable();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "README.md uses reference-style link labels with no definition, which renders as \
         literal text on crates.io: {missing:?}. Add `[label]: https://...` to the \
         definition block at the end of the file."
    );
}

/// The three documented install paths, each labelled with what is really true.
#[test]
fn readme_installation_names_every_path_and_its_availability() {
    let readme = read("README.md");
    let section = readme
        .split_once("\n## Installation\n")
        .unwrap_or_else(|| panic!("README.md must have an `## Installation` section"))
        .1;
    let section = section
        .split_once("\n## ")
        .map(|(body, _)| body)
        .unwrap_or(section);

    for (needle, why) in [
        ("mise", "the intended prebuilt Windows path must be named"),
        (
            "not yet available",
            "the mise path is unverified, so it must say it is not yet available",
        ),
        (
            "cargo install verse-lint",
            "the cargo install path must be named even though it cannot work yet",
        ),
        (
            "not yet published",
            "no crate is published, so the cargo install path must say so",
        ),
        (
            "available today",
            "building from source is the only working path and must say so",
        ),
    ] {
        assert!(
            section.contains(needle),
            "README.md `## Installation` must contain {needle:?}: {why}"
        );
    }

    // The section never claims a published artifact exists.
    for claim in ["is published on crates.io", "install from crates.io"] {
        assert!(
            !readme.contains(claim),
            "README.md must not claim a published artifact: found {claim:?}"
        );
    }
}

/// The README states what the tool does not establish and what must be true before
/// an alpha is announced, so a reader landing on it cannot conclude the work is done.
#[test]
fn readme_states_known_limitations_and_the_release_gate() {
    let readme = read("README.md");
    let section = |heading: &str| -> String {
        readme
            .split_once(&format!("\n{heading}\n"))
            .unwrap_or_else(|| panic!("README.md must have a `{heading}` section"))
            .1
            .split("\n## ")
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let limitations = section("## Known limitations");
    for (needle, why) in [
        ("Unreleased alpha", "the alpha status"),
        (
            "No UEFN compiler acceptance has been performed",
            "the absent UEFN acceptance",
        ),
        ("no git tag", "the absent tag"),
        ("[parser design][parser]", "what the grammar inspects"),
        (
            "[`docs/grammar-coverage.md`][fmt-coverage]",
            "the coverage table",
        ),
        (
            "report nothing on an incomplete model",
            "the semantic-rule caveat",
        ),
        (
            "Clean-machine operation is unverified",
            "the clean-machine status",
        ),
        (
            "mise installation is documented but untested",
            "the mise status",
        ),
    ] {
        assert!(
            limitations.contains(needle),
            "README.md Known limitations must state {why} (`{needle}`)"
        );
    }
    let gate = section("## Release gate");
    for needle in [
        "Verification gates",
        "Human-owned gates",
        "[the release checklist][checklist]",
    ] {
        assert!(
            gate.contains(needle),
            "README.md Release gate must contain `{needle}`"
        );
    }
    let related = section("## Related tool");
    assert!(
        related.contains("[verse-fmt][fmt]") && related.contains("independent"),
        "README.md must link the sibling formatter and state that the tools are independent"
    );
    let lowered = readme.to_lowercase();
    for claim in [
        "accepted by uefn",
        "uefn acceptance is complete",
        "uefn acceptance passed",
        "production ready",
        "production-ready",
        "clean-machine verified",
    ] {
        assert!(
            !lowered.contains(claim),
            "README.md must not claim `{claim}`; no UEFN acceptance has been performed"
        );
    }
}

/// Strips surrounding punctuation so `(64)`, `121.` and `"121,"` are read as
/// numbers: a parenthesized or sentence-final count hides a claim just as well.
fn trim_alnum(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_ascii_alphanumeric())
}

/// Any case count the README attributes to the paired convergence harness must
/// be the count `parity.json` declares. The number is read from the pin at test
/// time, exactly as `tests/test_parity_pin.py` advises, so a real paired update
/// that moves the pin never needs an edit here.
#[test]
fn readme_paired_harness_count_matches_the_declared_pin() {
    let pin: serde_json::Value =
        serde_json::from_str(&read("parity.json")).expect("parity.json parses as JSON");
    let declared = pin["goldenCaseCount"]
        .as_u64()
        .expect("parity.json declares a numeric goldenCaseCount");

    // Sentences, with code spans removed (`parity.json` must not split one) and
    // wrapping whitespace normalized so a line break cannot hide a claim.
    let prose = prose_only(&read("README.md"));
    let normalized = prose.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut stale: Vec<u64> = Vec::new();
    for sentence in normalized.split('.') {
        let lowered = sentence.to_ascii_lowercase();
        if !lowered.contains("harness") && !lowered.contains("convergence") {
            continue;
        }
        let words: Vec<&str> = sentence.split_whitespace().collect();
        for (index, word) in words.iter().enumerate() {
            // "64-case" / "64-case-sized" style compounds.
            let claimed = word
                .split_once('-')
                .filter(|(_, suffix)| suffix.starts_with("case"))
                .and_then(|(number, _)| number.parse::<u64>().ok())
                .or_else(|| {
                    // "121 cases" / "121 golden cases" / "121 (golden) cases".
                    let number = trim_alnum(word).parse::<u64>().ok()?;
                    let mut next = trim_alnum(words.get(index + 1).copied()?);
                    if next.eq_ignore_ascii_case("golden") {
                        next = trim_alnum(words.get(index + 2).copied()?);
                    }
                    (next.eq_ignore_ascii_case("case") || next.eq_ignore_ascii_case("cases"))
                        .then_some(number)
                });
            if let Some(claimed) = claimed.filter(|claimed| *claimed != declared) {
                stale.push(claimed);
            }
        }
    }
    assert!(
        stale.is_empty(),
        "README.md attributes case count(s) {stale:?} to the paired convergence harness, \
         but parity.json declares goldenCaseCount = {declared}. The README must state the \
         count the pin and the committed docs/evidence report agree on; update the sentence \
         (or drop the bare number and name parity.json) rather than editing this test."
    );
}

/// `CHANGELOG.md` exists and records only what is already on `main`.
#[test]
fn changelog_opens_with_an_unreleased_section() {
    let changelog = read("CHANGELOG.md");
    assert!(
        changelog.starts_with("# Changelog"),
        "CHANGELOG.md must open with a `# Changelog` heading"
    );
    assert!(
        changelog.contains("\n## Unreleased\n"),
        "CHANGELOG.md must keep an `## Unreleased` section; work that has not merged \
         does not belong in it"
    );
    assert!(
        changelog.contains("not established") || changelog.contains("not** established"),
        "CHANGELOG.md must state what is not established, so a release page cannot be \
         read as a stability claim"
    );
}

/// One row of the `docs/rules.md` table: the rule ID and the table's default
/// column (`On` or `Off`).
struct RuleRow<'a> {
    id: &'a str,
    on_by_default: bool,
}

/// The rule rows of `docs/rules.md`, whose IDs and defaults are pinned to
/// `REGISTRY` in both directions by
/// `src/doc-drift-tests.rs::rule_table_matches_the_registry_in_both_directions`.
fn documented_rules(index: &str) -> Vec<RuleRow<'_>> {
    let mut rows = Vec::new();
    for line in index.lines() {
        let Some(rest) = line.strip_prefix("| [") else {
            continue;
        };
        let id = rest
            .get(..5)
            .unwrap_or_else(|| panic!("docs/rules.md: malformed rule row {line:?}"));
        // The row is `| [ID name](doc) | Default | Severity | Safe fix |`, so the
        // default cell is the second `|`-separated field of the remainder.
        let default = rest
            .split('|')
            .nth(1)
            .map(str::trim)
            .unwrap_or_else(|| panic!("docs/rules.md: the {id} row has no default cell"));
        let on_by_default = match default {
            "On" => true,
            "Off" => false,
            other => panic!("docs/rules.md: the {id} row has an unknown default {other:?}"),
        };
        rows.push(RuleRow { id, on_by_default });
    }
    rows
}

/// Every shipped rule is named in the changelog at least once, so a user moving
/// between alphas can learn which rules exist. The IDs and the on-by-default
/// split are read from the `docs/rules.md` table, which `src/doc-drift-tests.rs`
/// pins to `REGISTRY` in both directions, so a new registry entry cannot ship
/// without a mention here.
///
/// The `## Unreleased` rule bullet must also state the shipped count and call
/// each opt-in rule an opt-in warning: a bullet that lists eleven IDs while
/// still opening "Five rules" would pass a bare ID-presence check.
#[test]
fn changelog_mentions_every_registered_rule() {
    let changelog = read("CHANGELOG.md");
    let index = read("docs/rules.md");
    let rows = documented_rules(&index);
    assert!(
        !rows.is_empty(),
        "docs/rules.md lists no rule rows; this guard would silently pass"
    );
    let missing: Vec<&str> = rows
        .iter()
        .map(|row| row.id)
        .filter(|id| !changelog.contains(id))
        .collect();
    assert!(
        missing.is_empty(),
        "CHANGELOG.md never mentions {missing:?}; every registered rule must appear at \
         least once so an upgrading user learns it shipped. Name the rule under \
         `## Unreleased` rather than weakening this guard."
    );

    // The count and the default split live in the first `## Unreleased` rule bullet,
    // so read that bullet rather than the whole file: a rule named only under an
    // older release heading does not tell an upgrading reader what ships now.
    let unreleased = changelog
        .split_once("\n## Unreleased\n")
        .map(|(_, rest)| rest.split("\n## ").next().unwrap_or(rest))
        .unwrap_or_else(|| panic!("CHANGELOG.md must keep an `## Unreleased` section"));
    let mut bullet_lines = Vec::new();
    for line in unreleased
        .lines()
        .skip_while(|line| !line.trim_start().starts_with("- "))
    {
        if !bullet_lines.is_empty() && line.trim_start().starts_with("- ") {
            break; // a following bullet is a different claim, not part of this one
        }
        bullet_lines.push(line);
    }
    let bullet = bullet_lines.join("\n");
    let wording = bullet.split_whitespace().collect::<Vec<_>>().join(" ");
    // Opening with the shipped total stops a bullet that lists every ID from still
    // telling the reader an older count ("Five rules" was exactly that drift).
    let count = row_count_words(rows.len())
        .unwrap_or_else(|| panic!("this guard knows no word for {} rules", rows.len()));
    assert!(
        wording
            .trim_start_matches("- ")
            .get(..count.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(count))
            && wording
                .trim_start_matches("- ")
                .get(count.len()..)
                .is_some_and(|rest| rest.trim_start().starts_with("rules")),
        "the `## Unreleased` rule bullet must open with the shipped count ({count}) and \
         the word `rules`; found {bullet:?}"
    );
    assert!(
        wording.contains("on by default") && wording.contains("opt-in"),
        "the `## Unreleased` rule bullet must state which rules are `on by default` and \
         which are `opt-in`; found {bullet:?}"
    );
    // Everything before `plus` is the default group, everything after it the opt-in
    // group. A bullet that lists an ID on the wrong side of that word misleads the
    // reader about whether they must select the rule, so each ID is checked on its
    // own side rather than merely appearing somewhere in the bullet.
    let (group_default, group_opt_in) = wording.split_once(" plus ").unwrap_or_else(|| {
        panic!(
            "the `## Unreleased` rule bullet must join its two default groups with \
                    ` plus `; found {bullet:?}"
        )
    });
    let names = |group: &str, id: &str| {
        group.split_whitespace().any(|word| {
            word.trim_matches(|c: char| !c.is_ascii_alphanumeric())
                .eq(id)
        })
    };
    let wrongly_placed: Vec<&str> = rows
        .iter()
        .filter(|row| {
            let group = if row.on_by_default {
                group_default
            } else {
                group_opt_in
            };
            !names(group, row.id)
        })
        .map(|row| row.id)
        .collect();
    assert!(
        wrongly_placed.is_empty(),
        "the `## Unreleased` rule bullet misplaces {wrongly_placed:?}: a rule the table \
         selects by default belongs before `plus`, every opt-in rule after it. The \
         bullet currently reads {bullet:?}"
    );
}

/// The lower-case English count word the changelog uses for `count` rules.
fn row_count_words(count: usize) -> Option<&'static str> {
    const WORDS: [&str; 13] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve",
    ];
    WORDS.get(count).copied()
}

/// The checklist exists and keeps the human-owned steps, including the CI rule.
#[test]
fn release_checklist_keeps_the_human_owned_steps() {
    let checklist = read("docs/release-checklist.md");
    for needle in [
        "cargo publish --dry-run",
        "LICENSE-MIT",
        "LICENSE-APACHE",
        "CHANGELOG.md",
        "v<VERSION>",
        "CI must never publish",
        "license-file",
        "docs.rs",
    ] {
        assert!(
            checklist.contains(needle),
            "docs/release-checklist.md must keep {needle:?}: it is a prerequisite a \
             future publish would otherwise rediscover"
        );
    }
    assert!(
        !checklist.contains("run `cargo publish`"),
        "the checklist must not instruct a reader to publish; publishing is a \
         separate human approval"
    );
}

/// The manifest stays publishable: a licence pair without `license-file`.
#[test]
fn manifest_licence_declaration_matches_the_shipped_texts() {
    let manifest: toml::Value = toml::from_str(&read("Cargo.toml")).expect("Cargo.toml parses");
    let package = manifest
        .get("package")
        .expect("Cargo.toml has a [package] table")
        .as_table()
        .expect("[package] is a table");

    assert_eq!(
        package.get("license").and_then(|value| value.as_str()),
        Some("MIT OR Apache-2.0"),
        "the declared licence must name both shipped texts"
    );
    assert!(
        !package.contains_key("license-file"),
        "keep `license-file` unset: next to an SPDX `license` it only draws Cargo's \
         \"only one of `license` or `license-file` is necessary\" warning; the two \
         licence texts ship as LICENSE-MIT and LICENSE-APACHE"
    );
    for name in ["LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "README.md"] {
        assert!(
            root().join(name).is_file(),
            "{name} is declared or referenced by the package and must exist"
        );
    }
    assert_eq!(
        package.get("readme").and_then(|value| value.as_str()),
        Some("README.md"),
        "the package readme path must resolve"
    );
}

/// `[package] exclude` must never drop a file the build or a test reads.
#[test]
fn package_exclude_keeps_every_required_file() {
    let manifest: toml::Value = toml::from_str(&read("Cargo.toml")).expect("Cargo.toml parses");
    let excluded: Vec<String> = manifest["package"]
        .get("exclude")
        .and_then(|value| value.as_array())
        .map(|entries| {
            entries
                .iter()
                .map(|entry| {
                    entry
                        .as_str()
                        .expect("each exclude entry is a string")
                        .trim_start_matches('/')
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default();

    // Files the build compiles, the crate reads at test time, and licence texts a
    // published crate must carry.
    let required = [
        "build.rs",
        "README.md",
        "CHANGELOG.md",
        "NOTICE",
        "LICENSE-MIT",
        "LICENSE-APACHE",
        "docs/cli.md",
        "docs/parser-design.md",
        "docs/rules.md",
        "docs/release-checklist.md",
        // Read at test time: `verify-json`'s counterpart harness and the fuzz
        // loop validate real output against these pinned documents.
        "docs/diagnostics.schema.json",
        "docs/coverage.schema.json",
        "docs/rules/v1001.md",
        "docs/rules/v2001.md",
        "vendor/tree-sitter-verse/LICENSE",
        "vendor/tree-sitter-verse/LICENSE-tree-sitter",
        "vendor/tree-sitter-verse/hashes.json",
        "vendor/tree-sitter-verse/upstream.md",
        "vendor/tree-sitter-verse/src/parser.c",
        "vendor/tree-sitter-verse/src/scanner.c",
        "vendor/tree-sitter-verse/src/tree_sitter/alloc.h",
        "vendor/tree-sitter-verse/src/tree_sitter/array.h",
        "vendor/tree-sitter-verse/src/tree_sitter/parser.h",
        "tests/fixtures/device.input.verse",
        "tests/schemas/sarif-schema-2.1.0.json",
        ".github/workflows/ci.yml",
    ];
    for path in required {
        assert!(
            Path::new(&root().join(path)).exists(),
            "{path} is required by the build, a test or a published crate and must exist"
        );
        for entry in &excluded {
            let dropped = if entry.ends_with('/') || Path::new(&root().join(entry)).is_dir() {
                path.starts_with(entry.trim_end_matches('/'))
            } else {
                path == entry
            };
            assert!(
                !dropped,
                "`[package] exclude` entry {entry:?} removes {path}, which the build, a \
                 test or a published crate needs. Check the file list with \
                 `cargo package --list` before changing an exclude entry."
            );
        }
    }

    // Generated grammar inputs and developer-only tooling are the intended
    // exclusions; anything else needs a deliberate decision and a checklist edit.
    for entry in &excluded {
        assert!(
            entry.starts_with("scripts")
                || entry.starts_with("vendor/tree-sitter-verse/grammar.js")
                || entry.starts_with("vendor/tree-sitter-verse/tree-sitter.json")
                || entry.starts_with("vendor/tree-sitter-verse/src/grammar.json")
                || entry.starts_with("vendor/tree-sitter-verse/src/node-types.json")
                || entry.starts_with("tests/test_package.py"),
            "unexpected `[package] exclude` entry {entry:?}: docs/release-checklist.md \
             states which files may be excluded and why"
        );
    }
}

/// CI verifies; it never publishes, tags or releases.
#[test]
fn no_workflow_publishes_or_releases() {
    let dir = root().join(".github/workflows");
    let mut checked = 0;
    for entry in fs::read_dir(&dir).expect("the workflows directory exists") {
        let path = entry.expect("readable directory entry").path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !(name.ends_with(".yml") || name.ends_with(".yaml")) {
            continue;
        }
        checked += 1;
        let contents = fs::read_to_string(&path).expect("workflow is readable UTF-8");
        for prohibited in [
            "cargo publish",
            "cargo package",
            "git tag",
            "gh release",
            "action-gh-release",
            "create-release",
            "CARGO_REGISTRY_TOKEN",
            "secrets.",
        ] {
            assert!(
                !contents.contains(prohibited),
                "{}: this repository never publishes, tags or releases from a workflow, \
                 and never handles a registry credential. See docs/release-checklist.md \
                 and the ADR for the SARIF parallel. Remove {prohibited:?} rather than \
                 weakening this guard.",
                path.display()
            );
        }
    }
    assert!(
        checked > 0,
        "no workflow files found under {}; this guard would silently pass",
        dir.display()
    );
}
