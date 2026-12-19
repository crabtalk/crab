use crab_robots::Robots;

#[test]
fn a_named_group_with_only_an_empty_disallow_allows_everything() {
    let robots = Robots::from("User-agent: *\nDisallow: /\n\nUser-agent: Example\nDisallow:\n");
    let applied = robots.applied("Example/1.0");
    assert_eq!(applied.name, "Example");
    assert!(applied.allows("/page"));
    assert!(!robots.applied("Other/1.0").allows("/page"));
}

#[test]
fn paths_compare_percent_encoded() {
    let robots = Robots::from("User-agent: *\nDisallow: /café\nDisallow: /a%2fb\n");
    let applied = robots.applied("Example");
    assert!(!applied.allows("/caf%C3%A9/menu"));
    assert!(!applied.allows("/a%2Fb"));
    assert!(applied.allows("/cafe"));
}
