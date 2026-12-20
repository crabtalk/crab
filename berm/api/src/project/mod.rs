//! A service's or a kit's project file, [`FILE`], beside its `Cargo.toml`.

use crate::{
    DEFAULT_BUFFER, Deps, Http, Kit, host, logo::Logo, project::credential::Declaration,
    reference::Reference, ui,
};
use anyhow::{Context, Result, bail};
use bytesize::ByteSize;
use regex::Regex;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub mod credential;

/// What the project file is called.
pub const FILE: &str = "crab.toml";

/// A service image's declarations. A library declares only `id`,
/// `[credentials]`, `[http]` and
/// `[storage] migrations`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// A linked package's migration ID, 32 lowercase hex digits. A reusable
    /// stateful service declares one alongside its deployment name.
    #[serde(default)]
    pub id: Option<String>,
    /// Whether `crab deploy` over a directory holding it deploys it; naming
    /// it, by its own directory or `-p`, deploys it either way.
    #[serde(default = "Project::deployed")]
    pub deploy: bool,
    #[serde(default)]
    pub image: Option<Image>,
    #[serde(default)]
    pub schedules: BTreeMap<String, String>,
    #[serde(default)]
    pub secret_resources: bool,
    /// Secrets it names in `{secret:NAME}`, grouped by what a person sets up
    /// to get them, by id.
    #[serde(default)]
    pub credentials: BTreeMap<String, Declaration>,
    /// The most bytes a call's arguments, and a tool's result, may hold;
    /// [`DEFAULT_BUFFER`] when absent.
    #[serde(default)]
    pub buffer: Option<usize>,
    #[serde(default)]
    pub http: Http,
    /// Each var's value, by name; an empty one a remix must set.
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    #[serde(default)]
    pub storage: Storage,
    /// Optional metadata, tool links and CSP allowlists for bundled UI views,
    /// keyed by view name (backed by `{name}.html`).
    #[serde(default)]
    pub ui: BTreeMap<String, ui::Meta>,
}

/// `[storage]` of `crab.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    /// What the service's database may hold, such as `"2GiB"`, from
    /// [`host::MIN_DATABASE_SIZE`] to [`host::MAX_DATABASE_SIZE`] bytes;
    /// [`host::DATABASE_SIZE`] when absent.
    pub size: Option<ByteSize>,
    /// A SQLite database, relative to `crab.toml`, a service on Cloud with no
    /// database yet starts from, such as one the local host filled.
    pub seed: Option<PathBuf>,
    pub migrations: Migrations,
}

/// `[storage.migrations]`: directories of `*.sql` migrations, relative to
/// `crab.toml`, each applied in name order.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Migrations {
    /// The service's own database; [`SERVICE_MIGRATIONS`] when absent.
    pub service: Option<PathBuf>,
    /// Each caller's database; [`CALLER_MIGRATIONS`] when absent.
    pub caller: Option<PathBuf>,
}

/// Where a service's own database migrations are unless `[storage.migrations]`
/// names another directory.
pub const SERVICE_MIGRATIONS: &str = "migrations/service";

/// Where a service's caller database migrations are unless
/// `[storage.migrations]` names another directory.
pub const CALLER_MIGRATIONS: &str = "migrations/caller";

impl Migrations {
    /// The directory of the service database's migrations for the `crab.toml`
    /// in `dir`: the one named, or [`SERVICE_MIGRATIONS`] when that is a
    /// directory. `None` means it keeps no tables.
    pub fn service(&self, dir: &Path) -> Option<PathBuf> {
        at(dir, self.service.as_deref(), SERVICE_MIGRATIONS)
    }

    /// The directory of each caller database's migrations for the `crab.toml`
    /// in `dir`: the one named, or [`CALLER_MIGRATIONS`] when that is a
    /// directory. `None` means it has no caller storage.
    pub fn caller(&self, dir: &Path) -> Option<PathBuf> {
        at(dir, self.caller.as_deref(), CALLER_MIGRATIONS)
    }
}

