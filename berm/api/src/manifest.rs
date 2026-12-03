//! What a service says it is, read from its image's [`ABI_SECTION`],
//! [`SERVICE_SECTION`] and [`KITS_SECTION`].

use crate::{
    Access, DEFAULT_BUFFER, Http, Image, ToolSpec,
    address::Address,
    credential::{Credential, CredentialSecret},
    events::Source,
    host,
    logo::Logo,
    skill::Skill,
    workflow::{
        config::{Config, Invalid, Spec},
        graph::Entry,
    },
};
use anyhow::{Context, Result, bail};
use berm_abi::{
    self as abi, ABI_SECTION, ABI_VERSION, KITS_SECTION, SERVICE_SECTION, SKILLS_SECTION,
    secrets::Id,
};
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    str::FromStr,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub abi_version: u32,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workflows: Vec<Spec>,
    #[serde(default)]
    pub crons: BTreeMap<String, String>,
    /// Services of the deployment's own account, by name, that call its
    /// owner-only tools as its owner: `[access] owner`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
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
#[serde(deny_unknown_fields)]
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
    pub workflows: BTreeMap<String, crate::project::Workflow>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crons: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
}

/// A tool's compiled declaration in the ABI section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolRecord {
    #[serde(flatten)]
    pub spec: ToolSpec,
    #[serde(default = "public_access")]
    pub access: Access,
}
fn public_access() -> Access {
    Access::Public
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

    /// The secret of the Google credential sent to `host`, when one is.
    pub fn google_secret(&self, host: &str) -> Option<&str> {
        self.credentials
            .values()
            .find(|credential| {
                !credential.google.is_empty() && credential.hosts.iter().any(|to| to == host)
            })
            .and_then(|credential| credential.secrets.first())
            .map(|secret| secret.name.as_str())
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

    /// Refuse a manifest of another ABI, with neither tools nor workflows, naming a kit twice,
    /// with a kit keeping tables and declaring no id, or
    /// with an id empty or named twice.
    fn checked(self) -> Result<Self> {
        versioned(self.abi_version)?;
        if self.tools.is_empty() && self.workflows.is_empty() {
            bail!("service declares no tools or workflows");
        }
        if !self.accepts_database_size(self.database_size) {
            bail!("default database size is outside the host limits");
        }
        for tool in &self.tools {
            tool.check_declaration()?;
        }
        let mut names = BTreeSet::new();
        for spec in &self.workflows {
            if !names.insert(&spec.entry.name) {
                return Err(
                    Invalid(anyhow::anyhow!("duplicate workflow {}", spec.entry.name)).into(),
                );
            }
            spec.check().map_err(Invalid::from)?;
            for node in &spec.entry.graph.nodes {
                if let crate::workflow::graph::Kind::Step { call, .. } = &node.kind
                    && let crate::workflow::graph::Target::Local { tool } = &call.target
                {
                    let target = self
                        .tools
                        .iter()
                        .find(|candidate| candidate.name == *tool)
                        .ok_or_else(|| {
                            Invalid(anyhow::anyhow!(
                                "{} targets missing local tool {tool}",
                                node.id
                            ))
                        })?;
                    call.check_schemas(&target.parameters, target.returns.as_ref())
                        .map_err(|error| {
                            Invalid(
                                error
                                    .context(format!("{} has an incompatible local call", node.id)),
                            )
                        })?;
                }
            }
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
                .and_then(|()| credential.check_google())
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
/// Tools and workflow declarations come from the ABI records.
/// Refused when the image has no [`SERVICE_SECTION`], which a bare
/// `cargo build` leaves out; when it declares neither tools nor workflows; when a tool record was
/// compiled in a crate other than the service's; when the service record
/// names a tool the image lacks, or gives a cron or webhook tool
/// access; and
/// when it names a kit twice.
impl TryFrom<&[u8]> for Manifest {
    type Error = anyhow::Error;

    fn try_from(image: &[u8]) -> Result<Self> {
        let image = Image(image);
        let abi = image.section(ABI_SECTION)?.unwrap_or_default();
        let abi =
            str::from_utf8(abi).with_context(|| format!("service's {ABI_SECTION} is not UTF-8"))?;
        let mut tools = Vec::new();
        let mut events = Vec::new();
        let mut workflows = Vec::new();
        for record in serde_json::Deserializer::from_str(abi).into_iter::<serde_json::Value>() {
            let record =
                record.with_context(|| format!("service's {ABI_SECTION} is not valid JSON"))?;
            if record.get("workflow").is_some() {
                let record: WorkflowRecord = serde_json::from_value(record).map_err(|error| {
                    Invalid(anyhow::anyhow!("invalid workflow record: {error}"))
                })?;
                versioned(record.abi_version).map_err(Invalid::from)?;
                workflows.push((record.workflow, record.config, record.krate));
                continue;
            }
            match serde_json::from_value::<AbiRecord>(record)
                .with_context(|| format!("service's {ABI_SECTION} is not valid"))?
            {
                AbiRecord::Event { event } => events.push(event),
                AbiRecord::Tool {
                    tool,
                    abi_version,
                    krate,
                } => {
                    versioned(abi_version)?;
                    tools.push((ToolSpec::try_from(*tool)?, krate));
                }
                AbiRecord::Service { abi_version } => {
                    versioned(abi_version)?;
                    bail!("service's {ABI_SECTION} holds a service record");
                }
            }
        }

        let service = image.section(SERVICE_SECTION)?.with_context(|| {
            format!("service has no {SERVICE_SECTION} section, which `crab build` appends")
        })?;
        let mut declarations: serde_json::Value = serde_json::from_slice(service)
            .with_context(|| format!("service's {SERVICE_SECTION} is not valid"))?;
        let workflows = (
            workflows,
            declarations
                .as_object_mut()
                .and_then(|record| record.remove("workflows")),
        );
        let mut service: ServiceRecord = serde_json::from_value(declarations)
            .with_context(|| format!("service's {SERVICE_SECTION} is not valid"))?;
        let (workflows, configured) = workflows;
        if let Some(configured) = configured {
            service.workflows = serde_json::from_value(configured).map_err(|error| {
                Invalid(anyhow::anyhow!("invalid workflow configuration: {error}"))
            })?;
        }
        let kits: Vec<Kit> = match image.section(KITS_SECTION)? {
            Some(kits) => serde_json::from_slice(kits)
                .with_context(|| format!("service's {KITS_SECTION} is not valid"))?,
            None => Vec::new(),
        };

        let tools = tools.into_iter().map(|(tool, krate)| {
            if krate != service.name { bail!("tool {:?} was compiled in {krate}, not in the service {}; a kit carries no tools", tool.name, service.name); }
            Ok(tool)
        }).collect::<Result<Vec<_>>>()?;

        let mut configured = std::mem::take(&mut service.workflows);
        let workflows = workflows
            .into_iter()
            .map(|(entry, mut config, krate)| {
                if krate != service.name {
                    return Err(Invalid(anyhow::anyhow!(
                        "workflow {} was compiled in {krate}, not {}",
                        entry.name,
                        service.name
                    ))
                    .into());
                }
                config.schedule = configured
                    .remove(&entry.name)
                    .and_then(|config| config.schedule);
                Ok(Spec { entry, config })
            })
            .collect::<Result<Vec<_>>>()?;
        if let Some(name) = configured.keys().next() {
            return Err(
                Invalid(anyhow::anyhow!("[schedules] names missing workflow {name}")).into(),
            );
        }
        image
            .check_workflow_exports(&workflows)
            .map_err(Invalid::from)?;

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
            workflows: _,
            crons,
            owners,
        } = service;
        for owner in &owners {
            Address::check_name(owner).context("[access] owner")?;
        }
        let content = image.section(SKILLS_SECTION)?.map_or(0, <[u8]>::len) as u64;
        let indexed: u64 = skills
            .iter()
            .flat_map(|skill| &skill.files)
            .map(|file| file.size)
            .sum();
        if content != indexed {
            bail!("service's {SKILLS_SECTION} holds {content} bytes; its skills list {indexed}");
        }
        for tool in tools.iter().filter(|tool| tool.webhook.is_some()) {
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
            for (id, credential) in &kit.deps.credentials {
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
            deps.merge(&kit.deps, &credential_hosts)
                .with_context(|| format!("linking kit {}", kit.name))?;
        }
        for id in credential_hosts.keys() {
            if !kits.iter().any(|kit| kit.deps.credentials.contains_key(id)) {
                bail!("credential `{id}` has no title or secrets, and no linked kit declares it.");
            }
        }
        deps.add_signing(&tools)?;
        let mut manifest = Manifest {
            abi_version: ABI_VERSION,
            public,
            remix,
            name,
            version,
            lang,
            imports: image.imports()?,
            description,
            homepage,
            repository,
            readme,
            logo,
            skills,
            tools,
            workflows,
            crons,
            owners,
            buffer,
            deps,
            events,
            database,
            caller_storage,
            database_size,
            kits,
        };
        manifest
            .workflows
            .sort_by(|a, b| a.entry.name.cmp(&b.entry.name));
        manifest.tools.sort_by(|a, b| a.name.cmp(&b.name));
        manifest.events.sort_by(|a, b| a.name.cmp(&b.name));
        manifest.checked()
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

/// Refuse `abi_version` unless it is the one this host speaks.
fn versioned(abi_version: u32) -> Result<()> {
    if abi_version != ABI_VERSION {
        bail!(
            "service was built against ABI version {abi_version}, this host speaks {ABI_VERSION}"
        );
    }
    Ok(())
}

fn default_buffer() -> usize {
    DEFAULT_BUFFER
}

/// One record of the [`ABI_SECTION`].
#[derive(Deserialize)]
#[serde(untagged)]
enum AbiRecord {
    Event {
        event: EventSpec,
    },
    /// One per `#[tool]`, naming the package it was compiled in.
    Tool {
        tool: Box<ToolRecord>,
        abi_version: u32,
        #[serde(rename = "crate")]
        krate: String,
    },
    /// The service record an image built against ABI version 4 or earlier
    /// carries in its place.
    Service {
        abi_version: u32,
    },
}

#[derive(Deserialize)]
struct WorkflowRecord {
    workflow: Entry,
    #[serde(default)]
    config: Config,
    abi_version: u32,
    #[serde(rename = "crate")]
    krate: String,
}
