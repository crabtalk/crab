use berm_lang::{serde_json::Value, test};
use crabkit::search_console::{Dimension, Property, Search};

const QUERY: &str = "https://searchconsole.googleapis.com/webmasters/v3/sites/sc-domain%3Aexample.com/searchAnalytics/query";

#[test]
fn search_queries_the_encoded_property_with_no_token_of_its_own() {
    test::respond(
        "POST",
        QUERY,
        200,
        br#"{"rows":[{"keys":["mcp hosting"],"clicks":3,"impressions":120,"ctr":0.025,"position":8.4}]}"#,
    );
    let search = Search {
        filter: Some((Dimension::Page, "https://example.com/a".into())),
        ..Search::last(28, 1_796_205_600_000, Dimension::Query)
    };
    let rows = Property("sc-domain:example.com".into())
        .search(&search)
        .unwrap();
    assert_eq!(rows[0].key, "mcp hosting");
    assert_eq!((rows[0].clicks, rows[0].impressions), (3, 120));

    let [query] = &test::fetched()[..] else {
        panic!("one request")
    };
    assert_eq!(query.header("Authorization"), None);
    let body: Value = berm_lang::serde_json::from_slice(&query.body).unwrap();
    assert_eq!(body["startDate"], "2026-11-05");
    assert_eq!(body["endDate"], "2026-12-02");
    assert_eq!(body["dimensions"][0], "query");
    let filter = &body["dimensionFilterGroups"][0]["filters"][0];
    assert_eq!(filter["dimension"], "page");
    assert_eq!(filter["expression"], "https://example.com/a");
}

#[test]
fn last_counts_days_back_across_a_leap_day() {
    let search = Search::last(2, 1_709_337_540_000, Dimension::Date);
    assert_eq!(
        (search.start.as_str(), search.end.as_str()),
        ("2024-02-29", "2024-03-01")
    );
}

#[test]
fn sitemaps_read_googles_string_counts() {
    test::respond(
        "GET",
        "https://searchconsole.googleapis.com/webmasters/v3/sites/https%3A%2F%2Fexample.com%2F/sitemaps",
        200,
        br#"{"sitemap":[{"path":"https://example.com/sitemap.xml","lastDownloaded":"2026-12-01T00:00:00Z","isPending":false,"isSitemapsIndex":true,"errors":"1","warnings":"0","contents":[{"type":"web","submitted":"170"},{"type":"image","submitted":"4"}]}]}"#,
    );
    let sitemaps = Property("https://example.com/".into()).sitemaps().unwrap();
    assert_eq!(sitemaps[0].submitted, 174);
    assert_eq!((sitemaps[0].errors, sitemaps[0].warnings), (1, 0));
    assert!(sitemaps[0].index);
}
