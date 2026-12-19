//! What a service says it is, read from its image's [`ABI_SECTION`],
//! [`SERVICE_SECTION`] and [`KITS_SECTION`].

use crate::{
    Access, DEFAULT_BUFFER, Http, Image, ToolSpec,
    credential::{Credential, CredentialSecret},
    events::Source,
    host,
    logo::Logo,
    skill::Skill,
};
use anyhow::{Context, Result, bail};
use berm_abi::{
    self as abi, ABI_SECTION, ABI_VERSION, KITS_SECTION, MIN_ABI_VERSION, SERVICE_SECTION,
    SKILLS_SECTION, secrets::Id,
};
use regex::Regex;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    str::FromStr,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub remix: bool,
    /// The package it was built from.
    #[serde(default)]
    pub name: String,
    /// The package's version when it was built.
    #[serde(default)]
    pub version: String,
    /// The `berm-lang` version it was built with.
    #[serde(default)]
    pub lang: String,
    /// The host calls its image imports, sorted.
    #[serde(default)]
    pub imports: Vec<String>,
    /// The ABI version its records name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abi_version: Option<u32>,
    /// The package's `description`, `homepage` and `repository` from its
    /// `Cargo.toml`.
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub homepage: String,
    #[serde(default)]
    pub repository: String,
    /// The Markdown file `readme` names in its `crab.toml`.
    #[serde(default)]
    pub readme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<Logo>,
    /// The skills its [`berm_abi::SKILLS_SECTION`] holds the files of, by
    /// name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<Skill>,
    /// By name.
    pub tools: Vec<ToolSpec>,
    #[serde(default)]
    pub crons: BTreeMap<String, String>,
    /// The most bytes a call's arguments, and a tool's result, may hold. The
    /// host refuses arguments past it and fails a result past it.
    #[serde(default = "default_buffer")]
    pub buffer: usize,
    /// What this service reaches for once it runs, its kits' declarations
    /// included.
    ///
    /// Resolved wherever the image lands; nothing here is fetched or
    /// installed, and a name nothing answers to is reported, not refused.
    #[serde(default, deserialize_with = "Deps::deserialize")]
    pub deps: Deps,
    /// The typed logs it emits, by name.
    #[serde(default)]
    pub events: Vec<EventSpec>,
    /// The SQLite database it keeps, when it keeps one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<Database>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_storage: Option<Database>,
    /// Default reservation for a new deployment, in bytes.
    #[serde(default = "host::database_size")]
    pub database_size: u64,
    /// The kits it links, by name.
    #[serde(default)]
    pub kits: Vec<Kit>,
}

/// The [`SERVICE_SECTION`] the build appends: the service's own declarations,
/// from its package and its `crab.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceRecord {
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub remix: bool,
    /// The package it was built from. Each tool record names it.
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// The `berm-lang` version it was built with.
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub homepage: String,
    #[serde(default)]
    pub repository: String,
    #[serde(default)]
    pub readme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<Logo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<Skill>,
    pub buffer: usize,
    #[serde(default, deserialize_with = "Deps::deserialize")]
    pub deps: Deps,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub credential_hosts: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<Database>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_storage: Option<Database>,
    /// Default reservation for a new deployment, in bytes.
    #[serde(default = "host::database_size")]
    pub database_size: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crons: BTreeMap<String, String>,
}

/// A tool's compiled declaration in the ABI section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolRecord {
    #[serde(flatten)]
    pub spec: ToolSpec,
    #[serde(default)]
    pub access: Access,
}

impl ToolRecord {
    /// The tool as an accepted image declared it, checked by its deploy.
    fn accepted(self) -> ToolSpec {
        let mut tool = self.spec;
        tool.set_access(Some(self.access));
        tool
    }
}

impl TryFrom<ToolRecord> for ToolSpec {
    type Error = anyhow::Error;
    fn try_from(record: ToolRecord) -> Result<Self> {
        let mut tool = record.spec;
        if tool.cron || tool.webhook.is_some() {
            anyhow::ensure!(
                record.access == Access::Internal,
                "host-triggered tool {} must be internal",
                tool.name
            );
        }
        tool.set_access(Some(record.access));
        tool.check_declaration()?;
        Ok(tool)
    }
}

/// A library crate a service links that has a `crab.toml` of its own: its
/// declarations, as one entry of the [`KITS_SECTION`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kit {
    /// The kit's package.
    pub name: String,
    /// The kit's ID from its `crab.toml`, which its applied migrations are kept
    /// under. Present on a kit with a `database`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The package's version when the service was built.
    #[serde(default)]
    pub version: String,
    #[serde(default, deserialize_with = "Deps::deserialize")]
    pub deps: Deps,
    /// The tables it keeps in the service's database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<Database>,
}

