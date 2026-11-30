//! `crab remix` — another account's service as your own: its code, your text
//! and settings.

use crate::{cmd::dev, deployment, runtime};
use anyhow::{Context, Result, bail, ensure};
use berm_api::{
    Image as ImageBytes, Manifest, ToolSpec, digest,
    project::SKILLS,
    reference::Reference,
    remix::{Text, ToolText},
    skill::{self, Skills},
};
use bytesize::ByteSize;
use clap::Args;
use crabtalk_sdk::{
    client::Client,
    services::service::{DeployRequest, Image, Overrides},
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs,
    path::{Component, Path, PathBuf},
};

/// The file a remix's folder holds its settings in.
pub const FILE: &str = "crab.remix.toml";
const README: &str = "README.md";

#[derive(Args)]
pub struct Remix {
    /// The image to remix, as `owner/name[:version]`. Left out, the folder
    /// here is deployed.
    pub image: Option<String>,
    /// The folder to write, the image's name by default.
    pub dir: Option<PathBuf>,
    /// A var's value to write, as `NAME=VALUE`.
    #[arg(long = "var", value_name = "NAME=VALUE", requires = "image")]
    pub vars: Vec<String>,
}

/// `crab.remix.toml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    remix: Head,
    #[serde(default)]
    vars: BTreeMap<String, String>,
    #[serde(default)]
    storage: Storage,
    #[serde(default)]
    schedules: BTreeMap<String, String>,
    #[serde(default)]
    tools: BTreeMap<String, ToolText>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    /// The image it runs, as `owner/name:version`.
    base: String,
    /// The remix, as `owner/name`, or `name` on the local host.
    name: String,
    #[serde(default)]
    public: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Storage {
    size: Option<ByteSize>,
}

impl Remix {
    pub fn run(&self, client: &Client, cloud: &Client, yes: bool) -> Result<()> {
        match &self.image {
            Some(image) => self.write(client, cloud, image),
            None => deploy(client, cloud, Path::new("."), yes),
        }
    }

    /// Write the folder of a remix of `image`.
    fn write(&self, client: &Client, cloud: &Client, image: &str) -> Result<()> {
        let at: Reference = image.parse()?;
        let image = published(client, cloud, &at)?;
        let dir = self
            .dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(&image.name));
        ensure!(
            !dir.exists() || fs::read_dir(&dir)?.next().is_none(),
            "{} is not empty",
            dir.display()
        );
        let mut values = BTreeMap::new();
        for entry in &self.vars {
            let (name, value) = entry.split_once('=').context("--var takes NAME=VALUE")?;
            ensure!(
                image.manifest.deps.vars.contains_key(name),
                "{} declares no var named {name}",
                image.name
            );
            values.insert(name.to_owned(), value.to_owned());
        }
        let name = match &client.owner {
            Some(owner) => format!("{}/{}", owner.name(), image.name),
            None => image.name.clone(),
        };
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(FILE), template(&image, &name, &values))?;
        fs::write(dir.join(README), &image.manifest.readme)?;
        if !image.manifest.skills.is_empty() {
            let bytes = runtime::wait(cloud.download_image(
                &format!("{}/{}", image.owner, image.name),
                Some(&image.manifest.version),
            ))?;
            write_skills(&dir.join(SKILLS), &image.manifest, &bytes)?;
        }
        eprintln!("wrote {}", dir.display());
        let required: Vec<&str> = image
            .manifest
            .deps
            .vars
            .iter()
            .filter(|(var, declared)| declared.value.is_empty() && !values.contains_key(*var))
            .map(|(var, _)| var.as_str())
            .collect();
        eprintln!("next: cd {}", dir.display());
        if !required.is_empty() {
            eprintln!("      set {} in {FILE}", required.join(", "));
        }
        eprintln!("      crab remix");
        Ok(())
    }
}

