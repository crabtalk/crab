use anyhow::Result;
use berm_api::Manifest;
use berm_build::fixture;
use berm_host::test::{TestHost, image};
use serde_json::json;

#[tokio::test]
async fn a_deployment_value_survives_redeploy_until_the_declaration_is_removed() -> Result<()> {
    let host = TestHost::open(0).await?;
    let original = fixture::image("berm-fixture")?;
    host.deploy("settings", &original).await?;
    assert_eq!(
        host.call_json("settings", "greet", json!({})).await?,
        "hello"
    );
    host.deploy_with_vars("settings", &original, &[("greeting", "live")])
        .await?;
    assert_eq!(
        host.call_json("settings", "greet", json!({})).await?,
        "live"
    );
    host.deploy("settings", &original).await?;
    assert_eq!(
        host.call_json("settings", "greet", json!({})).await?,
        "live"
    );

    let mut deps = Manifest::try_from(original.as_slice())?.deps;
    deps.vars.clear();
    let without_var = image::with_deps(&original, deps)?;
    host.deploy("settings", &without_var).await?;
    host.deploy("settings", &original).await?;
    assert_eq!(
        host.call_json("settings", "greet", json!({})).await?,
        "hello"
    );
    Ok(())
}
