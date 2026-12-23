//! Agent Skills a service carries: each a directory whose `SKILL.md` opens
//! with YAML frontmatter naming it, as the Agent Skills specification and
//! MCP's skills extension (SEP-2640) lay them out.

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    fs,
    ops::Range,
    path::{Component, Path},
};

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
    /// The skills `manifest` lists, their files' bytes from `image`'s
    /// [`berm_abi::SKILLS_SECTION`].
    #[cfg(feature = "image")]
    pub fn from_image(manifest: &crate::Manifest, image: &[u8]) -> Result<Self> {
        let content = crate::Image(image)
            .section(berm_abi::SKILLS_SECTION)?
            .unwrap_or_default();
        Ok(Self {
            index: manifest.skills.clone(),
            content: content.to_vec(),
        })
    }

    /// The bytes of `skill`'s file `path`.
    pub fn file(&self, skill: &str, path: &str) -> Option<&[u8]> {
        self.content.get(range(&self.index, skill, path)?)
    }

    /// Write each skill's files at `dir/{skill}/{path}`.
    pub fn write(&self, dir: &Path) -> Result<()> {
        for entry in &self.index {
            for file in &entry.files {
                ensure!(
                    Path::new(&entry.name)
                        .join(&file.path)
                        .components()
                        .all(|part| matches!(part, Component::Normal(_))),
                    "skill {} names a file outside it, {}",
                    entry.name,
                    file.path
                );
                let bytes = self
                    .file(&entry.name, &file.path)
                    .with_context(|| format!("no bytes for {}/{}", entry.name, file.path))?;
                let path = dir.join(&entry.name).join(&file.path);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(path, bytes)?;
            }
        }
        Ok(())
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
