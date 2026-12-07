//! What changed between two versions of a page, section by section.

use crate::store::Version;
use berm_lang::Schema;
use std::collections::BTreeMap;
use webpage::section::Section;

/// A version of a page whose watched sections changed.
#[derive(Schema)]
pub struct Change {
    /// The page's URL.
    pub url: String,
    /// When the change was read, in Unix milliseconds.
    pub at: u64,
    pub sections: Vec<Edit>,
}

/// The lines of one section that changed. A section moved within the page, or
/// a line moved within it, is no change.
#[derive(Schema)]
pub struct Edit {
    pub heading: String,
    /// The section's fragment, empty for the page's opening text.
    pub anchor: String,
    /// Lines the section no longer holds.
    pub removed: Vec<String>,
    /// Lines new to the section.
    pub added: Vec<String>,
}

impl Edit {
    /// The sections that differ from `before` to `after`, in the order `after`
    /// holds them, then those `after` dropped; only the sections under
    /// `anchors` when given.
    pub fn between(before: &Version, after: &Version, anchors: Option<&[&str]>) -> Vec<Self> {
        let before = keyed(Section::split(&before.title, &before.markdown));
        let after = keyed(Section::split(&after.title, &after.markdown));
        let watched =
            |key: &(String, usize)| anchors.is_none_or(|anchors| anchors.contains(&key.0.as_str()));
        let mut edits = Vec::new();
        for (key, section) in &after {
            if !watched(key) {
                continue;
            }
            let old = before
                .iter()
                .find(|(old, _)| old == key)
                .map(|(_, old)| old);
            let (removed, added) = lines(old.map_or("", |old| &old.body), &section.body);
            if !removed.is_empty() || !added.is_empty() {
                edits.push(Self {
                    heading: section.heading.clone(),
                    anchor: section.anchor.clone(),
                    removed,
                    added,
                });
            }
        }
        for (key, section) in &before {
            if watched(key) && !after.iter().any(|(new, _)| new == key) {
                let (removed, _) = lines(&section.body, "");
                edits.push(Self {
                    heading: section.heading.clone(),
                    anchor: section.anchor.clone(),
                    removed,
                    added: Vec::new(),
                });
            }
        }
        edits
    }
}

/// Each section keyed by its anchor and how many before it share the anchor.
fn keyed(sections: Vec<Section>) -> Vec<((String, usize), Section)> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    sections
        .into_iter()
        .map(|section| {
            let count = seen.entry(section.anchor.clone()).or_default();
            *count += 1;
            ((section.anchor.clone(), *count - 1), section)
        })
        .collect()
}

/// The non-blank lines only `before` holds, and those only `after` holds, each
/// counted as often as it appears, in order.
fn lines(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let only = |from: &str, other: &str| {
        let mut left: BTreeMap<&str, usize> = BTreeMap::new();
        for line in other.lines().map(str::trim).filter(|line| !line.is_empty()) {
            *left.entry(line).or_default() += 1;
        }
        from.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .filter(|line| match left.get_mut(line) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    false
                }
                _ => true,
            })
            .map(String::from)
            .collect::<Vec<_>>()
    };
    (only(before, after), only(after, before))
}
