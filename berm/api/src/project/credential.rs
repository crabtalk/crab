use crate::{Credential, CredentialSecret};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    pub title: Option<String>,
    pub guide: Option<String>,
    pub copy: Option<BTreeMap<String, String>>,
    pub hosts: Option<Vec<String>>,
    pub optional: Option<bool>,
    pub secrets: Option<Vec<CredentialSecret>>,
    pub google: Option<Vec<String>>,
}
impl Declaration {
    pub fn hosts_only(&self) -> bool {
        self.hosts.is_some()
            && self.title.is_none()
            && self.guide.is_none()
            && self.copy.is_none()
            && self.optional.is_none()
            && self.secrets.is_none()
            && self.google.is_none()
    }

    /// Refused when it declares Google scopes beside `secrets`, a `guide`
    /// or values to `copy`.
    pub fn check_google(&self) -> Result<(), String> {
        match self.google.is_some()
            && (self.secrets.is_some() || self.guide.is_some() || self.copy.is_some())
        {
            true => Err("a Google credential takes no `secrets`, `guide` or `copy`".into()),
            false => Ok(()),
        }
    }

    /// The credential `id` declares.
    pub fn credential(&self, id: &str) -> Credential {
        let value = self.clone();
        let (title, hosts, optional) = (
            value.title.unwrap_or_default(),
            value.hosts.unwrap_or_default(),
            value.optional.unwrap_or_default(),
        );
        match value.google {
            Some(scopes) => Credential::google(id, title, hosts, optional, scopes),
            None => Credential {
                title,
                guide: value.guide.unwrap_or_default(),
                copy: value.copy.unwrap_or_default(),
                hosts,
                optional,
                secrets: value.secrets.unwrap_or_default(),
                google: Vec::new(),
            },
        }
    }
}
