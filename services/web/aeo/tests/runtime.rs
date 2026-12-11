//! The audit on a test host: answering a domain's recent audit from storage,
//! reading one stored audit, and querying the stored audits.

use anyhow::{Result, bail};
use berm::{Caller, Client};
use berm_api::Output;
use berm_build::fixture;
use berm_host::test::{self, TestHost};
use serde_json::{Value, json};
use std::sync::OnceLock;

const SERVICE: &str = "crabtalk/aeo";
const MINUTE: u64 = 60_000;

async fn host() -> Result<TestHost> {
    static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();
    let image = match IMAGE.get() {
        Some(image) => image,
        None => {
            let image = if std::env::var_os(fixture::variable("crab-aeo")).is_some() {
                fixture::image("crab-aeo")?
            } else {
                test::build("crab-aeo")?
            };
            IMAGE.get_or_init(|| image)
        }
    };
    let host = TestHost::open(1_000_000).await?;
    host.deploy(SERVICE, image).await?;
    Ok(host)
}

async fn call(host: &TestHost, tool: &str, input: Value) -> Result<Value> {
    let invoked = host
        .host
        .execute(
            SERVICE,
            tool,
            serde_json::to_vec(&input)?,
            Some(Caller::Account {
                id: "caller".into(),
                owner: false,
            }),
            None,
            Client::default(),
        )
        .await?;
    match invoked.result {
        Output::Done(result) => Ok(serde_json::from_str(&result)?),
        Output::Failed(error) => bail!("{tool} failed: {error}"),
    }
}

/// A site answering its home page, and, as asked, `llms.txt` and an API
/// catalog; every other request it is sent fails.
fn site(host: &TestHost, domain: &str, llms: bool, catalog: bool) {
    host.arrange("GET", &format!("https://{domain}/"), 200, "<p>Home</p>");
    if llms {
        host.arrange(
            "GET",
            &format!("https://{domain}/llms.txt"),
            200,
            "# Site\n",
        );
    }
    if catalog {
        host.arrange(
            "GET",
            &format!("https://{domain}/.well-known/api-catalog"),
            200,
            "{\"linkset\":[]}",
        );
    }
}

fn home_reads(host: &TestHost, domain: &str) -> usize {
    host.fetched()
        .iter()
        .filter(|request| request.url == format!("https://{domain}/") && request.method == "GET")
        .count()
}

#[tokio::test]
async fn a_domain_audited_in_the_last_ten_minutes_answers_that_audit() -> Result<()> {
    let host = host().await?;
    site(&host, "a.example", false, false);
    let first = call(&host, "audit", json!({"site": "a.example"})).await?;
    assert_eq!(first["cached"], false);
    let reads = home_reads(&host, "a.example");

    host.advance(10 * MINUTE - 1);
    let again = call(&host, "audit", json!({"site": "https://a.example/pricing"})).await?;
    assert_eq!(again["cached"], true);
    assert_eq!(again["audited_at"], first["audited_at"]);
    assert_eq!(home_reads(&host, "a.example"), reads);

    host.advance(1);
    let fresh = call(&host, "audit", json!({"site": "a.example"})).await?;
    assert_eq!(fresh["cached"], false);
    assert!(home_reads(&host, "a.example") > reads);
    Ok(())
}

fn domains(page: &Value) -> Vec<(String, u64)> {
    page["audits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|audit| {
            (
                audit["domain"].as_str().unwrap().to_owned(),
                audit["rank"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn failed(page: &Value, check: &str) -> u64 {
    page["failed"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["check"] == check)
        .unwrap()["failed"]
        .as_u64()
        .unwrap()
}

#[tokio::test]
async fn audits_rank_count_and_filter_the_stored_audits_a_page_at_a_time() -> Result<()> {
    let host = host().await?;
    site(&host, "a.example", false, false);
    site(&host, "b.example", true, false);
    site(&host, "c.example", true, true);
    let mut scores = Vec::new();
    for domain in ["a.example", "b.example", "c.example"] {
        scores
            .push(call(&host, "audit", json!({"site": domain})).await?["score"]["passed"].clone());
    }
    assert!(scores[0].as_u64() < scores[1].as_u64() && scores[1].as_u64() < scores[2].as_u64());

    let first = call(&host, "audits", json!({"limit": 2})).await?;
    assert_eq!(first["count"], 3);
    assert_eq!(failed(&first, "llms_txt"), 1);
    assert_eq!(failed(&first, "discovery_files"), 2);
    assert_eq!(
        domains(&first),
        [("c.example".into(), 1), ("b.example".into(), 2)]
    );
    let rest = call(&host, "audits", json!({"limit": 2, "after": first["next"]})).await?;
    assert_eq!(domains(&rest), [("a.example".into(), 3)]);
    assert!(rest["next"].is_null());
    assert_eq!(rest["count"], 3);

    let cohort = call(
        &host,
        "audits",
        json!({"domains": ["https://www.b.example/", "a.example", "z.example"]}),
    )
    .await?;
    assert_eq!(cohort["count"], 2);
    assert_eq!(cohort["missing"], json!(["z.example"]));
    assert_eq!(
        domains(&cohort),
        [("b.example".into(), 1), ("a.example".into(), 2)]
    );

    let failing = call(&host, "audits", json!({"failing": "discovery_files"})).await?;
    assert_eq!(failing["count"], 2);
    assert_eq!(
        domains(&failing),
        [("b.example".into(), 1), ("a.example".into(), 2)]
    );
    assert_eq!(failed(&failing, "discovery_files"), 2);
    Ok(())
}

#[tokio::test]
async fn a_stored_audit_is_read_without_reading_the_site_and_placed_among_the_rest() -> Result<()> {
    let host = host().await?;
    site(&host, "a.example", false, false);
    site(&host, "b.example", true, false);
    site(&host, "c.example", true, true);
    for domain in ["a.example", "b.example", "c.example"] {
        call(&host, "audit", json!({"site": domain})).await?;
    }
    let reads = home_reads(&host, "b.example");

    let stored = call(
        &host,
        "report",
        json!({"site": "https://www.b.example/docs"}),
    )
    .await?;
    assert_eq!(stored["report"]["domain"], "b.example");
    assert_eq!(stored["below"], 1);
    assert_eq!(stored["of"], 3);
    let scores: Vec<u64> = stored["scores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_u64().unwrap())
        .collect();
    assert_eq!(scores.len(), 10);
    assert_eq!(scores.iter().sum::<u64>(), 3);
    assert_eq!(home_reads(&host, "b.example"), reads);

    assert!(
        call(&host, "report", json!({"site": "z.example"}))
            .await?
            .is_null()
    );
    Ok(())
}
