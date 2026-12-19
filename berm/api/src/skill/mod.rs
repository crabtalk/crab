//! Agent Skills a service carries: each a directory whose `SKILL.md` opens
//! with YAML frontmatter naming it, as the Agent Skills specification and
//! MCP's skills extension (SEP-2640) lay them out.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::ops::Range;

#[cfg(feature = "yaml")]
mod read;

/// The file each skill's directory holds, and what its URI ends in.
pub const SKILL_FILE: &str = "SKILL.md";

/// The most files one skill holds, MCP's skills extension's limit.
pub const MAX_FILES: usize = 512;

/// The most bytes one skill's files hold together, MCP's skills extension's
/// limit.
pub const MAX_BYTES: u64 = 16 << 20;

/// One skill: its name, its `SKILL.md` frontmatter and its files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    /// The skill's directory name, equal to its frontmatter's `name`.
    pub name: String,
    /// `SKILL.md`'s YAML frontmatter, as JSON.
    pub frontmatter: Map<String, Value>,
    /// Every file of the skill, `SKILL.md` among them, by path relative to
    /// its directory with `/` between segments, sorted.
    pub files: Vec<File>,
}

impl Skill {
    /// Its frontmatter's `description`.
    pub fn description(&self) -> &str {
        self.frontmatter
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
}

/// One file of a [`Skill`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    /// `sha256:` and the lowercase hex of its bytes.
    pub digest: String,
    pub size: u64,
}

/// Skills and their files' bytes, back to back in the order `index` lists
/// them: what an image's [`berm_abi::SKILLS_SECTION`] holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Skills {
    pub index: Vec<Skill>,
    pub content: Vec<u8>,
}

impl Skills {
    /// The bytes of `skill`'s file `path`.
    pub fn file(&self, skill: &str, path: &str) -> Option<&[u8]> {
        self.content.get(range(&self.index, skill, path)?)
    }
}

/// Where `skill`'s file `path` sits in the content `index` describes.
pub fn range(index: &[Skill], skill: &str, path: &str) -> Option<Range<usize>> {
    let mut start = 0usize;
    for entry in index {
        for file in &entry.files {
            let end = start.checked_add(usize::try_from(file.size).ok()?)?;
            if entry.name == skill && file.path == path {
                return Some(start..end);
            }
            start = end;
        }
    }
    None
}