/// Deploy the remix the folder `dir` holds, through deploy approval.
fn deploy(client: &Client, cloud: &Client, dir: &Path, yes: bool) -> Result<()> {
    let path = dir.join(FILE);
    let file: File =
        toml::from_str(&fs::read_to_string(&path).with_context(|| {
            format!("no {FILE} here; write one with `crab remix <owner/name>`")
        })?)
        .with_context(|| format!("reading {}", path.display()))?;
    let at: Reference = file.remix.base.parse()?;
    let image = published(client, cloud, &at)?;
    let base = &image.manifest;
    let name = match (&client.owner, file.remix.name.split_once('/')) {
        (Some(owner), Some((named, name))) => {
            ensure!(
                named == owner.name(),
                "{FILE} names {named}; this context deploys as {}",
                owner.name()
            );
            name.to_owned()
        }
        (Some(_), None) => bail!("name a remix on Cloud as owner/name"),
        (None, named) => named.map_or(file.remix.name.clone(), |(_, name)| name.to_owned()),
    };
    let mut vars = BTreeMap::new();
    for (var, declared) in &base.deps.vars {
        match file.vars.get(var).filter(|value| !value.is_empty()) {
            Some(value) => {
                vars.insert(var.clone(), value.clone());
            }
            None if declared.value.is_empty() => bail!("set {var} in {FILE}"),
            None => {}
        }
    }
    if let Some(var) = file
        .vars
        .keys()
        .find(|var| !base.deps.vars.contains_key(*var))
    {
        bail!("{} declares no var named {var}", image.name);
    }
    let readme = fs::read_to_string(dir.join(README)).ok();
    let text = Text {
        readme: readme.filter(|readme| *readme != base.readme),
        tools: changed(base, &file.tools)?,
        skills: changed_skills(&dir.join(SKILLS), base)?,
    };
    let local = client.owner.is_none();
    let request = DeployRequest {
        reference: reference(client, cloud, &image)?,
        size: match file.storage.size {
            Some(size) => Some(size.as_u64()),
            None => local.then_some(base.database_size),
        },
        overrides: Overrides {
            public: (!local).then_some(file.remix.public),
            prices: BTreeMap::new(),
            text: Some(text),
            schedules: Some(file.schedules),
        },
        vars,
        ..Default::default()
    };
    deployment::submit(
        client,
        BTreeMap::from([(name, request)]),
        BTreeMap::new(),
        yes,
    )
}

/// The text of `tools` that differs from `base`'s, by tool: a field equal to
/// the image's is left out, so it takes the image's next text on upgrade.
fn changed(
    base: &Manifest,
    tools: &BTreeMap<String, ToolText>,
) -> Result<BTreeMap<String, ToolText>> {
    let mut changed = BTreeMap::new();
    for (name, text) in tools {
        let Some(tool) = base.tools.iter().find(|tool| tool.name == *name) else {
            bail!("the image has no tool named {name}");
        };
        let text = ToolText {
            title: text
                .title
                .clone()
                .filter(|title| Some(title) != tool.title.as_ref()),
            description: text
                .description
                .clone()
                .filter(|description| *description != tool.description),
            prompts: text
                .prompts
                .clone()
                .filter(|prompts| *prompts != tool.prompts),
        };
        if text != ToolText::default() {
            changed.insert(name.clone(), text);
        }
    }
    Ok(changed)
}

/// The image's skills, each file at `dir/{skill}/{path}`.
fn write_skills(dir: &Path, base: &Manifest, image: &[u8]) -> Result<()> {
    let content = ImageBytes(image)
        .section(berm::abi::SKILLS_SECTION)?
        .unwrap_or_default();
    for entry in &base.skills {
        for file in &entry.files {
            ensure!(
                Path::new(&file.path)
                    .components()
                    .all(|part| matches!(part, Component::Normal(_))),
                "skill {} names a file outside it, {}",
                entry.name,
                file.path
            );
            let range = skill::range(&base.skills, &entry.name, &file.path)
                .and_then(|range| content.get(range))
                .with_context(|| format!("the image lacks {}/{}", entry.name, file.path))?;
            let path = dir.join(&entry.name).join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, range)?;
        }
    }
    Ok(())
}

/// The skills in `dir` whose files differ from `base`'s skill of their name,
/// or that `base` lacks, each its files' text by path.
fn changed_skills(
    dir: &Path,
    base: &Manifest,
) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
    if !dir.is_dir() {
        return Ok(BTreeMap::new());
    }
    let skills = Skills::read(dir)?;
    let mut changed = BTreeMap::new();
    for entry in &skills.index {
        let unchanged = base
            .skills
            .iter()
            .find(|skill| skill.name == entry.name)
            .is_some_and(|skill| skill.files == entry.files);
        if unchanged {
            continue;
        }
        let mut files = BTreeMap::new();
        for file in &entry.files {
            let bytes = skills.file(&entry.name, &file.path).unwrap_or_default();
            let text = String::from_utf8(bytes.to_vec()).map_err(|_| {
                anyhow::anyhow!(
                    "{SKILLS}/{}/{} is not text; a remix's own skill files are text",
                    entry.name,
                    file.path
                )
            })?;
            files.insert(file.path.clone(), text);
        }
        changed.insert(entry.name.clone(), files);
    }
    Ok(changed)
}

