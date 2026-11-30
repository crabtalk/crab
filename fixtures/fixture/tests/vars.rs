//! A service's vars: each deployed copy holds its own value of each, read
//! through `berm.var`, its image's value until its deployment holds one.

use anyhow::Result;
use berm_api::{
    Output, digest,
    host::{self, Deploy},
};
use berm_build::fixture;
use berm_host::test::TestHost;
use std::collections::BTreeMap;

mod common;

async fn greeted(host: &TestHost, service: &str) -> Result<Output> {
    Ok(host.call(service, "greet", b"{}").await?.result)
}

fn done(text: &str) -> Output {
    Output::Done(format!("{text:?}"))
}

#[tokio::test]
async fn a_var_reads_its_image_value_until_its_deployment_holds_one() -> Result<()> {
    let host = common::deployed(&["acct/fixture", "other/fixture"]).await?;
    assert_eq!(greeted(&host, "acct/fixture").await?, done("hello"));
    let idl = host.host.idl("acct/fixture")?;
    assert_eq!(idl.vars["greeting"].description, "What greet answers");

    let image = fixture::image("berm-fixture")?;
    host.deploy_with_vars("acct/fixture", &image, &[("greeting", "hi")])
        .await?;
    assert_eq!(greeted(&host, "acct/fixture").await?, done("hi"));
    assert_eq!(greeted(&host, "other/fixture").await?, done("hello"));
    let vars = host.host.vars("acct/fixture").await?;
    assert_eq!(vars.len(), 1);
    assert_eq!(vars[0].name, "greeting");
    assert_eq!(vars[0].declared, "hello");
    assert_eq!(vars[0].value.as_deref(), Some("hi"));
    Ok(())
}

#[tokio::test]
async fn a_var_the_manifest_does_not_declare_is_refused() -> Result<()> {
    let host = common::deployed(&["acct/fixture"]).await?;
    let image = fixture::image("berm-fixture")?;
    let too_long = "x".repeat(4097);
    for vars in [[("missing", "x")], [("greeting", too_long.as_str())]] {
        let refused = host
            .deploy_with_vars("acct/fixture", &image, &vars)
            .await
            .err()
            .expect("an undeclared var or a value past 4096 bytes is refused");
        let refused = refused.downcast_ref::<berm_host::Denied>().unwrap();
        assert_eq!(refused.status.as_u16(), 400);
        assert_eq!(refused.explain.as_deref(), Some("E0011"));
    }

    let Output::Failed(failure) = host.call("acct/fixture", "undeclared", b"{}").await?.result
    else {
        panic!("reading an undeclared var fails the call");
    };
    assert!(
        failure.contains("missing is not declared in [vars]"),
        "{failure}"
    );
    Ok(())
}

#[tokio::test]
async fn a_deploy_sets_the_vars_it_names_and_keeps_the_rest() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = fixture::image("berm-fixture")?;
    host.deploy("acct/fixture", &image).await?;
    let redeploy = |vars: BTreeMap<String, String>| Deploy {
        storage_id: None,
        reference: "test/acct/fixture".to_owned(),
        digest: digest::of(&image),
        force: true,
        size: host::database_size(),
        stopped: false,
        check_secrets: false,
        project: None,
        exempt: Vec::new(),
        vars,
        text: None,
        schedules: BTreeMap::new(),
    };

    let named = BTreeMap::from([("greeting".to_owned(), "hey".to_owned())]);
    host.host
        .deploy("acct/fixture", redeploy(named), None)
        .await?;
    assert_eq!(greeted(&host, "acct/fixture").await?, done("hey"));

    host.host
        .deploy("acct/fixture", redeploy(BTreeMap::new()), None)
        .await?;
    assert_eq!(greeted(&host, "acct/fixture").await?, done("hey"));

    let undeclared = BTreeMap::from([("missing".to_owned(), "x".to_owned())]);
    let refused = host
        .host
        .deploy("acct/fixture", redeploy(undeclared), None)
        .await
        .err()
        .expect("a deploy naming an undeclared var is refused");
    assert_eq!(refused.status.as_u16(), 400);
    Ok(())
}
