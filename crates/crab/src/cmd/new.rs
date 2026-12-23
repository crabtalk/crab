//! `crab new` — scaffold a service.

use crate::project;
use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use std::{fs, path::Path};

/// The release a scaffold's `berm-lang` comes from: crab's tag `v<SDK>`, the
/// one this binary was released as.
const SDK: &str = env!("CARGO_PKG_VERSION");

/// Each template beside the path it is written to. Each placeholder is a valid
/// Rust identifier, and each file parses as the language it is.
const FILES: [(&str, &str); 3] = [
    ("Cargo.toml", include_str!("../../templates/manifest.toml")),
    (project::FILE, include_str!("../../templates/crab.toml")),
    ("src/lib.rs", include_str!("../../templates/lib.rs")),
];

/// A template in `templates/{dir}/` beside the path it is written to, which
/// is its path there.
macro_rules! template {
    ($dir:literal, $path:literal) => {
        (
            $path,
            include_str!(concat!("../../templates/", $dir, "/", $path)),
        )
    };
}

/// [`FILES`] for a service with a page: `crab.toml` gains `[ui]`, `recall`
/// opens the page `message`, and every framework's web project shares the
/// rest.
const PAGE_FILES: [(&str, &str); 5] = [
    ("Cargo.toml", include_str!("../../templates/manifest.toml")),
    (
        project::FILE,
        concat!(
            include_str!("../../templates/crab.toml"),
            include_str!("../../templates/page/crab.toml")
        ),
    ),
    ("src/lib.rs", include_str!("../../templates/page/lib.rs")),
    (
        "ui/.gitignore",
        include_str!("../../templates/page/ui/gitignore"),
    ),
    template!("page", "ui/src/message.css"),
];

/// The framework `crab new --ui` writes the page in, each from the
/// `@modelcontextprotocol/ext-apps` example of the same name, built by Vite
/// into one self-contained `ui/dist/message.html`.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Ui {
    Vanilla,
    Svelte,
    React,
}

impl Ui {
    /// Its web project's own templates, beside the paths they are written to.
    fn files(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Ui::Vanilla => &[
                template!("vanilla", "ui/package.json"),
                template!("vanilla", "ui/vite.config.ts"),
                template!("vanilla", "ui/tsconfig.json"),
                template!("vanilla", "ui/message.html"),
                template!("vanilla", "ui/src/message.ts"),
            ],
            Ui::Svelte => &[
                template!("svelte", "ui/package.json"),
                template!("svelte", "ui/vite.config.ts"),
                template!("svelte", "ui/svelte.config.js"),
                template!("svelte", "ui/tsconfig.json"),
                template!("svelte", "ui/message.html"),
                template!("svelte", "ui/src/message.ts"),
                template!("svelte", "ui/src/Message.svelte"),
            ],
            Ui::React => &[
                template!("react", "ui/package.json"),
                template!("react", "ui/vite.config.ts"),
                template!("react", "ui/tsconfig.json"),
                template!("react", "ui/message.html"),
                template!("react", "ui/src/message.tsx"),
            ],
        }
    }
}

pub fn run(name: &str, ui: Option<Ui>) -> Result<()> {
    check(name)?;

    let root = Path::new(name);
    if root.exists() {
        bail!("{name} already exists");
    }

    let files = match ui {
        None => FILES.to_vec(),
        Some(ui) => [&PAGE_FILES[..], ui.files()].concat(),
    };
    for (path, template) in files {
        let path = root.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        let contents = template
            .replace("__NAME__", name)
            .replace("__VERSION__", SDK);
        fs::write(&path, contents).with_context(|| format!("cannot write {}", path.display()))?;
    }

    println!("created {name}/");
    println!();
    println!("  cd {name}");
    if ui.is_some() {
        println!("  npm install --prefix ui");
    }
    println!("  crab build");
    println!("  crab deploy");
    Ok(())
}

/// A service name is a crate name, held to cargo's rules.
fn check(name: &str) -> Result<()> {
    if name.is_empty() {
        bail!("a service needs a name");
    }
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        bail!("{name:?} starts with a digit, which a crate name cannot");
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !c.is_ascii_alphanumeric() && *c != '-' && *c != '_')
    {
        bail!("{name:?} contains {bad:?}; a crate name takes letters, digits, `-` and `_`");
    }
    Ok(())
}
