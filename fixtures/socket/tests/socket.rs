//! WebSocket connections on a socket tool: the host holds each one, and the
//! tool runs only for the events on it.

use anyhow::Result;
use berm_api::{Output, host::Caller};
use berm_build::fixture;
use berm_host::{
    socket::{Frame, Socket},
    test::TestHost,
};
use std::time::Duration;

const CHAT: &str = "acct/chat";

fn caller() -> Caller {
    Caller {
        account: None,
        id: "acct".to_owned(),
        app: None,
        user: None,
        client: None,
        agent: None,
        member: false,
        key: None,
    }
}

async fn chat() -> Result<TestHost> {
    let host = TestHost::open(0).await?;
    host.deploy(CHAT, &fixture::image("berm-socket")?).await?;
    Ok(host)
}

async fn open(host: &TestHost) -> Result<Socket> {
    let mut socket = host
        .host
        .open_socket(CHAT, "room", Some(caller()), Default::default())
        .await?;
    assert_eq!(
        socket.frames.recv().await,
        Some(Frame::Text("welcome".into()))
    );
    Ok(socket)
}

async fn next(socket: &mut Socket) -> Option<Frame> {
    tokio::time::timeout(Duration::from_secs(5), socket.frames.recv())
        .await
        .expect("a frame arrives")
}

#[tokio::test]
async fn events_reach_the_tool_in_order_and_a_message_fans_out() -> Result<()> {
    let host = chat().await?;
    let mut alice = open(&host).await?;
    let mut bob = open(&host).await?;
    host.host.socket_message(&alice.id, "hi".into()).await?;
    assert_eq!(next(&mut alice).await, Some(Frame::Text("hi".into())));
    assert_eq!(next(&mut bob).await, Some(Frame::Text("hi".into())));

    host.host.socket_message(&alice.id, "close".into()).await?;
    assert_eq!(next(&mut alice).await, Some(Frame::Close(1000)));
    host.host.close_socket(&alice.id, 1000).await;
    host.host
        .socket_message(&bob.id, "still here".into())
        .await?;
    assert_eq!(next(&mut bob).await, Some(Frame::Text("still here".into())));
    assert_eq!(next(&mut alice).await, None);
    Ok(())
}

#[tokio::test]
async fn a_socket_tool_takes_no_calls_and_an_ordinary_tool_no_connections() -> Result<()> {
    let host = chat().await?;
    let Err(refused) = host
        .host
        .open_socket(CHAT, "poke", Some(caller()), Default::default())
        .await
    else {
        panic!("poke is not a socket tool");
    };
    assert_eq!(refused.explain, Some("E0114"));
    let refused = host
        .host
        .call(
            CHAT,
            Some(&caller()),
            "room",
            br#"{"event":{}}"#.to_vec(),
            false,
        )
        .await
        .unwrap_err();
    assert_eq!(refused.status.as_u16(), 426);
    assert_eq!(refused.explain, Some("E0114"));
    Ok(())
}

#[tokio::test]
async fn a_service_sends_only_to_its_own_connections() -> Result<()> {
    let host = chat().await?;
    host.deploy("other/chat", &fixture::image("berm-socket")?)
        .await?;
    let mut alice = open(&host).await?;
    let args = format!(r#"{{"connection":"{}"}}"#, alice.id);
    let (_, poked) = host
        .host
        .call(
            "other/chat",
            Some(&caller()),
            "poke",
            args.clone().into_bytes(),
            false,
        )
        .await?;
    let Output::Failed(failure) = poked else {
        panic!("another service's connection is refused");
    };
    assert!(failure.contains("another service"), "{failure}");
    host.host
        .call(CHAT, Some(&caller()), "poke", args.into_bytes(), false)
        .await?;
    assert_eq!(next(&mut alice).await, Some(Frame::Text("poke".into())));
    Ok(())
}

#[tokio::test]
async fn an_idle_connection_holds_no_memory_and_only_opening_counts_a_run() -> Result<()> {
    let host = chat().await?;
    let alice = open(&host).await?;
    let memory = host.host.memory("acct");
    assert!(
        memory.services.values().all(|held| held.running == 0),
        "{memory:?}"
    );
    host.host.socket_message(&alice.id, "one".into()).await?;
    host.host.socket_message(&alice.id, "two".into()).await?;
    host.host.close_socket(&alice.id, 1000).await;
    let room = host
        .host
        .meters(CHAT)
        .await?
        .into_iter()
        .filter(|metered| metered.tool == "room")
        .fold((0, 0), |(runs, calls), metered| {
            (runs + metered.runs, calls + metered.calls)
        });
    assert_eq!(room, (1, 4));
    Ok(())
}