/// A service's own SQLite database: the migrations that build it, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Database {
    pub migrations: Vec<Migration>,
}

/// One sequence of migrations a database is built by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sequence {
    /// What its applied migrations are kept under: a kit's id, or `""` for
    /// the service's own.
    pub kit: String,
    pub migrations: Vec<Migration>,
}

/// One migration. A host applies each once, in order, and refuses a service
/// whose migrations no longer begin with the ones it applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Migration {
    pub name: String,
    pub sql: String,
}

/// One typed log a service emits, from an `#[event]` struct. Emitted under the
/// topic `name`, its data the JSON `fields` describes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema for the log's data.
    pub fields: serde_json::Value,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deprecated: bool,
}

/// What a service reaches for once it runs, by kind.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deps {
    #[serde(default)]
    pub http: Http,
    /// Secrets it names in `{secret:NAME}`, which the host substitutes and
    /// the guest never holds. Every credential's secrets are among them.
    #[serde(default)]
    pub secrets: Vec<String>,
    /// Whether host-granted secret resources may be used in HTTP requests.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret_resources: bool,
    /// How a person gets its secrets, grouped by what they set up, by id. A
    /// secret is in one credential at most.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub credentials: BTreeMap<String, Credential>,
    /// Each var's value, read through `berm.var`, by name; an empty one a
    /// remix must set.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, String>,
}

impl Deps {
    /// The most vars one service declares.
    pub const VARS: usize = 32;
    /// The most bytes a var's value holds.
    pub const VAR_BYTES: usize = 4096;

    /// Whether `name` names a var: 1 to 64 ASCII letters, digits and `_`.
    pub fn var_name(name: &str) -> bool {
        (1..=64).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }

    pub fn check_secret_declarations(&self) -> Result<()> {
        if self
            .secrets
            .iter()
            .any(|name| Id::try_from(name.as_str()).is_ok())
        {
            bail!("Secret resource IDs cannot be declared as fixed secret names");
        }
        Ok(())
    }

    // Stored metadata may contain retired fields or pre-[http] syscall names.
    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct StoredHttp {
            fetch: Vec<String>,
        }

