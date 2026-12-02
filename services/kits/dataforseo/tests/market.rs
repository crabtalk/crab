use berm_lang::{
    serde_json::{self, Value, json},
    test,
};
use dataforseo::Market;

const VOLUME: &str = "https://api.dataforseo.com/v3/keywords_data/google_ads/search_volume/live";

fn market() -> Market {
    Market {
        location: 2840,
        language: "en".into(),
    }
}

#[test]
fn volumes_send_every_keyword_in_one_task_with_basic_authentication() {
    let answer = json!({"status_code":20000,"status_message":"Ok.","tasks":[{"status_code":20000,"status_message":"Ok.","result":[
        {"keyword":"mcp hosting","search_volume":880,"monthly_searches":[{"year":2026,"month":11,"search_volume":1000}]},
        {"keyword":"mcp cron","search_volume":null,"monthly_searches":null}
    ]}]});
    test::respond("POST", VOLUME, 200, &serde_json::to_vec(&answer).unwrap());
    let volumes = market()
        .volumes(&["mcp hosting".into(), "mcp cron".into()])
        .unwrap();
    assert_eq!(volumes[0].keyword, "mcp hosting");
    assert_eq!(volumes[0].volume, Some(880));
    assert_eq!(
        (
            volumes[0].monthly[0].year,
            volumes[0].monthly[0].month,
            volumes[0].monthly[0].volume
        ),
        (2026, 11, Some(1000))
    );
    assert_eq!(volumes[1].volume, None);
    assert!(volumes[1].monthly.is_empty());

    let [request] = &test::fetched()[..] else {
        panic!("one request")
    };
    assert_eq!(
        request.header("Authorization"),
        Some("Basic {secret:DATAFORSEO_AUTH_TOKEN}")
    );
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(
        body,
        json!([{"keywords":["mcp hosting","mcp cron"],"location_code":2840,"language_code":"en"}])
    );
}

#[test]
fn a_failed_task_is_an_error() {
    let answer = json!({"status_code":20000,"status_message":"Ok.","tasks":[{"status_code":40501,"status_message":"Invalid Field.","result":null}]});
    test::respond("POST", VOLUME, 200, &serde_json::to_vec(&answer).unwrap());
    let error = market()
        .volumes(&["mcp hosting".into()])
        .unwrap_err()
        .to_string();
    assert!(error.contains("40501"), "{error}");
}

#[test]
fn more_keywords_than_one_request_takes_are_refused_unsent() {
    let keywords = vec![String::from("k"); dataforseo::KEYWORDS + 1];
    assert!(market().volumes(&keywords).is_err());
    assert!(test::fetched().is_empty());
}
