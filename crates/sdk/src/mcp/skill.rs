//! MCP's skills extension (SEP-2640): its wire types, the URIs skills are
//! read at, and CrabTalk's own skills, crab's `skills/`, as this revision
//! carries them.

use berm_api::skill::{Skill, Skills};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::OnceLock;

/// The extension's ID in a server's `capabilities.extensions`.
pub const EXTENSION: &str = "io.modelcontextprotocol/skills";
pub const LIST: &str = "skills/list";
pub const GET: &str = "skills/get";

/// The scheme a server's own skills are read at: `skill://{skill}/{path}`.
pub const SCHEME: &str = "skill://";

/// The `resultType` of every answer.
const COMPLETE: &str = "complete";

/// One skill as `skills/list` and `skills/get` answer it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Its `SKILL.md`'s URI.
    pub uri: String,
    pub frontmatter: Map<String, Value>,
    /// Every file, `SKILL.md` among them.
    pub resources: Vec<Resource>,
}

/// One file of an [`Entry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource {
    pub uri: String,
    pub digest: String,
    pub size: u64,
}

impl Entry {
    /// `skill`'s entry, each file read at `{root}/{path}`.
    pub fn new(skill: &Skill, root: &str) -> Self {
        Self {
            uri: format!("{root}/{}", berm_api::skill::SKILL_FILE),
            frontmatter: skill.frontmatter.clone(),
            resources: skill
                .files
                .iter()
                .map(|file| Resource {
                    uri: format!("{root}/{}", file.path),
                    digest: file.digest.clone(),
                    size: file.size,
                })
                .collect(),
        }
    }
}

/// `skills/list`'s result. CrabTalk's servers list every skill on one page.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub result_type: String,
    pub skills: Vec<Entry>,
}

impl Listed {
    pub fn new(skills: Vec<Entry>) -> Self {
        Self {
            result_type: COMPLETE.to_owned(),
            skills,
        }
    }
}

/// `skills/get`'s params.
#[derive(Debug, Clone, Deserialize)]
pub struct Get {
    pub uri: String,
}

/// `skills/get`'s result.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Got {
    pub result_type: String,
    pub skill: Entry,
}

impl Got {
    pub fn new(skill: Entry) -> Self {
        Self {
            result_type: COMPLETE.to_owned(),
            skill,
        }
    }
}

/// The root of a server's own skill `name`: `skill://{name}`.
pub fn root(name: &str) -> String {
    format!("{SCHEME}{name}")
}

/// The skill and file path a `skill://{skill}/{path}` URI names.
pub fn parse(uri: &str) -> Option<(&str, &str)> {
    uri.strip_prefix(SCHEME)?
        .split_once('/')
        .filter(|(skill, path)| !skill.is_empty() && !path.is_empty())
}

/// The MIME type a skill file is served as: Markdown for `.md`, plain text
/// for other UTF-8, and bytes otherwise.
pub fn mime(path: &str, bytes: &[u8]) -> &'static str {
    match std::str::from_utf8(bytes) {
        Ok(_) if path.ends_with(".md") => "text/markdown",
        Ok(_) => "text/plain",
        Err(_) => "application/octet-stream",
    }
}

/// CrabTalk's own skills.
pub fn own() -> &'static Skills {
    static OWN: OnceLock<Skills> = OnceLock::new();
    OWN.get_or_init(|| Skills {
        index: serde_json::from_slice(include_bytes!(concat!(env!("OUT_DIR"), "/skills.json")))
            .expect("the build writes the skills' index"),
        content: include_bytes!(concat!(env!("OUT_DIR"), "/skills.bin")).to_vec(),
    })
}

/// Every one of CrabTalk's own skills, as `skills/list` answers them.
pub fn listed() -> Listed {
    Listed::new(
        own()
            .index
            .iter()
            .map(|skill| Entry::new(skill, &root(&skill.name)))
            .collect(),
    )
}

/// The entry of CrabTalk's own skill whose `SKILL.md` is at `uri`.
pub fn got(uri: &str) -> Option<Got> {
    let (name, path) = parse(uri)?;
    let skill = own().index.iter().find(|skill| skill.name == name)?;
    (path == berm_api::skill::SKILL_FILE).then(|| Got::new(Entry::new(skill, &root(name))))
}