        #[derive(Deserialize)]
        struct Stored {
            #[serde(flatten)]
            deps: Deps,
            #[serde(default)]
            http: StoredHttp,
            #[serde(default)]
            syscalls: BTreeMap<String, Vec<String>>,
        }
        let Stored {
            mut deps,
            http,
            mut syscalls,
        } = Stored::deserialize(deserializer)?;
        deps.http.fetch = http.fetch;
        let legacy = Deps {
            http: Http {
                fetch: syscalls.remove(abi::HTTP_FETCH).unwrap_or_default(),
            },
            ..Deps::default()
        };
        deps.merge(&legacy, &BTreeMap::new())
            .map_err(Error::custom)?;
        Ok(deps)
    }

    /// Required secrets absent from `set`.
    pub fn unset(&self, set: &[String]) -> Vec<String> {
        self.grouped()
            .into_iter()
            .filter(|(_, credential)| !credential.optional)
            .flat_map(|(_, credential)| credential.secrets)
            .map(|secret| secret.name)
            .filter(|name| !set.contains(name))
            .collect()
    }

    /// Refuse setting `var` to `value`: a var `[vars]` does not declare, or
    /// a value past [`Deps::VAR_BYTES`].
    pub fn settable(&self, var: &str, value: &str) -> Result<()> {
        if !self.vars.contains_key(var) {
            bail!("{var} is not declared in [vars]");
        }
        if value.len() > Self::VAR_BYTES {
            bail!(
                "a var holds at most {} bytes, and {var}'s value is {}",
                Self::VAR_BYTES,
                value.len()
            );
        }
        Ok(())
    }

    /// The vars left empty, which a remix must set.
    pub fn unset_vars(&self) -> Vec<&str> {
        self.vars
            .iter()
            .filter(|(_, value)| value.is_empty())
            .map(|(name, _)| name.as_str())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.http.is_empty()
            && self.secrets.is_empty()
            && !self.secret_resources
            && self.vars.is_empty()
    }

    /// Add what `other` reaches that this does not. Refused when both declare
    /// a credential of one id, or one secret in two credentials.
    pub fn merge(&mut self, other: &Deps, hosts: &BTreeMap<String, Vec<String>>) -> Result<()> {
        let missing = |into: &mut Vec<String>, from: &[String]| {
            for item in from {
                if !into.contains(item) {
                    into.push(item.clone());
                }
            }
        };
        self.secret_resources |= other.secret_resources;
        missing(&mut self.secrets, &other.secrets);
        missing(&mut self.http.fetch, &other.http.fetch);
        for (id, credential) in &other.credentials {
            if self.credentials.contains_key(id) {
                bail!("credential {id} is declared twice");
            }
            if let Some(secret) = credential
                .secrets
                .iter()
                .find(|secret| self.credential_of(&secret.name).is_some())
            {
                bail!("secret {} is in two credentials", secret.name);
            }
            let mut credential = credential.clone();
            if let Some(hosts) = hosts.get(id) {
                if !credential.hosts.is_empty() {
                    bail!("credential {id} is declared twice");
                }
                credential.hosts.clone_from(hosts);
                missing(&mut self.http.fetch, hosts);
            }
            self.credentials.insert(id.clone(), credential);
        }
        Ok(())
    }

    /// Every credential, then each secret in none as a credential of its
    /// own, by the secret's name, with no title or guide.
    pub fn grouped(&self) -> Vec<(String, Credential)> {
        let alone = self
            .secrets
            .iter()
            .filter(|name| self.credential_of(name).is_none())
            .map(|name| {
                let credential = Credential {
                    title: String::new(),
                    guide: String::new(),
                    copy: BTreeMap::new(),
                    hosts: Vec::new(),
                    optional: false,
                    secrets: vec![CredentialSecret {
                        name: name.clone(),
                        label: String::new(),
                        masked: true,
                        pattern: None,
                    }],
                    google: Vec::new(),
                    oauth: None,
                };
                (name.clone(), credential)
            });
        self.credentials
            .iter()
            .map(|(id, credential)| (id.clone(), credential.clone()))
            .chain(alone)
            .collect()
    }

    /// Refused when `value` does not match the pattern a credential declares
    /// for `secret`. A secret no pattern covers takes any value.
    pub fn admits(&self, secret: &str, value: &str) -> Result<(), String> {
        if !self.secrets.iter().any(|name| name == secret) {
            return Err(format!("the manifest does not declare secret {secret}"));
        }
        let Some(declared) = self
            .credentials
            .values()
            .flat_map(|credential| &credential.secrets)
            .find(|declared| declared.name == secret)
        else {
            return Ok(());
        };
        let Some(pattern) = &declared.pattern else {
            return Ok(());
        };
        let compiled =
            Regex::new(pattern).map_err(|e| format!("{secret}'s pattern is not one: {e}"))?;
        match compiled.is_match(value) {
            true => Ok(()),
            false => {
                let label = match declared.label.is_empty() {
                    true => secret,
                    false => &declared.label,
                };
                Err(format!("{label} does not match {pattern}"))
            }
        }
    }

    /// The id of the credential `secret` is in, when it is in one.
    pub fn credential_of(&self, secret: &str) -> Option<&str> {
        self.credentials
            .iter()
            .find(|(_, credential)| credential.secrets.iter().any(|s| s.name == secret))
            .map(|(id, _)| id.as_str())
    }

    pub fn secret_hosts(&self, secret: &str) -> &[String] {
        self.credential_of(secret)
            .map_or(&[], |id| self.credentials[id].hosts.as_slice())
    }

    /// The secret of the OAuth credential sent to `host`, when one is.
    pub fn oauth_secret(&self, host: &str) -> Option<&str> {
        self.credentials
            .values()
            .find(|credential| {
                credential.is_oauth() && credential.hosts.iter().any(|to| to == host)
            })
            .and_then(|credential| credential.secrets.first())
            .map(|secret| secret.name.as_str())
    }

    /// Alias kept for callers checking OAuth-backed hosts.
    pub fn google_secret(&self, host: &str) -> Option<&str> {
        self.oauth_secret(host)
    }

    /// Whether `secret` is in an optional credential.
    pub fn optional(&self, secret: &str) -> bool {
        self.credential_of(secret)
            .is_some_and(|id| self.credentials[id].optional)
    }
}

impl fmt::Display for Deps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut items = Vec::new();
        if !self.http.fetch.is_empty() {
            items.push(format!("http fetch ({})", self.http.fetch.join(", ")));
        }
        items.extend(self.secrets.iter().map(|name| format!("secret {name}")));
        if self.secret_resources {
            items.push("runtime secret resources".into());
        }
        f.write_str(&items.join(", "))
    }
}

