use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, str::FromStr};

/// An OAuth provider CrabTalk connects an account with on a service's behalf.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OAuthProvider {
    Google,
    Cloudflare,
}

impl OAuthProvider {
    /// What every Google scope a credential asks for starts with.
    pub const GOOGLE_SCOPE: &str = "https://www.googleapis.com/auth/";
    /// The domain every host of a Google credential is under.
    pub const GOOGLE_HOSTS: &str = ".googleapis.com";
    /// The one host a Cloudflare credential's access token is sent to.
    pub const CLOUDFLARE_HOST: &str = "api.cloudflare.com";

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Cloudflare => "cloudflare",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Cloudflare => "Cloudflare",
        }
    }

    pub const fn token_label(self) -> &'static str {
        match self {
            Self::Google => "Google access token",
            Self::Cloudflare => "Cloudflare access token",
        }
    }

    pub fn check_scope(self, scope: &str) -> Result<(), String> {
        match self {
            Self::Google => {
                if scope
                    .strip_prefix(Self::GOOGLE_SCOPE)
                    .is_none_or(|rest| rest.is_empty() || rest.contains(char::is_whitespace))
                {
                    return Err(format!(
                        "{scope:?} is not a Google scope, as `{}webmasters.readonly`",
                        Self::GOOGLE_SCOPE
                    ));
                }
            }
            Self::Cloudflare => {
                if scope.is_empty() || scope.contains(char::is_whitespace) {
                    return Err(format!(
                        "{scope:?} is not a Cloudflare scope, as `zone:read`"
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn check_host(self, host: &str) -> Result<(), String> {
        match self {
            Self::Google => {
                if !host.ends_with(Self::GOOGLE_HOSTS) {
                    return Err(format!(
                        "{host} is not under googleapis.com; a Google access token is sent only there"
                    ));
                }
            }
            Self::Cloudflare => {
                if host != Self::CLOUDFLARE_HOST {
                    return Err(format!(
                        "{host} is not {}; a Cloudflare access token is sent only there",
                        Self::CLOUDFLARE_HOST
                    ));
                }
            }
        }
        Ok(())
    }
}

impl fmt::Display for OAuthProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for OAuthProvider {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "google" => Ok(Self::Google),
            "cloudflare" => Ok(Self::Cloudflare),
            other => Err(format!("unknown OAuth provider {other:?}")),
        }
    }
}

/// An OAuth connection a credential asks for: its provider and the scopes
/// requested on consent.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuth {
    pub provider: OAuthProvider,
    pub scopes: Vec<String>,
}

/// Secrets a person gets together from one provider, such as a GitHub OAuth
/// app's client ID and secret.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Legacy Google OAuth scopes from manifests built before `oauth`. Kept
    /// for compatibility with deployed images; prefer `oauth`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub google: Vec<String>,
    /// OAuth provider and scopes asked for when the person connects an
    /// account. Its one secret holds an access token, which the host sends as
    /// `Authorization: Bearer` on every request to its hosts that carries no
    /// `Authorization` of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuth>,
}

impl Credential {
    pub const HOSTS_MAX: usize = 16;
    /// What every Google scope a credential asks for starts with.
    pub const GOOGLE_SCOPE: &str = OAuthProvider::GOOGLE_SCOPE;
    /// The domain every host of a Google credential is under.
    pub const GOOGLE_HOSTS: &str = OAuthProvider::GOOGLE_HOSTS;

    /// An OAuth credential for `provider`: `scopes`, sent to `hosts`, its
    /// secret named after the credential's `id` in capitals.
    pub fn oauth(
        id: &str,
        title: String,
        hosts: Vec<String>,
        optional: bool,
        provider: OAuthProvider,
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
                label: provider.token_label().into(),
                masked: true,
                pattern: None,
            }],
            google: Vec::new(),
            oauth: Some(OAuth { provider, scopes }),
        }
    }

    /// A Google credential: `scopes`, sent to `hosts`, its secret named after
    /// the credential's `id` in capitals.
    pub fn google(
        id: &str,
        title: String,
        hosts: Vec<String>,
        optional: bool,
        scopes: Vec<String>,
    ) -> Self {
        Self::oauth(id, title, hosts, optional, OAuthProvider::Google, scopes)
    }

    /// The OAuth provider and scopes this credential asks for, reading both
    /// `oauth` and legacy `google`.
    pub fn oauth_spec(&self) -> Option<(OAuthProvider, &[String])> {
        if let Some(oauth) = &self.oauth {
            Some((oauth.provider, oauth.scopes.as_slice()))
        } else if !self.google.is_empty() {
            Some((OAuthProvider::Google, self.google.as_slice()))
        } else {
            None
        }
    }

    /// Whether this credential is filled by connecting an OAuth account.
    pub fn is_oauth(&self) -> bool {
        self.oauth_spec().is_some()
    }

    /// Refused when an OAuth credential declares both `oauth` and `google`,
    /// asks for no scope or one its provider refuses, names a host outside its
    /// provider's API, or holds other than its one secret, a guide or values
    /// to copy.
    pub fn check_oauth(&self) -> Result<(), String> {
        if self.oauth.is_some() && !self.google.is_empty() {
            return Err("an OAuth credential sets either `oauth` or `google`, not both".into());
        }
        let Some((provider, scopes)) = self.oauth_spec() else {
            return Ok(());
        };
        if scopes.is_empty() {
            return Err(format!(
                "a {} credential asks for at least one scope",
                provider.label()
            ));
        }
        for scope in scopes {
            provider.check_scope(scope)?;
        }
        for host in &self.hosts {
            provider.check_host(host)?;
        }
        if self.secrets.len() != 1 || !self.guide.is_empty() || !self.copy.is_empty() {
            return Err(format!(
                "a {} credential takes no `secrets`, `guide` or `copy`",
                provider.label()
            ));
        }
        Ok(())
    }

    /// Alias kept for callers validating Google or generalized OAuth credentials.
    pub fn check_google(&self) -> Result<(), String> {
        self.check_oauth()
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
