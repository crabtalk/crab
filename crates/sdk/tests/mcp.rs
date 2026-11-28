use berm_api::ToolSpec;
use crabtalk_sdk::mcp::{Action, Found, Tool};
use serde_json::{self, json};

#[test]
fn discovery_does_not_return_schemas_and_query_refuses_writes() {
    let found = Found {
        service: "owner/reader".into(),
        description: "Read pages".into(),
        tools: vec![Tool {
            name: "read".into(),
            title: Some("Read a page".into()),
        }],
    };
    assert_eq!(
        serde_json::to_value(found).unwrap(),
        json!({"service":"owner/reader", "description":"Read pages", "tools":[{"name":"read", "title":"Read a page"}]})
    );
    let mut tool: ToolSpec = serde_json::from_value(
        json!({"name":"write", "description":"Write", "parameters":{"type":"object"}}),
    )
    .unwrap();
    assert!(
        Action::Query
            .check_tool(&tool)
            .unwrap_err()
            .contains("use call")
    );
    assert!(Action::Call.check_tool(&tool).is_ok());
    tool.query = true;
    assert!(Action::Query.check_tool(&tool).is_ok());
}

#[test]
fn crab_uris_name_a_readme_or_a_skill_file_by_the_hosts_address_shape() {
    use crabtalk_sdk::mcp::Resource;
    for (uri, segments, expected) in [
        ("crab://acme/svc", 2, Some(Resource::Readme("acme/svc"))),
        ("crab://svc", 1, Some(Resource::Readme("svc"))),
        (
            "crab://acme/skills/skills/guide/references/a.md",
            2,
            Some(Resource::Skill {
                service: "acme/skills",
                skill: "guide",
                path: "references/a.md",
            }),
        ),
        (
            "crab://svc/skills/guide/SKILL.md",
            1,
            Some(Resource::Skill {
                service: "svc",
                skill: "guide",
                path: "SKILL.md",
            }),
        ),
        ("crab://svc", 2, None),
        ("crab://acme/svc/other/guide/SKILL.md", 2, None),
        ("crab://acme/svc/skills/guide", 2, None),
        ("crab://acme//skills/guide/SKILL.md", 2, None),
        ("skill://guide/SKILL.md", 1, None),
    ] {
        assert_eq!(Resource::parse(uri, segments), expected, "{uri}");
    }
}