impl Manifest {
    /// Whether it keeps a database: its own, or a kit's tables.
    pub fn keeps_database(&self) -> bool {
        self.database.is_some() || self.kits.iter().any(|kit| kit.database.is_some())
    }

    pub fn accepts_database_size(&self, size: u64) -> bool {
        (host::MIN_DATABASE_SIZE..=host::MAX_DATABASE_SIZE).contains(&size)
            || (size == 0
                && self.caller_storage.is_some()
                && !self.keeps_database()
                && !self
                    .imports
                    .iter()
                    .any(|name| matches!(name.as_str(), abi::GET | abi::SET | abi::DELETE)))
    }

    /// Each sequence of migrations its database is built by, under the name
    /// its applied migrations are kept by: each kit's under the kit's, in
    /// name order, then its own under `""`.
    pub fn migrations(&self) -> Vec<Sequence> {
        let kits = self.kits.iter().filter_map(|kit| {
            let database = kit.database.as_ref()?;
            Some(Sequence {
                kit: kit.id.clone()?,
                migrations: database.migrations.clone(),
            })
        });
        let own = self.database.iter().map(|database| Sequence {
            kit: String::new(),
            migrations: database.migrations.clone(),
        });
        kits.chain(own).collect()
    }

    /// Refuse a manifest with no tools, naming a kit twice,
    /// with a kit keeping tables and declaring no id, or
    /// with an id empty or named twice.
    fn checked(self) -> Result<Self> {
        if self.tools.is_empty() {
            bail!("service declares no tools");
        }
        if !self.accepts_database_size(self.database_size) {
            bail!("default database size is outside the host limits");
        }
        for tool in &self.tools {
            tool.check_declaration()?;
            tool.validator()
                .transpose()
                .with_context(|| format!("tool {}'s parameters", tool.name))?;
        }
        self.deps.check_secret_declarations()?;
        for (id, credential) in &self.deps.credentials {
            if credential.hosts.is_empty()
                && !self.tools.iter().any(|tool| {
                    tool.webhook.is_some()
                        && ToolSpec::signing_credential(&tool.name) == *id
                        && self.deps.credentials[id] == tool.webhook.unwrap().credential(&tool.name)
                })
            {
                bail!("credential `{id}` needs `hosts`: the hosts its secrets are sent to.");
            }
            Credential::check_hosts(&credential.hosts)
                .and_then(|()| credential.check_oauth())
                .map_err(|why| anyhow::anyhow!("credential `{id}`: {why}"))?;
        }
        let mut event_names = BTreeSet::new();
        for tool in self.tools.iter().filter(|tool| tool.events.is_some()) {
            let source =
                Source::try_from(tool).with_context(|| format!("event source {}", tool.name))?;
            if !event_names.insert(source.definition.name) {
                bail!("event sources must have distinct names");
            }
        }
        for name in self.crons.keys() {
            if !self
                .tools
                .iter()
                .any(|tool| tool.name == *name && tool.cron)
            {
                bail!("crons names {name}, which is not a cron tool");
            }
        }
        for (at, kit) in self.kits.iter().enumerate() {
            if self.kits[..at].iter().any(|seen| seen.name == kit.name) {
                bail!("service manifest names kit {} twice", kit.name);
            }
            if kit.database.is_some() && kit.id.is_none() {
                bail!("kit {} keeps tables and declares no id", kit.name);
            }
            if let Some(id) = &kit.id {
                if id.is_empty() {
                    bail!("kit {} has an empty migration id", kit.name);
                }
                if self.kits[..at]
                    .iter()
                    .any(|seen| seen.id.as_ref() == Some(id))
                {
                    bail!("kits {} and another keep migrations under {id}", kit.name);
                }
            }
        }
        Ok(self)
    }
}

/// What an image claims to be, read without compiling or running it.
///
/// Tool declarations come from the ABI records.
/// Refused when the image has no [`SERVICE_SECTION`], which a bare
/// `cargo build` leaves out; when it declares no tools; when a tool record was
/// compiled in a crate other than the service's; when the service record
/// names a tool the image lacks, or gives a cron or webhook tool
/// access; and
/// when it names a kit twice.
impl TryFrom<&[u8]> for Manifest {
    type Error = anyhow::Error;

    fn try_from(image: &[u8]) -> Result<Self> {
        Self::read(image, true)
    }
}

