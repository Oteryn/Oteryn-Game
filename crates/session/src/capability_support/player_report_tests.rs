use super::*;
use property_services::player_report as wire;

#[test]
fn gap_0585_player_report_routes_match_advertised_capabilities() {
    for (capability, expected) in [
        (
            wire::CAPABILITY_PLAYER_REPORT_V1,
            &[wire::COMMAND_TYPE_PLAYER_REPORT][..],
        ),
        (
            wire::CAPABILITY_RULE_VIOLATION_V1,
            &[
                wire::COMMAND_TYPE_NAMED_RULE_VIOLATION,
                wire::COMMAND_TYPE_RULE_VIOLATION_CONVERSATION,
            ][..],
        ),
    ] {
        assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
        let route = gated_routes().find(|(id, _, _)| *id == capability);
        assert_eq!(route, Some((capability, expected, &[][..])));
    }
}
