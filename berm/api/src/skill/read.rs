//! Skills read from their files, each `SKILL.md`'s frontmatter parsed as YAML.

use crate::{
    digest,
    skill::{File, MAX_BYTES, MAX_FILES, SKILL_FILE, Skill, Skills},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fs, path::Path};

/// The longest skill name, the Agent Skills specification's limit.
const MAX_NAME: usize = 64;

impl Skills {
    /// The skills in `dir`, one per subdirectory, by name. Entries whose
    /// names start with `.` are left out.
    pub fn read(dir: &Path) -> Result<Self> {
        let mut files = Vec::new();
        walk(dir, "", &mut files).with_context(|| format!("cannot read {}", dir.display()))?;
        Self::new(files)
    }

    /// The skills `files` make up, each keyed `{skill}/{path}`.
    pub fn new(files: impl IntoIterator<Item = (String, Vec<u8>)>) -> Result<Self> {
        let mut skills: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
        for (key, bytes) in files {
            let Some((skill, path)) = key.split_once('/') else {
                bail!("{key} is not inside a skill's directory");
            };
            skills
                .entry(skill.to_owned())
                .or_default()
                .insert(path.to_owned(), bytes);
        }
        let mut out = Self::default();
        for (name, files) in skills {
            let skill = skill(&name, &files).with_context(|| format!("skill {name}"))?;
            out.index.push(skill);
            for bytes in files.into_values() {
                out.content.extend_from_slice(&bytes);
            }
        }
        Ok(out)
    }
}

fn walk(dir: &Path, prefix: &str, files: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .with_context(|| format!("{} is not UTF-8", entry.path().display()))?;
        if name.starts_with('.') {
            continue;
        }
        let key = format!("{prefix}{name}");
        let path = entry.path();
        if fs::metadata(&path)?.is_dir() {
            walk(&path, &format!("{key}/"), files)?;
        } else if !prefix.is_empty() {
            let bytes =
                fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            files.push((key, bytes));
        }
    }
    Ok(())
}

fn skill(name: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<Skill> {
    ensure!(
        name.len() <= MAX_NAME
            && !name.is_empty()
            && name.split('-').all(|part| !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())),
        "a skill's name is 1 to {MAX_NAME} lowercase letters, digits and single hyphens between them"
    );
    ensure!(
        files.len() <= MAX_FILES,
        "holds {} files, more than {MAX_FILES}",
        files.len()
    );
    let size: u64 = files.values().map(|bytes| bytes.len() as u64).sum();
    ensure!(
        size <= MAX_BYTES,
        "holds {size} bytes, more than {MAX_BYTES}"
    );
    let text = files
        .get(SKILL_FILE)
        .with_context(|| format!("has no {SKILL_FILE}"))?;
    let text = std::str::from_utf8(text).with_context(|| format!("{SKILL_FILE} is not UTF-8"))?;
    let frontmatter = frontmatter(text)?;
    ensure!(
        frontmatter.get("name").and_then(Value::as_str) == Some(name),
        "{SKILL_FILE}'s `name` is not its directory's name, {name}"
    );
    ensure!(
        frontmatter
            .get("description")
            .and_then(Value::as_str)
            .is_some_and(|description| !description.trim().is_empty()),
        "{SKILL_FILE} has no `description`"
    );
    Ok(Skill {
        name: name.to_owned(),
        frontmatter,
        files: files
            .iter()
            .map(|(path, bytes)| File {
                path: path.clone(),
                digest: digest::of(bytes),
                size: bytes.len() as u64,
            })
            .collect(),
    })
}

/// The YAML between `text`'s opening `---` line and the next, as JSON.
fn frontmatter(text: &str) -> Result<Map<String, Value>> {
    let mut lines = text.split_inclusive('\n');
    ensure!(
        lines.next().map(str::trim_end) == Some("---"),
        "{SKILL_FILE} does not open with `---` frontmatter"
    );
    let mut yaml = String::new();
    for line in lines {
        if line.trim_end() == "---" {
            return match serde_norway::from_str(&yaml)
                .with_context(|| format!("{SKILL_FILE}'s frontmatter is not YAML"))?
            {
                Value::Object(map) => Ok(map),
                _ => bail!("{SKILL_FILE}'s frontmatter is not a mapping"),
            };
        }
        yaml.push_str(line);
    }
    bail!("{SKILL_FILE}'s frontmatter has no closing `---`")
}
