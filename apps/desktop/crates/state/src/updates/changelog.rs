//! `CHANGELOG.md` from the repo root, built into the app: the text of the "What's new" sheet.
//! The release workflow reads the same file (`apps/desktop/scripts/release-notes.sh`).
use jiff::civil::Date;

use super::Version;

const FILE: &str = include_str!("../../../../../../CHANGELOG.md");

/// One release of the changelog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry<'a> {
    pub version: &'a str,
    /// `None` while unreleased.
    pub date: Option<Date>,
    pub new: Vec<&'a str>,
    pub fixed: Vec<&'a str>,
}

/// Reads the changelog format: `## X.Y.Z - YYYY-MM-DD|Unreleased`, `### New|Fixed`, `- ` lines
/// and blank lines. Anything else is an error that names its line.
pub fn parse(text: &str) -> Result<Vec<Entry<'_>>, String> {
    let mut entries: Vec<Entry> = Vec::new();
    // whether the `- ` lines go to New (true) or Fixed, once a `###` said which
    let mut new = None;
    for (at, line) in text.lines().enumerate() {
        let wrong = || format!("line {}: {line:?}", at + 1);
        if let Some(head) = line.strip_prefix("## ") {
            let (version, date) = head.split_once(" - ").ok_or_else(wrong)?;
            Version::parse(version).ok_or_else(wrong)?;
            let date = match date {
                "Unreleased" => None,
                date => Some(date.parse().map_err(|_| wrong())?),
            };
            entries.push(Entry {
                version,
                date,
                new: Vec::new(),
                fixed: Vec::new(),
            });
            new = None;
        } else if line == "### New" || line == "### Fixed" {
            entries.last().ok_or_else(wrong)?;
            new = Some(line == "### New");
        } else if let Some(item) = line.strip_prefix("- ") {
            let (entry, new) = entries.last_mut().zip(new).ok_or_else(wrong)?;
            match new {
                true => entry.new.push(item),
                false => entry.fixed.push(item),
            }
        } else if !line.trim().is_empty() {
            return Err(wrong());
        }
    }
    Ok(entries)
}

/// The entries newer than `from` (all without one), up to the running version; a pre-release
/// counts as the release it leads to.
pub fn between<'a>(all: &[Entry<'a>], from: Option<&str>, running: &str) -> Vec<Entry<'a>> {
    let from = from.and_then(Version::parse);
    let Some(to) = Version::parse(running).map(Version::release) else {
        return Vec::new();
    };
    all.iter()
        .filter(|e| {
            Version::parse(e.version)
                .is_some_and(|v| v <= to && from.as_ref().is_none_or(|from| v > *from))
        })
        .cloned()
        .collect()
}

/// The built-in changelog, newest first.
pub fn entries() -> Vec<Entry<'static>> {
    // the tests read the same file, so this only fails in a build that never ran them
    parse(FILE)
        .inspect_err(|e| log::warn!("updates: cannot read the changelog: {e}"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_reads_with_its_date_and_both_lists() {
        let text = "## 1.1.0 - Unreleased\n\n### New\n\n- A.\n- B.\n\n### Fixed\n\n- C.\n\n## 1.0.0 - 2026-01-02\n### Fixed\n- D.\n";
        assert_eq!(
            parse(text).unwrap(),
            vec![
                Entry {
                    version: "1.1.0",
                    date: None,
                    new: vec!["A.", "B."],
                    fixed: vec!["C."],
                },
                Entry {
                    version: "1.0.0",
                    date: Some(jiff::civil::date(2026, 1, 2)),
                    new: vec![],
                    fixed: vec!["D."],
                },
            ]
        );
    }

    #[test]
    fn a_line_it_does_not_understand_fails_with_its_number() {
        let head = "## 1.0.0 - Unreleased\n### New\n";
        for (text, line) in [
            ("# Changelog\n".to_string(), 1),
            ("- before any release\n".to_string(), 1),
            (
                "## 1.0.0 - Unreleased\n- outside New and Fixed\n".to_string(),
                2,
            ),
            ("## 1.0 - Unreleased\n".to_string(), 1),
            ("## 1.0.0 - soon\n".to_string(), 1),
            ("## 1.0.0\n".to_string(), 1),
            ("### New\n".to_string(), 1),
            (format!("{head}### Changed\n"), 3),
            (format!("{head}* a star\n"), 3),
            (format!("{head}- one line\n  and its second\n"), 4),
        ] {
            let error = parse(&text).unwrap_err();
            assert!(
                error.starts_with(&format!("line {line}:")),
                "{text:?}: {error}"
            );
        }
    }

    #[test]
    fn the_changelog_of_the_repo_reads_whole_newest_first() {
        let all = parse(FILE).unwrap();
        assert!(!all.is_empty());
        for pair in all.windows(2) {
            assert!(
                Version::parse(pair[0].version) > Version::parse(pair[1].version),
                "{} is listed above {}",
                pair[0].version,
                pair[1].version
            );
        }
    }

    #[test]
    fn the_running_version_has_an_entry() {
        let running = Version::parse(env!("CARGO_PKG_VERSION")).unwrap().release();
        let entry = parse(FILE)
            .unwrap()
            .into_iter()
            .find(|e| Version::parse(e.version).as_ref() == Some(&running))
            .expect("CHANGELOG.md has no entry for the workspace version");
        assert!(!entry.new.is_empty() || !entry.fixed.is_empty());
    }

    #[test]
    fn an_update_shows_every_release_it_passed() {
        let all = parse(
            "## 1.3.0 - Unreleased\n## 1.2.0 - 2027-01-04\n## 1.1.1 - 2026-12-30\n## 1.1.0 - 2026-12-08\n",
        )
        .unwrap();
        let shown = |from, running| {
            between(&all, from, running)
                .iter()
                .map(|e| e.version)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(Some("1.1.0"), "1.2.0"), ["1.2.0", "1.1.1"]);
        assert_eq!(shown(Some("1.0.16"), "1.1.1"), ["1.1.1", "1.1.0"]);
        // a pre-release shows what its release will
        assert_eq!(shown(Some("1.1.1"), "1.2.0-beta.1"), ["1.2.0"]);
        assert_eq!(shown(Some("1.2.0-beta.1"), "1.2.0"), ["1.2.0"]);
        assert_eq!(shown(Some("1.2.0"), "1.2.0"), [""; 0]);
        // no version before: the whole history up to the running one
        assert_eq!(shown(None, "1.1.1"), ["1.1.1", "1.1.0"]);
    }
}