impl Manifest {
    /// An image a host already accepted, read to run it. A record kind or
    /// field this host doesn't know is skipped, and nothing a deploy checks
    /// is checked again.
    pub fn accepted(image: &[u8]) -> Result<Self> {
        Self::read(image, false)
    }

    /// An image a host deployed before, read to deploy again: as
    /// [`Manifest::accepted`] reads it, refused unless its ABI version is one
    /// from [`MIN_ABI_VERSION`] to [`ABI_VERSION`].
    pub fn retained(image: &[u8]) -> Result<Self> {
        let manifest = Self::accepted(image)?;
        match manifest.abi_version {
            Some(version) if (MIN_ABI_VERSION..=ABI_VERSION).contains(&version) => Ok(manifest),
            version => Err(UnspokenAbi(version).into()),
        }
    }

    /// `image`'s manifest, with every check a deploy makes when `deploying`.
    fn read(image: &[u8], deploying: bool) -> Result<Self> {
        let image = Image(image);
        let [abi, service, kits, content] =
            image.sections([ABI_SECTION, SERVICE_SECTION, KITS_SECTION, SKILLS_SECTION])?;
        let abi = abi.unwrap_or_default();
        let abi =
            str::from_utf8(abi).with_context(|| format!("service's {ABI_SECTION} is not UTF-8"))?;
        let mut tools = Vec::new();
        let mut events = Vec::new();
        let mut abi_version = None;
        for record in serde_json::Deserializer::from_str(abi).into_iter::<serde_json::Value>() {
            let record =
                record.with_context(|| format!("service's {ABI_SECTION} is not valid JSON"))?;
            abi_version = abi_version.or_else(|| version_of(&record));
            let kind = |key: &str| record.get(key).is_some();
            if deploying && (kind("tool") || kind("abi_version")) {
                versioned(&record)?;
            }
            if kind("tool") {
                let ToolEntry { tool, krate, .. } = match decode(record, deploying, ABI_SECTION) {
                    Ok(entry) => entry,
                    Err(error) if deploying => return Err(error),
                    Err(_) => continue,
                };
                if deploying {
                    tools.push((ToolSpec::try_from(*tool)?, krate));
                } else {
                    tools.push((tool.accepted(), krate));
                }
            } else if kind("event") {
                match decode::<EventEntry>(record, deploying, ABI_SECTION) {
                    Ok(EventEntry { event }) => events.push(event),
                    Err(error) if deploying => return Err(error),
                    Err(_) => {}
                }
            } else if deploying {
                bail!("service's {ABI_SECTION} holds a record this host doesn't know");
            }
        }

        let service = service.with_context(|| {
            format!("service has no {SERVICE_SECTION} section, which `crab build` appends")
        })?;
        let service: serde_json::Value = serde_json::from_slice(service)
            .with_context(|| format!("service's {SERVICE_SECTION} is not valid"))?;
        let service: ServiceRecord = decode(service, deploying, SERVICE_SECTION)?;
        let kits: Vec<Kit> = match kits {
            Some(kits) => serde_json::from_slice(kits)
                .with_context(|| format!("service's {KITS_SECTION} is not valid"))?,
            None => Vec::new(),
        };

        let tools = tools.into_iter().map(|(tool, krate)| {
            if deploying && krate != service.name { bail!("tool {:?} was compiled in {krate}, not in the service {}; a kit carries no tools", tool.name, service.name); }
            Ok(tool)
        }).collect::<Result<Vec<_>>>()?;

        let ServiceRecord {
            public,
            remix,
            name,
            version,
            lang,
            description,
            homepage,
            repository,
            readme,
            logo,
            skills,
            buffer,
            mut deps,
            credential_hosts,
            database,
            caller_storage,
            database_size,
            crons,
        } = service;
        let content = content.map_or(0, <[u8]>::len) as u64;
        let indexed: u64 = skills
            .iter()
            .flat_map(|skill| &skill.files)
            .map(|file| file.size)
            .sum();
        if deploying && content != indexed {
            bail!("service's {SKILLS_SECTION} holds {content} bytes; its skills list {indexed}");
        }
        for tool in tools
            .iter()
            .filter(|tool| deploying && tool.webhook.is_some())
        {
            for name in deps
                .credentials
                .keys()
                .chain(deps.secrets.iter())
                .chain(credential_hosts.keys())
                .chain(
                    kits.iter()
                        .flat_map(|kit| kit.deps.credentials.keys().chain(kit.deps.secrets.iter())),
                )
            {
                tool.check_signing_name(name)?;
            }
        }
        let own_credentials = deps.credentials.keys().cloned().collect::<Vec<_>>();
        for kit in &kits {
            for (id, credential) in kit.deps.credentials.iter().filter(|_| deploying) {
                if own_credentials.contains(id) {
                    bail!(
                        "credential `{id}` is declared by kit `{}`; set only `hosts`.",
                        kit.name
                    );
                }
                if credential.hosts.is_empty() && credential_hosts.get(id).is_none_or(Vec::is_empty)
                {
                    bail!(
                        "credential `{id}` from kit `{}` needs `hosts`; add `[credentials.{id}] hosts = [...]` to your crab.toml.",
                        kit.name
                    );
                }
            }
            let merged = deps
                .merge(&kit.deps, &credential_hosts)
                .with_context(|| format!("linking kit {}", kit.name));
            if deploying {
                merged?;
            }
        }
        for id in credential_hosts.keys().filter(|_| deploying) {
            if !kits.iter().any(|kit| kit.deps.credentials.contains_key(id)) {
                bail!("credential `{id}` has no title or secrets, and no linked kit declares it.");
            }
        }
        let signing = deps.add_signing(&tools);
        if deploying {
            signing?;
        }
        let mut manifest = Manifest {
            public,
            remix,
            name,
            version,
            lang,
            imports: image.imports()?,
            abi_version,
            description,
            homepage,
            repository,
            readme,
            logo,
            skills,
            tools,
            crons,
            buffer,
            deps,
            events,
            database,
            caller_storage,
            database_size,
            kits,
        };
        manifest.tools.sort_by(|a, b| a.name.cmp(&b.name));
        manifest.events.sort_by(|a, b| a.name.cmp(&b.name));
        if deploying {
            manifest.checked()
        } else {
            Ok(manifest)
        }
    }
}

