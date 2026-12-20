//! Named HTML UI bundles read from disk or an in-memory map, checked against
//! name, CSP and size limits.

use crate::{
    digest,
    ui::{Bundle, Entry, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES, Meta, check_name},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

impl Bundle {
    /// Every `{name}.html` file in `dir`, skipping entries starting with `.`.
    pub fn read(dir: &Path, metadata: &BTreeMap<String, Meta>) -> Result<Self> {
        let mut files = Vec::new();
        for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
            let entry = entry?;
            let file_name = entry.file_name();
            let file_name = file_name
                .to_str()
                .with_context(|| format!("{} is not UTF-8", entry.path().display()))?;
            if file_name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            ensure!(
                !fs::metadata(&path)?.is_dir(),
                "ui directory {} contains subdirectory {file_name:?}; place bundled {{name}}.html files directly inside it or set `[image] ui`",
                dir.display()
            );
            let name = file_name.strip_suffix(".html").with_context(|| {
                format!(
                    "ui directory {} contains non-HTML file {file_name:?}; only `{{name}}.html` files are packed",
                    dir.display()
                )
            })?;
            let bytes =
                fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            files.push((name.to_owned(), bytes));
        }
        Self::new(files, metadata)
    }

    /// Build a checked [`Bundle`] from `(view_name, html_bytes)` pairs and
    /// optional per-view `crab.toml` metadata.
    pub fn new(
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
        metadata: &BTreeMap<String, Meta>,
    ) -> Result<Self> {
        let mut map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for (name, bytes) in files {
            check_name(&name)?;
            if map.insert(name.clone(), bytes).is_some() {
                bail!("ui declares {name:?} twice");
            }
        }
        for name in metadata.keys() {
            check_name(name)?;
            ensure!(
                map.contains_key(name),
                "[ui.{name}] names {name:?}, which has no `{name}.html` in the service's ui directory"
            );
        }
        ensure!(
            map.len() <= MAX_FILES,
            "ui holds {} files, more than {MAX_FILES}",
            map.len()
        );
        let mut out = Self::default();
        let mut total = 0u64;
        for (name, bytes) in map {
            let size = bytes.len() as u64;
            ensure!(
                size <= MAX_FILE_BYTES,
                "ui/{name}.html is {size} bytes, past the {MAX_FILE_BYTES}-byte limit"
            );
            total = total.saturating_add(size);
            ensure!(
                total <= MAX_TOTAL_BYTES,
                "ui files total {total} bytes, past the {MAX_TOTAL_BYTES}-byte limit"
            );
            std::str::from_utf8(&bytes)
                .with_context(|| format!("ui/{name}.html is not valid UTF-8"))?;
            let meta = metadata.get(&name).cloned().unwrap_or_default();
            meta.csp.check().with_context(|| format!("ui.{name}"))?;
            let mut seen_tools = BTreeSet::new();
            for tool in &meta.tools {
                ensure!(
                    !tool.is_empty() && seen_tools.insert(tool.as_str()),
                    "[ui.{name}] lists tool {tool:?} more than once or empty"
                );
            }
            out.index.push(Entry {
                name,
                digest: digest::of(&bytes),
                size,
                tools: meta.tools,
                title: meta.title,
                description: meta.description,
                csp: meta.csp,
            });
            out.content.extend_from_slice(&bytes);
        }
        Ok(out)
    }
}
