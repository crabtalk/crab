//! A run's calls past its first: each numbered in the order it began, under
//! the call that made it, as held and as written.

use anyhow::Result;
use berm::bound::cpu::Overrun;
use berm_api::{
    Budget, Output,
    host::{CallPage, Caller, Failure, Link, Outcome, Share},
};
use berm_build::fixture;
use berm_host::{Config, Denied, test::TestHost};
use serde_json::json;

#[tokio::test]
async fn a_run_keeps_the_calls_it_made() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = fixture::image("berm-fixture")?;
    for service in ["acct/fixture", "acct/inner"] {
        host.deploy(service, &image).await?;
    }
    let caller = Caller {
        account: None,
        id: "acct".to_owned(),
        app: None,
        user: None,
        client: None,
        agent: None,
        member: false,
        key: None,
    };
    for tool in ["nest", "echo"] {
        host.host
            .call(
                "acct/fixture",
                Some(&caller),
                tool,
                br#"{"query":"hi"}"#.to_vec(),
                false,
            )
            .await?;
    }
    let page = CallPage {
        service: None,
        project: None,
        tool: None,
        event: None,
        q: None,
        outcome: None,
        since: None,
        until: None,
        before: None,
        limit: 10,
    };

    for written in [false, true] {
        if written {
            host.flush().await?;
        }
        let (calls, _) = host.host.calls("acct/fixture", page.clone()).await?;
        let [echo, nest] = calls.as_slice() else {
            panic!("two runs, got {}", calls.len());
        };
        assert!(
            host.host
                .call_nested("acct/fixture", echo.id)
                .await?
                .is_empty()
        );
        let nested = host.host.call_nested("acct/fixture", nest.id).await?;
        let [inner] = nested.as_slice() else {
            panic!("one nested call, got {}", nested.len());
        };
        assert_eq!((inner.id, inner.parent), (1, 0), "written: {written}");
        assert_eq!(
            (inner.service.as_str(), inner.tool.as_str()),
            ("acct/inner", "echo")
        );
        assert_eq!(inner.outcome, Outcome::Done);
    }
    assert!(host.host.call_nested("acct/fixture", 999).await.is_err());
    Ok(())
}

#[tokio::test]
async fn a_chain_stops_once_its_calls_together_pass_the_first_calls_budget() -> Result<()> {
    let defaults = Config::default();
    let host = TestHost::open_with(
        0,
        Config {
            budget: Budget {
                cpu: 50_000,
                ..defaults.budget
            },
            ..defaults
        },
    )
    .await?;
    let image = fixture::image("berm-fixture")?;
    for service in ["fixture", "inner"] {
        host.deploy(service, &image).await?;
    }
    let nest = |rounds: u64| {
        serde_json::to_vec(&json!({
            "service": "inner", "tool": "spin", "args": json!({"rounds": rounds}).to_string()
        }))
    };
    let ran = host.call("fixture", "invoke", &nest(1)?).await?;
    assert!(matches!(ran.result, Output::Done(_)), "{:?}", ran.result);
    let stopped = Denied::from(
        host.call("fixture", "invoke", &nest(1_000_000_000_000)?)
            .await
            .expect_err("the first call is out of CPU too"),
    );
    assert_eq!(stopped.explain, Some(Overrun::EXPLANATION));
    Ok(())
}

/// A link is held to what its chain had left, under its tool's own budget, and
/// answers what it used of it, stopped or not.
#[tokio::test]
async fn a_link_draws_on_what_its_chain_has_left() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = fixture::image("berm-fixture")?;
    for service in ["acct/fixture", "acct/inner"] {
        host.deploy(service, &image).await?;
    }
    let link = |left: Share| -> Result<Link> {
        Ok(serde_json::from_value(json!({
            "from": "acct/fixture", "depth": 2, "query": false, "timeout": 30_000,
            "stack": ["acct/fixture", "acct/inner"], "left": left,
        }))?)
    };
    let left = Share {
        cpu: 50_000,
        read: 5,
        written: 5,
    };
    let args = |rounds: u64| json!({"rounds": rounds}).to_string().into_bytes();
    let reply = host
        .host
        .link("acct/inner", "spin", args(1_000_000), link(left)?)
        .await?;
    assert!(reply.spent.cpu > 0);
    let stopped = host
        .host
        .link("acct/inner", "spin", args(1_000_000_000_000), link(left)?)
        .await
        .expect_err("past what the chain had left");
    let stopped = Failure::from(&stopped);
    assert_eq!(stopped.body["explain"], Overrun::EXPLANATION);
    let spent = stopped.spent().expect("what it used");
    assert!(spent.cpu >= left.cpu, "{spent:?}");
    let unread = Share { read: 0, ..left };
    let refused = host
        .host
        .link("acct/inner", "wait", b"{}".to_vec(), link(unread)?)
        .await?;
    assert!(matches!(refused.result, Output::Failed(_)), "{refused:?}");
    Ok(())
}
