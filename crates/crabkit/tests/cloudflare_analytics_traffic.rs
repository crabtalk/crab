use berm_lang::test;
use crabkit::cloudflare_analytics::traffic::Site;

const ZONE: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn find_refuses_a_hostname_that_is_not_a_domain_before_asking_cloudflare() {
    for hostname in [
        "",
        "example.com&per_page=50",
        "exa mple.com",
        "-example.com",
    ] {
        assert!(Site::find("CLOUDFLARE", hostname).is_err(), "{hostname:?}");
    }
    assert!(test::fetched().is_empty());
}

#[test]
fn find_asks_for_the_normalized_hostname_then_its_parent() {
    let zones = "https://api.cloudflare.com/client/v4/zones";
    test::respond(
        "GET",
        &format!("{zones}?name=www.example.com"),
        200,
        br#"{"result":[]}"#,
    );
    let found = format!(r#"{{"result":[{{"id":"{ZONE}"}}]}}"#);
    test::respond(
        "GET",
        &format!("{zones}?name=example.com"),
        200,
        found.as_bytes(),
    );

    let site = Site::find("CLOUDFLARE", " WWW.Example.com. ")
        .unwrap()
        .unwrap();
    assert_eq!(site.zone_id(), ZONE);
    assert_eq!(test::fetched().len(), 2);
}
