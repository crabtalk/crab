//! What a remix says in place of its image.

use crate::{Manifest, Service, ToolSpec};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A remix's README and its tools' text. A field left out keeps the image's.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Text {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readme: Option<String>,
    /// By tool name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, ToolText>,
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
    /// Refused when it names a tool `manifest` lacks, or text a tool
    /// declaration could not hold.
    pub fn apply(&self, manifest: &mut Manifest) -> Result<(), String> {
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
    /// lists.
    pub fn serve(&self, service: &mut Service) {
        if let Some(readme) = &self.readme {
            service.readme.clone_from(readme);
        }
        for tool in &mut service.tools {
            if let Some(text) = self.tools.get(&tool.name) {
                text.apply(tool);
            }
        }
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
