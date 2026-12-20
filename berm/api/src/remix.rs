//! What a remix says in place of its image.

use crate::{Service, ToolSpec, skill::Skill};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most bytes a remix's own skill files hold together.
pub const SKILL_BYTES: usize = 1 << 20;

/// A remix's README, its tools' text and its own skills. A field left out
/// keeps the image's.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Text {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readme: Option<String>,
    /// By tool name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, ToolText>,
    /// Skills by name, each its files' text by path. One replaces the image's
    /// skill of its name whole; a skill left out keeps the image's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skills: BTreeMap<String, BTreeMap<String, String>>,
}

/// What an agent and a person read about one tool, in place of its image's.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompts: Option<Vec<String>>,
}

impl Text {
    /// Refused when it names a tool `manifest` lacks, text a tool declaration
    /// could not hold, or skills a build would refuse or past [`SKILL_BYTES`].
    #[cfg(feature = "yaml")]
    pub fn apply(&self, manifest: &mut crate::Manifest) -> Result<(), String> {
        self.skills()?;
        if let Some(readme) = &self.readme {
            manifest.readme.clone_from(readme);
        }
        for (name, text) in &self.tools {
            let tool = manifest
                .tools
                .iter_mut()
                .find(|tool| tool.name == *name)
                .ok_or_else(|| format!("{name}: the image has no such tool"))?;
            text.apply(tool);
            tool.check_declaration()
                .map_err(|error| format!("{name}: {error}"))?;
        }
        Ok(())
    }

    /// `service` with this text in place of its image's, for the tools it
    /// lists. `skills` is [`Text::skills`]' index, `None` when it refuses them.
    pub fn serve(&self, service: &mut Service, skills: Option<&[Skill]>) {
        if let Some(readme) = &self.readme {
            service.readme.clone_from(readme);
        }
        for tool in &mut service.tools {
            if let Some(text) = self.tools.get(&tool.name) {
                text.apply(tool);
            }
        }
        if let Some(skills) = skills {
            service
                .skills
                .retain(|skill| !self.skills.contains_key(&skill.name));
            service.skills.extend_from_slice(skills);
            service.skills.sort_by(|a, b| a.name.cmp(&b.name));
        }
    }

    /// Its skills, checked as a build checks a service's.
    #[cfg(feature = "yaml")]
    pub fn skills(&self) -> Result<crate::skill::Skills, String> {
        let size: usize = self
            .skills
            .values()
            .flat_map(BTreeMap::values)
            .map(String::len)
            .sum();
        if size > SKILL_BYTES {
            return Err(format!(
                "a remix's skills hold {size} bytes, more than {SKILL_BYTES}"
            ));
        }
        crate::skill::Skills::new(self.skills.iter().flat_map(|(name, files)| {
            files
                .iter()
                .map(move |(path, text)| (format!("{name}/{path}"), text.as_bytes().to_vec()))
        }))
        .map_err(|error| format!("{error:#}"))
    }

    /// The bytes of its skill `skill`'s file `path`: `None` for a skill it
    /// leaves to the image, `Some(None)` for a file its skill lacks.
    pub fn skill_file(&self, skill: &str, path: &str) -> Option<Option<Vec<u8>>> {
        let files = self.skills.get(skill)?;
        Some(files.get(path).map(|text| text.as_bytes().to_vec()))
    }
}

impl ToolText {
    fn apply(&self, tool: &mut ToolSpec) {
        if let Some(title) = &self.title {
            tool.title = Some(title.clone());
        }
        if let Some(description) = &self.description {
            tool.description.clone_from(description);
        }
        if let Some(prompts) = &self.prompts {
            tool.prompts.clone_from(prompts);
        }
    }
}