/// A manifest as JSON, as [`Manifest`] serializes it: what a registry carries
/// beside the image.
impl FromStr for Manifest {
    type Err = anyhow::Error;

    fn from_str(json: &str) -> Result<Self> {
        let manifest: Manifest =
            serde_json::from_str(json).context("service manifest is not valid JSON")?;
        manifest.checked()
    }
}

/// Refuse a record whose `abi_version` isn't [`ABI_VERSION`], or that carries
/// none.
fn versioned(record: &serde_json::Value) -> Result<()> {
    match version_of(record) {
        Some(ABI_VERSION) => Ok(()),
        version => Err(UnspokenAbi(version).into()),
    }
}

/// The `abi_version` a record names.
fn version_of(record: &serde_json::Value) -> Option<u32> {
    record
        .get("abi_version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|version| u32::try_from(version).ok())
}

/// An image refused at deploy for an ABI version other than [`ABI_VERSION`],
/// or for carrying none.
#[derive(Debug)]
pub struct UnspokenAbi(pub Option<u32>);

impl fmt::Display for UnspokenAbi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(version) => write!(
                f,
                "service was built against ABI version {version}, and this host deploys version {ABI_VERSION}; rebuild it with this crab"
            ),
            None => write!(
                f,
                "service was built with no ABI version; rebuild it with this crab"
            ),
        }
    }
}

impl std::error::Error for UnspokenAbi {}

fn default_buffer() -> usize {
    DEFAULT_BUFFER
}

/// A tool's record in the [`ABI_SECTION`], naming the package it was
/// compiled in.
#[derive(Deserialize)]
struct ToolEntry {
    tool: Box<ToolRecord>,
    /// Checked by [`versioned`] on the raw record, before decoding.
    #[serde(default, rename = "abi_version")]
    _abi_version: Option<u32>,
    #[serde(rename = "crate")]
    krate: String,
}

/// An event's record in the [`ABI_SECTION`].
#[derive(Deserialize)]
struct EventEntry {
    event: EventSpec,
}

/// `value` read as `T`, refused when `deploying` and it holds a field `T`
/// doesn't know, which an image built by a newer crab carries.
fn decode<T: DeserializeOwned>(
    value: serde_json::Value,
    deploying: bool,
    section: &str,
) -> Result<T> {
    let mut unknown = None;
    let decoded: T = serde_ignored::deserialize(value, |path| {
        unknown.get_or_insert_with(|| path.to_string());
    })
    .with_context(|| format!("service's {section} is not valid"))?;
    if deploying && let Some(path) = unknown {
        bail!(
            "service's {section} declares `{path}`, which this host doesn't know; build it with this host's crab"
        );
    }
    Ok(decoded)
}