/// `crab.remix.toml` for a remix of `image` named `name`: its vars to set, and
/// the image's settings and tool text commented out, each to uncomment and
/// change.
fn template(image: &Image, name: &str, values: &BTreeMap<String, String>) -> String {
    let base = &image.manifest;
    let quote = |text: &str| toml::Value::String(text.to_owned()).to_string();
    let mut out = String::new();
    let _ = writeln!(out, "[remix]");
    let _ = writeln!(
        out,
        "base = {}",
        quote(&format!("{}/{}:{}", image.owner, image.name, base.version))
    );
    let _ = writeln!(out, "name = {}", quote(name));
    let _ = writeln!(out, "public = false");
    if !base.deps.vars.is_empty() {
        let _ = writeln!(out, "\n[vars]");
        for (var, declared) in &base.deps.vars {
            let required = declared.value.is_empty();
            let description = match (required, declared.description.is_empty()) {
                (true, true) => "Required".to_owned(),
                (true, false) => format!("Required. {}", declared.description),
                (false, _) => declared.description.clone(),
            };
            if !description.is_empty() {
                let _ = writeln!(out, "# {description}");
            }
            match values.get(var) {
                Some(value) => {
                    let _ = writeln!(out, "{var} = {}", quote(value));
                }
                None if required => {
                    let _ = writeln!(out, "{var} = \"\"");
                }
                None => {
                    let _ = writeln!(out, "# {var} = {}", quote(&declared.value));
                }
            }
        }
    }
    if base.keeps_database() {
        let _ = writeln!(out, "\n# [storage]");
        let _ = writeln!(
            out,
            "# size = {}",
            quote(&ByteSize::b(base.database_size).to_string())
        );
    }
    if !base.crons.is_empty() {
        let _ = writeln!(out, "\n# [schedules]");
        for (tool, cron) in &base.crons {
            let _ = writeln!(out, "# {tool} = {}", quote(cron));
        }
    }
    for tool in base.tools.iter().filter(|tool| tool.public) {
        commented_tool(&mut out, tool, &quote);
    }
    out
}

fn commented_tool(out: &mut String, tool: &ToolSpec, quote: &dyn Fn(&str) -> String) {
    let _ = writeln!(out, "\n# [tools.{}]", tool.name);
    if let Some(title) = &tool.title {
        let _ = writeln!(out, "# title = {}", quote(title));
    }
    let _ = writeln!(out, "# description = {}", quote(&tool.description));
    if !tool.prompts.is_empty() {
        let prompts: Vec<String> = tool.prompts.iter().map(|prompt| quote(prompt)).collect();
        let _ = writeln!(out, "# prompts = [{}]", prompts.join(", "));
    }
}

/// `address` at `version` in `local`'s store, downloaded from `cloud` when
/// it is not there yet; its digest.
fn store(
    local: &Client,
    cloud: &Client,
    address: &str,
    version: &str,
    expected: &str,
) -> Result<String> {
    if local.base == dev::url("") {
        dev::up()?;
    }
    match runtime::wait(local.published_image(address, Some(version))) {
        Ok(image) => {
            ensure!(
                image.digest == expected,
                "this local image version already identifies different bytes"
            );
            return Ok(image.digest);
        }
        Err(crabtalk_sdk::client::Error::Api { status: 404, .. }) => {}
        Err(error) => return Err(error.into()),
    }
    let bytes = runtime::wait(cloud.download_image(address, Some(version)))?;
    ensure!(
        digest::prefixed(&digest::hex(&bytes)) == expected,
        "downloaded image digest does not match its manifest"
    );
    let digest = deployment::send(local, address.rsplit('/').next().unwrap_or(address), bytes)?;
    runtime::wait(local.publish_image(address, &digest))?;
    Ok(digest)
}

/// The image `at` names as `client`'s context finds it: a local context looks
/// in its own store before Cloud's registry.
fn published(client: &Client, cloud: &Client, at: &Reference) -> Result<Image> {
    let address = at.address();
    let selected = at.version.as_ref().map(ToString::to_string);
    if client.owner.is_some() {
        return Ok(runtime::wait(
            cloud.published_image(&address, selected.as_deref()),
        )?);
    }
    if client.base == dev::url("") {
        dev::up()?;
    }
    match runtime::wait(client.published_image(&address, selected.as_deref())) {
        Ok(image) => Ok(image),
        Err(crabtalk_sdk::client::Error::Api { status: 404, .. }) => Ok(runtime::wait(
            cloud.published_image(&address, selected.as_deref()),
        )?),
        Err(error) => Err(error.into()),
    }
}

/// What `client`'s context deploys `image` as: its digest, stored locally
/// first, on the local host; its registry reference on Cloud.
fn reference(client: &Client, cloud: &Client, image: &Image) -> Result<String> {
    let address = format!("{}/{}", image.owner, image.name);
    if client.owner.is_some() {
        return Ok(format!("{address}:{}", image.manifest.version));
    }
    store(
        client,
        cloud,
        &address,
        &image.manifest.version,
        &image.digest,
    )
}
