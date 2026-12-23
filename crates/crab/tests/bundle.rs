use berm_api::{Manifest, project::Listing, reference::Reference, skill::Skills};
use crab_agent::bundle::{Bundle, License};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn manifest(tools: Value) -> Manifest {
    serde_json::from_value(json!({
        "name": "notes",
        "version": "0.1.0",
        "description": "Notes your agent keeps",
        "homepage": "https://example.com",
        "readme": "word ".repeat(40),
        "tools": tools,
    }))
    .unwrap()
}

fn tool(name: &str, anonymous: bool, prompts: &[&str]) -> Value {
    json!({
        "name": name,
        "description": format!("{name} a note"),
        "parameters": {"type": "object"},
        "public": true,
        "anonymous": anonymous,
        "prompts": prompts,
    })
}

fn read(dir: &Path, path: &str) -> Value {
    serde_json::from_slice(&fs::read(dir.join(path)).unwrap()).unwrap()
}

#[test]
fn every_format_points_at_the_service_mcp_server_and_carries_the_listing() {
    let reference: Reference = "acme/notes".parse().unwrap();
    let manifest = manifest(json!([
        tool("remember", false, &["remember standup moved", "note the door code", "save this"]),
        tool("recall", false, &["what did I save", "read my notes", "last note?"]),
        {"name": "tick", "description": "internal", "parameters": {"type": "object"}, "prompts": ["never shown"]},
    ]));
    let listing = Listing {
        category: Some("Productivity".into()),
        privacy: Some("https://example.com/privacy".parse().unwrap()),
        terms: Some("https://example.com/terms".parse().unwrap()),
        support: Some("https://example.com/support".parse().unwrap()),
        declines: ["delete all", "email them", "weather", "a fourth"]
            .map(String::from)
            .to_vec(),
        ..Listing::default()
    };
    let bundle = Bundle {
        reference: &reference,
        manifest: &manifest,
        listing: &listing,
        license: Some(License::Spdx("MIT".into())),
        skills: Skills::default(),
        logo: Some((b"<svg/>".to_vec(), "svg")),
    };
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("notes");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("stale"), "").unwrap();
    bundle.write(&out).unwrap();
    assert!(!out.join("stale").exists());

    let url = "https://acme.crabtalk.app/notes";
    let mcp = read(&out, "mcp.json");
    assert_eq!(mcp["mcpServers"]["notes"]["url"], url);
    assert_eq!(mcp["mcpServers"]["notes"]["type"], "streamable-http");
    assert_eq!(
        mcp["mcpServers"]["notes"]["extensions"]["com.openai"]["auth"]["type"],
        "oauth"
    );
    assert_eq!(read(&out, ".mcp.json")["mcpServers"]["notes"]["url"], url);
    assert_eq!(
        read(&out, "mcp_config.json")["mcpServers"]["notes"]["url"],
        url
    );

    let plugin = read(&out, "plugin.json");
    let openai = &plugin["extensions"]["com.openai"];
    assert_eq!(
        openai["interface"]["shortDescription"],
        "Notes your agent keeps"
    );
    assert_eq!(openai["interface"]["logo"], "./assets/logo.svg");
    assert_eq!(
        openai["interface"]["defaultPrompt"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let cases = &openai["review"]["test_cases"];
    assert_eq!(cases["positive"].as_array().unwrap().len(), 5);
    assert_eq!(cases["negative"].as_array().unwrap().len(), 3);
    assert_eq!(cases["positive"][0]["tools_triggered"], json!(["remember"]));
    assert!(plugin.get("repository").is_none());

    assert_eq!(
        read(&out, ".claude-plugin/plugin.json")["icon"],
        "./assets/logo.svg"
    );
    assert_eq!(read(&out, ".claude-plugin/plugin.json")["license"], "MIT");
    assert_eq!(
        read(&out, ".antigravity-plugin/plugin.json")["logo"],
        "assets/logo.svg"
    );
    assert_eq!(fs::read(out.join("assets/logo.svg")).unwrap(), b"<svg/>");
    assert!(
        bundle
            .missing()
            .iter()
            .all(|(_, missing)| missing.is_empty())
    );
}

#[test]
fn auth_follows_which_tools_take_anonymous_calls_and_gaps_are_named() {
    let reference: Reference = "acme/notes".parse().unwrap();
    let listing = Listing::default();
    for (tools, kind) in [
        (json!([tool("a", true, &[]), tool("b", true, &[])]), "none"),
        (
            json!([tool("a", true, &[]), tool("b", false, &[])]),
            "mixed",
        ),
    ] {
        let manifest = manifest(tools);
        let bundle = Bundle {
            reference: &reference,
            manifest: &manifest,
            listing: &listing,
            license: None,
            skills: Skills::default(),
            logo: None,
        };
        let dir = tempfile::tempdir().unwrap();
        bundle.write(dir.path()).unwrap();
        let mcp = read(dir.path(), "mcp.json");
        assert_eq!(
            mcp["mcpServers"]["notes"]["extensions"]["com.openai"]["auth"]["type"],
            kind
        );
        let missing = bundle.missing();
        let chatgpt = &missing
            .iter()
            .find(|(name, _)| *name == "ChatGPT")
            .unwrap()
            .1;
        assert!(chatgpt.iter().any(|gap| gap.contains("logo")));
        assert!(chatgpt.iter().any(|gap| gap.contains("listing.privacy")));
    }
}

#[test]
fn claude_needs_a_license_and_a_readme_its_directory_takes() {
    let reference: Reference = "acme/notes".parse().unwrap();
    let listing = Listing::default();
    let gaps = |license, readme: &str| {
        let mut manifest = manifest(json!([]));
        manifest.readme = readme.into();
        let bundle = Bundle {
            reference: &reference,
            manifest: &manifest,
            listing: &listing,
            license,
            skills: Skills::default(),
            logo: None,
        };
        let dir = tempfile::tempdir().unwrap();
        bundle.write(dir.path()).unwrap();
        let missing = bundle.missing();
        let claude = &missing
            .iter()
            .find(|(name, _)| *name == "Claude")
            .unwrap()
            .1;
        (claude.len(), fs::read(dir.path().join("LICENSE")).ok())
    };
    let enough = "word ".repeat(40);
    let (complete, file) = gaps(Some(License::File(b"MIT".to_vec())), &enough);
    assert_eq!(file.as_deref(), Some(b"MIT".as_slice()));
    assert_eq!(gaps(None, &enough).0, complete + 1);
    assert_eq!(gaps(None, "# Notes").0, complete + 2);
}
