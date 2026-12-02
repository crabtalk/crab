use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Secrets a person gets together from one provider, such as a GitHub OAuth
/// app's client ID and secret.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Credential {
    /// What the person sets up, as `GitHub OAuth app`.
    pub title: String,
    /// How to get its secrets, in Markdown.
    #[serde(default)]
    pub guide: String,
    /// Values the person enters at the provider, each label by key. A secret
    /// request gives each value, since they differ per product.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub copy: BTreeMap<String, String>,
    /// The hosts its secrets may be sent to, each named in full.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// Whether the service is called with its secrets unset. A header naming
    /// an unset one is left off the request; a body naming one is refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// In the order the person sets them.
    pub secrets: Vec<CredentialSecret>,
    /// The Google OAuth scopes asked for when the person connects Google. Its
    /// one secret then holds an access token, which the host sends as
    /// `Authorization: Bearer` on every request to its hosts that carries no
    /// `Authorization` of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub google: Vec<String>,
}

impl Credential {
    pub const HOSTS_MAX: usize = 16;
    /// What every Google scope a credential asks for starts with.
    pub const GOOGLE_SCOPE: &str = "https://www.googleapis.com/auth/";
    /// The domain every host of a Google credential is under.
    pub const GOOGLE_HOSTS: &str = ".googleapis.com";

    /// A Google credential: `scopes`, sent to `hosts`, its secret named after
    /// the credential's `id` in capitals.
    pub fn google(
        id: &str,
        title: String,
        hosts: Vec<String>,
        optional: bool,
        scopes: Vec<String>,
    ) -> Self {
        Self {
            title,
            guide: String::new(),
            copy: BTreeMap::new(),
            hosts,
            optional,
            secrets: vec![CredentialSecret {
                name: id.to_ascii_uppercase(),
                label: "Google access token".into(),
                masked: true,
                pattern: None,
            }],
            google: scopes,
        }
    }

    /// Refused when a Google credential asks for no scope or one outside
    /// [`Self::GOOGLE_SCOPE`], names a host outside [`Self::GOOGLE_HOSTS`], or
    /// holds other than its one secret, a guide or values to copy.
    pub fn check_google(&self) -> Result<(), String> {
        if self.google.is_empty() {
            return Ok(());
        }
        if let Some(scope) = self.google.iter().find(|scope| {
            scope
                .strip_prefix(Self::GOOGLE_SCOPE)
                .is_none_or(|rest| rest.is_empty() || rest.contains(char::is_whitespace))
        }) {
            return Err(format!(
                "{scope:?} is not a Google scope, as `{}webmasters.readonly`",
                Self::GOOGLE_SCOPE
            ));
        }
        if let Some(host) = self
            .hosts
            .iter()
            .find(|host| !host.ends_with(Self::GOOGLE_HOSTS))
        {
            return Err(format!(
                "{host} is not under googleapis.com; a Google access token is sent only there"
            ));
        }
        if self.secrets.len() != 1 || !self.guide.is_empty() || !self.copy.is_empty() {
            return Err("a Google credential takes no `secrets`, `guide` or `copy`".into());
        }
        Ok(())
    }

    pub fn check_hosts(hosts: &[String]) -> Result<(), String> {
        if hosts.len() > Self::HOSTS_MAX {
            return Err(format!(
                "a secret is sent to at most {} hosts",
                Self::HOSTS_MAX
            ));
        }
        if let Some(host) = hosts.iter().find(|host| !Self::host(host)) {
            return Err(format!(
                "{host:?} is not a host named in full, as `api.example.com`: no scheme, port, path or `*`"
            ));
        }
        if let Some((_, host)) = hosts
            .iter()
            .enumerate()
            .find(|(at, host)| hosts[..*at].contains(host))
        {
            return Err(format!("{host} is given twice"));
        }
        Ok(())
    }

    /// Whether `host` names one host in full: lowercase ASCII letters, digits,
    /// `-` and `.`, with no pattern, port or scheme.
    pub fn host(host: &str) -> bool {
        !host.is_empty()
            && host.len() <= 253
            && !host.starts_with(['.', '-'])
            && !host.ends_with(['.', '-'])
            && !host.contains("..")
            && host
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
    }
}

/// One secret of a [`Credential`].
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialSecret {
    pub name: String,
    /// What the provider calls it, as `Client ID`; the name when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Whether the entry field hides the value while it is typed.
    #[serde(default = "masked")]
    pub masked: bool,
    /// A regular expression a value must match; one that does not is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

fn masked() -> bool {
    true
}
