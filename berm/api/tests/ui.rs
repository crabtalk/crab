use berm_api::{
    digest,
    project::Project,
    ui::{
        Bundle, Csp, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES, Meta, check_name, entry_for_tool,
    },
};
use std::{collections::BTreeMap, fs};

fn view(name: &str, html: &str) -> (String, Vec<u8>) {
    (name.to_owned(), html.as_bytes().to_vec())
}

#[test]
fn ui_bundle_packs_named_html_views_and_metadata() {
    let mut meta = BTreeMap::new();
    meta.insert(
        "inbox".to_owned(),
        Meta {
            tools: vec!["list".into(), "search".into()],
            title: Some("Feedback Inbox".into()),
            description: Some("Browse submitted feedback".into()),
            csp: Csp {
                connect_domains: vec!["https://api.example.com".into()],
                resource_domains: vec!["https://cdn.example.com".into()],
                ..Default::default()
            },
        },
    );
    let bundle = Bundle::new(
        [
            view("detail", "<!doctype html><p>detail</p>"),
            view("inbox", "<!doctype html><h1>inbox</h1>"),
        ],
        &meta,
    )
    .unwrap();

    assert_eq!(bundle.index.len(), 2);
    assert_eq!(bundle.index[0].name, "detail");
    assert_eq!(bundle.index[1].name, "inbox");
    assert_eq!(bundle.index[1].title.as_deref(), Some("Feedback Inbox"));
    assert_eq!(bundle.index[1].tools, vec!["list", "search"]);
    assert_eq!(
        bundle.index[1].digest,
        digest::of(b"<!doctype html><h1>inbox</h1>")
    );
    assert_eq!(
        bundle.file("inbox"),
        Some(&b"<!doctype html><h1>inbox</h1>"[..])
    );
    assert_eq!(
        bundle.file("detail"),
        Some(&b"<!doctype html><p>detail</p>"[..])
    );
    assert_eq!(bundle.file("missing"), None);
    assert_eq!(
        entry_for_tool(&bundle.index, "search").map(|e| e.name.as_str()),
        Some("inbox")
    );
    assert!(entry_for_tool(&bundle.index, "submit").is_none());

    let header = bundle.index[1].csp.header();
    assert!(header.contains("connect-src https://api.example.com"));
    assert!(header.contains("script-src 'unsafe-inline' https://cdn.example.com"));
    assert!(header.contains("frame-src 'none'"));
}

#[test]
fn ui_bundle_reads_disk_directory_and_enforces_limits() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("inbox.html"), "<h1>ok</h1>").unwrap();
    fs::write(dir.path().join(".DS_Store"), "ignored").unwrap();
    let bundle = Bundle::read(dir.path(), &BTreeMap::new()).unwrap();
    assert_eq!(bundle.index.len(), 1);
    assert_eq!(bundle.index[0].name, "inbox");
    assert_eq!(bundle.file("inbox"), Some(&b"<h1>ok</h1>"[..]));

    // Non-HTML files in the packed UI directory are refused.
    fs::write(dir.path().join("notes.txt"), "nope").unwrap();
    assert!(Bundle::read(dir.path(), &BTreeMap::new()).is_err());

    for bad in [
        "",
        "inbox.html",
        "Inbox",
        "views/inbox",
        "../inbox",
        ".hidden",
        "has space",
    ] {
        assert!(check_name(bad).is_err(), "{bad}");
    }

    let oversized = vec![b'a'; (MAX_FILE_BYTES + 1) as usize];
    assert!(Bundle::new([("big".into(), oversized)], &BTreeMap::new()).is_err());

    let five_two_mib: Vec<_> = (0..5)
        .map(|i| (format!("p{i}"), vec![b'a'; MAX_FILE_BYTES as usize]))
        .collect();
    const { assert!(5 * MAX_FILE_BYTES > MAX_TOTAL_BYTES) };
    assert!(Bundle::new(five_two_mib, &BTreeMap::new()).is_err());

    let too_many: Vec<_> = (0..=MAX_FILES)
        .map(|i| view(&format!("p{i}"), "<p>ok</p>"))
        .collect();
    assert!(Bundle::new(too_many, &BTreeMap::new()).is_err());

    let mut bad_meta = BTreeMap::new();
    bad_meta.insert("missing".into(), Meta::default());
    assert!(Bundle::new([view("inbox", "<p>ok</p>")], &bad_meta).is_err());

    for bad_domain in [
        "",
        "https://evil.com; script-src *",
        "javascript:alert(1)",
        "https://user:pass@example.com",
        "https://example.com?q=1",
    ] {
        let csp = Csp {
            connect_domains: vec![bad_domain.into()],
            ..Default::default()
        };
        assert!(csp.check().is_err(), "{bad_domain}");
    }
}

#[test]
fn project_reads_unquoted_ui_tables_and_auto_detects_ui_dist() {
    let dir = tempfile::tempdir().unwrap();
    let toml = r#"
[image]
name = "acme/feedback"

[ui.inbox]
title = "Inbox"
tools = ["list", "search"]
csp = { connect_domains = ["https://api.example.com"], resource_domains = ["*.cdn.example.com"] }
"#;
    let path = dir.path().join("crab.toml");
    fs::write(&path, toml).unwrap();
    let project = Project::read(&path).unwrap();
    assert_eq!(project.ui(dir.path()), None);

    fs::create_dir(dir.path().join("ui")).unwrap();
    assert_eq!(project.ui(dir.path()), Some(dir.path().join("ui")));

    fs::create_dir(dir.path().join("ui/dist")).unwrap();
    assert_eq!(project.ui(dir.path()), Some(dir.path().join("ui/dist")));

    let meta = &project.ui["inbox"];
    assert_eq!(meta.title.as_deref(), Some("Inbox"));
    assert_eq!(meta.tools, vec!["list", "search"]);
    assert_eq!(meta.csp.connect_domains, vec!["https://api.example.com"]);
    assert_eq!(meta.csp.resource_domains, vec!["*.cdn.example.com"]);
}
