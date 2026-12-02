//! The AEO image deployed on a test host, shared by the runtime tests.

use anyhow::Result;
use berm_host::test::TestHost;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub const SERVICE: &str = "fixture/aeo";

pub fn image() -> Result<&'static [u8]> {
    static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();
    if let Some(image) = IMAGE.get() {
        return Ok(image);
    }
    let path = std::env::var_os("BERM_TEST_IMAGE_CRAB_AEO")
        .map(Ok)
        .unwrap_or_else(|| {
            berm_build::build(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), None)
                .map(PathBuf::into_os_string)
        })?;
    Ok(IMAGE.get_or_init(|| fs::read(path).expect("built AEO image")))
}

pub async fn host() -> Result<TestHost> {
    let host = TestHost::open(100).await?;
    let service = host.deploy(SERVICE, image()?).await?;
    assert!(service.manifest.caller_storage.is_some());
    Ok(host)
}
