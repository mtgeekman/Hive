//! Phase 7b.1 review findings on the protocol: a permission request whose user-interaction flag
//! is null (RV6), or whose suggestions are (re-review RR3).

use hive_protocol::{CliRequestKind, Event, parse};
use serde_json::json;

/// RV6: the flag is a field Hive added in 7b.1; JavaScript writes a missing flag as null, which
/// must not make the whole request unreadable (answered with an error, and no card shown).
#[test]
fn rv6_a_null_flag_leaves_the_request_readable() {
    for flag in [json!(null), json!(false)] {
        let line = json!({"type": "control_request", "request_id": "r1", "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"},
            "tool_use_id": "toolu_1", "requires_user_interaction": flag}});
        let Event::ControlRequest(request) = parse(&line.to_string()) else {
            panic!("{flag}")
        };
        let CliRequestKind::CanUseTool(permission) = &request.kind else {
            panic!("{flag}: {:?}", request.kind)
        };
        assert!(!permission.requires_user_interaction, "{flag}");
    }
}

/// RR3: RV6's sibling. Suggestions written as null must not make the request unreadable either.
#[test]
fn rr3_null_suggestions_leave_the_request_readable() {
    let line = json!({"type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"},
        "tool_use_id": "toolu_1", "permission_suggestions": null}});
    let Event::ControlRequest(request) = parse(&line.to_string()) else {
        panic!()
    };
    let CliRequestKind::CanUseTool(permission) = &request.kind else {
        panic!("{:?}", request.kind)
    };
    assert!(permission.suggestions.is_empty());
    assert!(!permission.can_allow_always());
}
