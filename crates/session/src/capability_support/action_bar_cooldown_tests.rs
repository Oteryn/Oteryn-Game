use super::*;
#[test]
fn action_bar_item_cooldown_query_is_supported_and_gated() {
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&463));
    assert!(gated_routes().any(|(id, commands, _)| id == 463 && commands.contains(&6147)));
}