/// `named` under `dir`, or `default` under `dir` when that is a directory.
fn at(dir: &Path, named: Option<&Path>, default: &str) -> Option<PathBuf> {
    match named {
        Some(path) => Some(dir.join(path)),
        None => Some(dir.join(default)).filter(|path| path.is_dir()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub name: Reference,
    #[serde(default)]
    pub logo: Option<Logo>,
    #[serde(default)]
    pub public: bool,
    /// Whether other accounts may remix it.
    #[serde(default)]
    pub remix: bool,
    /// The directory of its skills, relative to `crab.toml`; [`SKILLS`] when
    /// absent.
    #[serde(default)]
    pub skills: Option<PathBuf>,
    /// The directory of its MCP App UIs, relative to `crab.toml`; [`UI`] when
    /// absent.
    #[serde(default)]
    pub ui: Option<PathBuf>,
}

/// The directory of a service's skills, beside its `crab.toml`, unless
/// `[image] skills` names another.
pub const SKILLS: &str = "skills";

/// The directory of a service's MCP App UIs, beside its `crab.toml`, unless
/// `[image] ui` names another.
pub const UI: &str = "ui";

impl Project {
    fn deployed() -> bool {
        true
    }

    /// The project file at `path`.
    pub fn read(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).with_context(|| format!("no {}", path.display()))?;
        let parsed = || format!("cannot parse {}", path.display());
        let mut unknown = None;
        let toml = toml::Deserializer::parse(&text).with_context(parsed)?;
        let project: Self = serde_ignored::deserialize(toml, |key| {
            unknown.get_or_insert_with(|| key.to_string());
        })
        .with_context(parsed)?;
        if let Some(key) = unknown {
            bail!("cannot parse {}: unknown key `{key}`", path.display());
        }
        if let Some(image) = &project.image
            && image.remix
            && !image.public
        {
            bail!("{}: image.remix needs image.public", path.display());
        }
        let deps = project.deps();
        let secrets = &deps.secrets;
        if let Some((_, name)) = secrets
            .iter()
            .enumerate()
            .find(|(at, name)| secrets[..*at].contains(name))
        {
            bail!("{} declares the secret {name} twice", path.display());
        }
        if project.vars.len() > Deps::VARS {
            bail!(
                "{} declares {} vars, past the {}",
                path.display(),
                project.vars.len(),
                Deps::VARS
            );
        }
        for (name, value) in &project.vars {
            if !Deps::var_name(name) {
                bail!(
                    "{}: vars.{name} is not 1 to 64 ASCII letters, digits or `_`",
                    path.display()
                );
            }
            if value.len() > Deps::VAR_BYTES {
                bail!(
                    "{}: vars.{name}'s value is past {} bytes",
                    path.display(),
                    Deps::VAR_BYTES
                );
            }
        }
        for (id, credential) in &project.credentials {
            for secret in credential.secrets.iter().flatten() {
                if let Some(pattern) = &secret.pattern
                    && let Err(e) = Regex::new(pattern)
                {
                    bail!(
                        "{}: credentials.{id}: {}'s pattern is not a regular expression: {e}",
                        path.display(),
                        secret.name
                    );
                }
            }
            if let Err(why) =
                crate::Credential::check_hosts(credential.hosts.as_deref().unwrap_or_default())
                    .and_then(|()| credential.check_oauth())
                    .and_then(|()| credential.credential(id).check_oauth())
            {
                bail!("{}: credentials.{id}: {why}", path.display());
            }
        }
        for (id, credential) in &project.credentials {
            for host in credential.hosts.iter().flatten() {
                if project.http.fetch.contains(host) {
                    bail!(
                        "`{host}` is already allowed by credential `{id}`; remove it from `[http] fetch`."
                    );
                }
            }
        }
        for schedule in project.schedules.values() {
            crate::schedule::parse(schedule)?;
        }
        for (ui_name, meta) in &project.ui {
            ui::check_name(ui_name).with_context(|| format!("{}: ui.{ui_name}", path.display()))?;
            meta.csp
                .check()
                .with_context(|| format!("{}: ui.{ui_name}", path.display()))?;
            let mut seen = std::collections::BTreeSet::new();
            for tool in &meta.tools {
                if tool.is_empty() || !seen.insert(tool.as_str()) {
                    bail!(
                        "{}: ui.{ui_name} lists tool {tool:?} empty or twice",
                        path.display()
                    );
                }
            }
        }
        deps.check_secret_declarations()?;
        Ok(project)
    }

    pub fn instance<'a>(&'a self, package: &'a str) -> &'a str {
        self.image
            .as_ref()
            .map_or(package, |image| image.name.name.as_str())
    }

    /// The directory of the skills of the service whose `crab.toml` is in
    /// `dir`: the one `[image] skills` names, or [`SKILLS`] when that is a
    /// directory. `None` means it carries none.
    pub fn skills(&self, dir: &Path) -> Option<PathBuf> {
        match self.image.as_ref().and_then(|image| image.skills.as_ref()) {
            Some(path) => Some(dir.join(path)),
            None => Some(dir.join(SKILLS)).filter(|path| path.is_dir()),
        }
    }

    /// The directory of the MCP App UIs of the service whose `crab.toml` is in
    /// `dir`: the one `[image] ui` names, else `ui/dist` when that is a
    /// directory, else `ui` when that is a directory. `None` means it carries
    /// none.
    pub fn ui(&self, dir: &Path) -> Option<PathBuf> {
        if let Some(path) = self.image.as_ref().and_then(|image| image.ui.as_ref()) {
            return Some(dir.join(path));
        }
        let dist = dir.join(UI).join("dist");
        if dist.is_dir() {
            return Some(dist);
        }
        let plain = dir.join(UI);
        plain.is_dir().then_some(plain)
    }

    /// Validate a service's `crab.toml`, in `dir`.
    pub fn check_service(&self, dir: &Path) -> Result<()> {
        if self.id.is_some() {
            self.check_dependency(dir)?;
        }
        Ok(())
    }

    pub fn deps(&self) -> Deps {
        let mut http = self.http.clone();
        for host in self
            .credentials
            .values()
            .flat_map(|credential| credential.hosts.iter().flatten())
        {
            if !http.fetch.contains(host) {
                http.fetch.push(host.clone());
            }
        }
        let credentials: BTreeMap<_, _> = self
            .credentials
            .iter()
            .filter(|(_, credential)| !credential.hosts_only())
            .map(|(id, credential)| (id.clone(), credential.credential(id)))
            .collect();
        Deps {
            http,
            secret_resources: self.secret_resources,
            secrets: credentials
                .values()
                .flat_map(|credential: &crate::Credential| {
                    credential.secrets.iter().map(|secret| secret.name.clone())
                })
                .collect(),
            credentials,
            vars: self.vars.clone(),
        }
    }

    pub fn credential_hosts(&self) -> BTreeMap<String, Vec<String>> {
        self.credentials
            .iter()
            .filter(|(_, credential)| credential.hosts_only())
            .map(|(id, credential)| (id.clone(), credential.hosts.clone().unwrap_or_default()))
            .collect()
    }

    pub fn check_credentials(&self, kits: &[Kit]) -> Result<()> {
        for (id, declaration) in &self.credentials {
            if let Some(kit) = kits
                .iter()
                .find(|kit| kit.deps.credentials.contains_key(id))
            {
                if !declaration.hosts_only() {
                    bail!(
                        "credential `{id}` is declared by kit `{}`; set only `hosts`.",
                        kit.name
                    );
                }
            } else if declaration.title.is_none()
                || (declaration.secrets.is_none()
                    && declaration.google.is_none()
                    && declaration.oauth.is_none())
            {
                bail!("credential `{id}` has no title or secrets, and no linked kit declares it.");
            }
        }
        Ok(())
    }

    /// The most bytes a call's arguments, and a tool's result, may hold.
    pub fn buffer(&self) -> usize {
        self.buffer.unwrap_or(DEFAULT_BUFFER)
    }

    /// Refuse what only a service declares, for a kit's `crab.toml`, in `dir`.
    pub fn check_kit(&self, dir: &Path) -> Result<()> {
        let service_only = [
            ("image", self.image.is_some()),
            ("schedules", !self.schedules.is_empty()),
            ("buffer", self.buffer.is_some()),
            ("vars", !self.vars.is_empty()),
            ("ui", !self.ui.is_empty()),
            ("storage.size", self.storage.size.is_some()),
            ("storage.seed", self.storage.seed.is_some()),
            (
                "caller migrations",
                self.storage.migrations.caller(dir).is_some(),
            ),
        ];
        let declared: Vec<&str> = service_only
            .iter()
            .filter(|(_, set)| *set)
            .map(|(key, _)| *key)
            .collect();
        if !declared.is_empty() {
            bail!(
                "a kit declares only id, [credentials], [http] and its service migrations, not {}",
                declared.join(", ")
            );
        }
        self.check_dependency(dir)
    }

    /// Validate a linked package's migration identity, its `crab.toml` in
    /// `dir`. Deployment settings stay with its own image.
    pub fn check_dependency(&self, dir: &Path) -> Result<()> {
        match &self.id {
            None if self.storage.migrations.service(dir).is_some() => {
                bail!("a kit keeping tables declares its id")
            }
            Some(id)
                if id.len() != 32
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
            {
                bail!("a kit's id is 32 lowercase hex digits, not {id}")
            }
            _ => Ok(()),
        }
    }
}

impl Storage {
    /// What the service's database may hold, in bytes.
    pub fn size(&self) -> u64 {
        self.size.map_or(host::DATABASE_SIZE, |size| size.0)
    }
}
