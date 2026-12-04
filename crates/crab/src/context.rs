//! Where `crab` sends its calls: a named host, and for Cloud, the token and
//! the account it acts for. Kept in `~/.crab/contexts.toml`, or given by
//! [`TOKEN`] and the variables beside it, as CI does.

use crate::cmd::login;
use anyhow::{Context as _, Result, bail};
use crabtalk_sdk::client::{Client, Owner};
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{collections::BTreeMap, env, fs, path::PathBuf};

/// The context that is always there: the local host on this machine.
pub const DEFAULT: &str = "default";

/// Where `crab dev` listens by default, and the `default` context talks.
pub const LOCAL: &str = "127.0.0.1:7777";

/// The file, under `~/.crab`.
const FILE: &str = "contexts.toml";

/// The environment variable holding a Cloud API key. Set, and with no
/// `--context` given, it and [`ORG`] or [`USER`] are the context in use, on
/// [`HOST`] or [`login::CLOUD`].
pub const TOKEN: &str = "CRAB_TOKEN";
/// The org a [`TOKEN`] context acts for, by handle or id.
pub const ORG: &str = "CRAB_ORG";
/// The person a [`TOKEN`] context acts for, by handle or id.
pub const USER: &str = "CRAB_USER";
/// The Cloud a [`TOKEN`] context talks to.
pub const HOST: &str = "CRAB_HOST";

/// One target.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Context {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// The account a Cloud context acts for; a deploy goes to the account its
    /// `[image] name` names. A context without one is a local host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Owner>,
}

impl Context {
    /// The Cloud account `owner` names, a handle or id from an image name:
    /// this context's own account when it is that one, else an org.
    pub fn account(&self, owner: &str) -> Owner {
        self.owner
            .as_ref()
            .filter(|own| own.name() == owner || self.account_id.as_deref() == Some(owner))
            .cloned()
            .unwrap_or_else(|| Owner::Org(owner.to_owned()))
    }

    /// The Cloud whose rates price this context's calls: its host for a Cloud
    /// context, [`login::CLOUD`] for a local host.
    pub fn cloud(&self) -> Client {
        Client::new(match self.owner {
            Some(_) => self.host.clone(),
            None => login::CLOUD.to_owned(),
        })
    }
}

/// Every context but [`DEFAULT`], and which one is in use.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Contexts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    #[serde(default)]
    pub contexts: BTreeMap<String, Context>,
}

impl Contexts {
    /// What the file holds, or nothing when there is none.
    pub fn load() -> Result<Self> {
        let path = path()?;
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", path.display()));
            }
        };
        toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
    }

    pub fn save(&self) -> Result<()> {
        let path = path()?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        }
        fs::write(&path, toml::to_string(self)?)
            .with_context(|| format!("cannot write {}", path.display()))?;
        // It holds tokens.
        #[cfg(unix)]
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
            .with_context(|| format!("cannot restrict {}", path.display()))?;
        Ok(())
    }

    /// The context `name` names, or the one in use when `name` is `None`.
    pub fn get(&self, name: Option<&str>) -> Result<Context> {
        self.get_from(name, |key| env::var(key).ok())
    }

    /// [`Contexts::get`], reading the environment through `var`. With no
    /// `name`, a set [`TOKEN`] is the context in use.
    pub fn get_from(
        &self,
        name: Option<&str>,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Context> {
        if name.is_none()
            && let Some(token) = var(TOKEN).filter(|token| !token.trim().is_empty())
        {
            let owner = match (var(ORG), var(USER)) {
                (Some(org), _) => Owner::Org(org),
                (_, Some(user)) => Owner::User(user),
                _ => bail!("{TOKEN} is set: set {ORG} or {USER} to the account it acts for"),
            };
            return Ok(Context {
                host: var(HOST).unwrap_or_else(|| login::CLOUD.to_owned()),
                token: Some(token.trim().to_owned()),
                account_id: None,
                owner: Some(owner),
            });
        }
        let name = name.or(self.current.as_deref()).unwrap_or(DEFAULT);
        if name == DEFAULT {
            return Ok(Context {
                host: format!("http://{LOCAL}"),
                token: None,
                account_id: None,
                owner: None,
            });
        }
        match self.contexts.get(name) {
            Some(context) => Ok(context.clone()),
            None => bail!("no context named {name:?}; `crab context ls` lists them"),
        }
    }
}

/// `~/.crab`, where `crab` keeps its contexts and the local host's root.
pub fn dir() -> Result<PathBuf> {
    Ok(PathBuf::from(env::var("HOME").context("HOME is not set")?).join(".crab"))
}

fn path() -> Result<PathBuf> {
    Ok(dir()?.join(FILE))
}

impl From<Context> for Client {
    fn from(context: Context) -> Self {
        let client = Client::new(context.host);
        let client = match context.token {
            Some(token) => client.token(token),
            None => client,
        };
        match context.owner {
            Some(owner) => client.owner(owner),
            None => client,
        }
    }
}
