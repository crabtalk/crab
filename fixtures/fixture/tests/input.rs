//! What a call ran with: kept for a call that failed, held in memory and once
//! written, and for no other; arguments its tool's schema does not take
//! refused before it runs.

use anyhow::Result;
use berm_api::{
    Output, digest,
    host::{CallPage, Caller, Outcome, User},
};
use berm_build::fixture;
use berm_host::test::TestHost;

#[tokio::test]
async fn a_failed_call_keeps_its_input_and_a_done_one_none() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = fixture::image("berm-fixture")?;
    host.deploy("acct/fixture", &image).await?;
    let caller = Caller {
        account: None,
        id: "acct".to_owned(),
        app: None,
        user: Some(User {
            issuer: "https://id.example".to_owned(),
            subject: "42".to_owned(),
        }),
        client: None,
        agent: None,
        member: false,
        key: None,
    };
    let call = |tool: &'static str, args: &'static [u8]| {
        host.host
            .call("acct/fixture", Some(&caller), tool, args.to_vec(), false)
    };
    call("echo", br#"{"query":"hi"}"#).await?;
    call("boom", br#"{"why":"test"}"#).await?;

    for written in [false, true] {
        if written {
            host.flush().await?;
        }
        let (calls, _) = host
            .host
            .calls(
                "acct/fixture",
                CallPage {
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
                },
            )
            .await?;
        let failed = calls.iter().find(|c| c.outcome == Outcome::Failed).unwrap();
        let done = calls.iter().find(|c| c.outcome == Outcome::Done).unwrap();

        let input = host.host.call_input("acct/fixture", failed.id).await?;
        assert_eq!(input.tool, "boom");
        assert_eq!(input.args, r#"{"why":"test"}"#);
        let kept = input.caller.unwrap();
        assert_eq!(kept.id, "acct");
        assert_eq!(kept.user.unwrap().subject, "42");
        assert_eq!(
            input.digest,
            digest::prefixed(&host.host.get("acct/fixture").unwrap().digest)
        );

        let error = host
            .host
            .call_input("acct/fixture", done.id)
            .await
            .unwrap_err();
        assert!(format!("{error:?}").contains("kept no input"), "{error:?}");
        assert!(host.host.call_input("acct/fixture", 999).await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn arguments_the_schema_does_not_take_are_refused_before_the_tool_runs() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = fixture::image("berm-fixture")?;
    host.deploy("acct/fixture", &image).await?;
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
    let call = |tool: &'static str, args: Vec<u8>| {
        host.host
            .call("acct/fixture", Some(&caller), tool, args, false)
    };

    for args in [
        &br#"{"query":123}"#[..],
        br#"{"query":["hi"]}"#,
        br#"{"page":1}"#,
        b"",
        b"not json",
    ] {
        let refused = call("echo", args.to_vec()).await.unwrap_err();
        assert_eq!(refused.status.as_u16(), 400, "{args:?}: {refused:?}");
    }
    for args in [
        &br#"{"query":"hi","page":null}"#[..],
        br#"{"query":"hi","unknown":1}"#,
    ] {
        let (_, output) = call("echo", args.to_vec()).await?;
        assert!(matches!(output, Output::Done(_)), "{args:?}: {output:?}");
    }
    let (_, output) = call(
        "invoke",
        br#"{"service":"acct/fixture","tool":"echo","args":"{\"query\":1}"}"#.to_vec(),
    )
    .await?;
    let Output::Failed(failure) = output else {
        panic!("a nested call with arguments echo does not take is refused: {output:?}");
    };
    assert!(failure.contains("invalid arguments"), "{failure}");

    host.flush().await?;
    let (calls, _) = host
        .host
        .calls(
            "acct/fixture",
            CallPage {
                service: None,
                project: None,
                tool: Some("echo".to_owned()),
                event: None,
                q: None,
                outcome: None,
                since: None,
                until: None,
                before: None,
                limit: 20,
            },
        )
        .await?;
    let refused = calls
        .iter()
        .filter(|c| c.outcome == Outcome::Refused)
        .count();
    assert_eq!(refused, 5, "{calls:?}");
    assert!(
        calls.iter().all(|c| c.outcome != Outcome::Failed),
        "{calls:?}"
    );
    Ok(())
}
