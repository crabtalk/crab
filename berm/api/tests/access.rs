use berm_api::{Access, ToolSpec};
use serde_json::json;

#[test]
fn tool_access_admits_signed_in_callers_and_anonymous_ones_where_declared() {
    let mut tool: ToolSpec = serde_json::from_value(json!({
        "name": "echo", "description": "", "parameters": {}
    }))
    .unwrap();
    for (access, expected) in [
        (None, [false, false]),
        (Some(Access::Internal), [false, false]),
        (Some(Access::Public), [false, true]),
        (Some(Access::Anonymous), [true, true]),
    ] {
        tool.set_access(access);
        let actual = [false, true].map(|signed_in| tool.callable_by(signed_in));
        assert_eq!(actual, expected, "{access:?}");
    }
    tool.socket = true;
    assert_eq!(
        [false, true].map(|signed_in| tool.callable_by(signed_in)),
        [false; 2],
        "a socket tool takes no calls"
    );
}
