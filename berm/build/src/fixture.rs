//! Wasm images prepared by nextest setup scripts, and the saved images of
//! earlier ABI versions.

use anyhow::{Context, Result, bail};
use berm_api::digest;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const IMAGE_PREFIX: &str = "BERM_TEST_IMAGE_";

/// Environment variable shared by setup scripts and image consumers.
pub fn variable(package: &str) -> String {
    format!(
        "{IMAGE_PREFIX}{}",
        package.replace('-', "_").to_ascii_uppercase()
    )
}

/// Read the image prepared for `package`; never compile during a behavior test.
pub fn image(package: &str) -> Result<Vec<u8>> {
    let path = env::var_os(variable(package)).with_context(|| {
        format!("no prepared image for {package}; add it to berm/build/examples/prepare.rs")
    })?;
    fs::read(&path).with_context(|| format!("reading prepared image {}", path.to_string_lossy()))
}

/// A saved pair of images of one ABI version, `fixture` and `keeper`. Each
/// image is named by its SHA-256 hex: a checkout keeps it, git-ignored, as
/// `fixtures/fixture/compat/{sha256}.wasm`, and the repository's `compat`
/// release serves it as `{sha256}.wasm`.
pub struct Compat {
    pub version: u32,
    /// The SHA-256 hex of the `fixture` image.
    pub fixture: &'static str,
    /// The SHA-256 hex of the `keeper` image.
    pub keeper: &'static str,
}

/// A saved pair for every ABI version from `MIN_ABI_VERSION` to `ABI_VERSION`.
pub const COMPAT: &[Compat] = &[
    Compat {
        version: 8,
        fixture: "f84e354e39d18bbcc2ce89946dd50535b1828685d65f9a11d31f899e9c8fead4",
        keeper: "f6202d75472447def2acd0a4666238126d9ca30664816493ce6f091090e518d1",
    },
    Compat {
        version: 9,
        fixture: "1ec5481cf565258147db5f68c566d95831d99ac53ed041f5fa6b71f59d957c31",
        keeper: "db132b94c6fd8e09e03292d70c25eee436a79de64cb64ee13099d1a8b58dc7a1",
    },
];

/// The release that serves every saved image.
const COMPAT_RELEASE: &str = "https://github.com/crabtalk/crabtalk/releases/download/compat";

impl Compat {
    /// The pair's images, by service.
    pub fn images(&self) -> [(&'static str, &'static str); 2] {
        [("fixture", self.fixture), ("keeper", self.keeper)]
    }

    /// Where a checkout keeps the image whose SHA-256 hex is `sha256`.
    pub fn path(sha256: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/fixture/compat")
            .join(format!("{sha256}.wasm"))
    }

    /// Where the `compat` release serves the image whose SHA-256 hex is
    /// `sha256`.
    pub fn url(sha256: &str) -> String {
        format!("{COMPAT_RELEASE}/{sha256}.wasm")
    }

    /// The image whose SHA-256 hex is `sha256`, refused when it is missing or
    /// its bytes don't hash to it.
    pub fn image(sha256: &str) -> Result<Vec<u8>> {
        let path = Self::path(sha256);
        let image = fs::read(&path).with_context(|| {
            format!(
                "no saved image at {}; fetch it from {}",
                path.display(),
                Self::url(sha256)
            )
        })?;
        if digest::hex(&image) != sha256 {
            bail!("{} doesn't hash to its name", path.display());
        }
        Ok(image)
    }
}
