//! The image boundary: a runtime links a call it serves no door for, and a
//! deploy refuses a call no host serves and an ABI version this host doesn't
//! speak.

use anyhow::Result;
use berm::{Berm, Calls, Config, Engine, MissingHostCall};
use berm_abi::{ABI_VERSION, MIN_ABI_VERSION};
use berm_api::host::DATABASE_SIZE;
use berm_host::{Denied, test::TestHost};

#[test]
fn a_runtime_links_a_call_it_has_no_door_for() -> Result<()> {
    let engine = Engine::new(&Config::default())?;
    let berm = Berm::new(&engine, Calls::by_name(Calls::DEFAULT_DEPTH), Vec::new());
    berm.deploy("fixture", &berm_build::fixture::image("berm-fixture")?)?;
    Ok(())
}

/// `image` importing `berm.sez`, a call no host serves, in place of `berm.set`.
fn unknown(image: &[u8]) -> Vec<u8> {
    let at = image
        .windows(8)
        .position(|name| name == b"berm.set")
        .expect("the import");
    let mut image = image.to_vec();
    image[at + 7] = b'z';
    image
}

#[test]
fn a_runtime_refuses_an_image_naming_a_call_it_has_never_heard_of() -> Result<()> {
    let engine = Engine::new(&Config::default())?;
    let berm = Berm::new(&engine, Calls::by_name(Calls::DEFAULT_DEPTH), Vec::new());
    let Err(refused) = berm.deploy(
        "keeper",
        &unknown(&berm_build::fixture::image("berm-keeper")?),
    ) else {
        panic!("no runtime serves berm.sez");
    };
    let missing = refused.downcast_ref::<MissingHostCall>();
    assert!(missing.is_some_and(|missing| missing.0 == "berm.sez"));
    Ok(())
}

#[tokio::test]
async fn a_project_deploy_of_a_call_the_host_lacks_carries_its_code() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = unknown(&berm_build::fixture::image("berm-keeper")?);
    let refused = host
        .deploy_set("p", &[("acct/keeper", &image, DATABASE_SIZE)])
        .await
        .err()
        .expect("no host serves berm.sez");
    let denied = refused.downcast_ref::<Denied>().expect("a refusal");
    assert_eq!(denied.status.as_u16(), 422);
    assert_eq!(denied.explain, Some("E0020"));
    Ok(())
}

#[tokio::test]
async fn a_deploy_of_a_call_the_host_lacks_carries_its_code() -> Result<()> {
    let host = TestHost::open(0).await?;
    let Err(refused) = host
        .deploy(
            "keeper",
            &unknown(&berm_build::fixture::image("berm-keeper")?),
        )
        .await
    else {
        panic!("no host serves berm.sez");
    };
    let denied = refused.downcast_ref::<Denied>().expect("a refusal");
    assert_eq!(denied.status.as_u16(), 422);
    assert_eq!(denied.explain, Some("E0020"));
    assert!(denied.message.contains("berm.sez"));
    Ok(())
}

/// `image` with every record's `abi_version` the one before [`MIN_ABI_VERSION`],
/// padded with JSON whitespace so no section changes length.
fn unspoken(image: &[u8]) -> Vec<u8> {
    let current = ABI_VERSION.to_string();
    let below = format!("{:>1$}", MIN_ABI_VERSION - 1, current.len());
    let (from, to) = (
        format!(r#""abi_version":{current}"#),
        format!(r#""abi_version":{below}"#),
    );
    let mut image = image.to_vec();
    let mut at = 0;
    while let Some(found) = image[at..]
        .windows(from.len())
        .position(|window| window == from.as_bytes())
    {
        let start = at + found;
        image[start..start + to.len()].copy_from_slice(to.as_bytes());
        at = start + to.len();
    }
    assert!(at > 0, "the image carries tool records");
    image
}

#[tokio::test]
async fn a_deploy_of_an_abi_version_the_host_does_not_speak_carries_its_code() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = unspoken(&berm_build::fixture::image("berm-keeper")?);
    let Err(refused) = host.deploy("keeper", &image).await else {
        panic!("a deploy accepts no version before MIN_ABI_VERSION");
    };
    let denied = refused.downcast_ref::<Denied>().expect("a refusal");
    assert_eq!(denied.status.as_u16(), 400);
    assert_eq!(denied.explain, Some("E0118"));
    Ok(())
}
