use super::*;
use crate::target_move::{
    CommandStatus, WalkDisposition, WalkResponse, WalkState, apply, cancel, request, view,
};

#[test]
fn forecast_matches_all_fixed_waterfall_steps() -> Result<(), Box<dyn std::error::Error>> {
    let routes: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/callback-routes.json"
    ))?;
    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/shared-access-callbacks.json"
    ))?;
    let keys = routes["waterfalls"].as_array().ok_or("waterfall routes")?;
    assert_eq!(routes["waterfall_action"], 50022);
    assert_eq!(keys.len(), EDGES.len());
    let pos = |p: ActorPosition| serde_json::json!({"x":p.x,"y":p.y,"floor":p.floor});
    for key in keys {
        let callback = source["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .find(|c| &c["key"] == key)
            .ok_or("waterfall callback")?;
        assert_eq!(callback["trigger"], "step_in");
        assert_eq!(callback["selector"]["action"], routes["waterfall_action"]);
        let edge = EDGES
            .iter()
            .find(|e| pos(e.source) == callback["selector"]["position"])
            .ok_or("missing forecast")?;
        assert_eq!(pos(edge.landing), callback["teleport"]);
        let p = edge.landing;
        let coordinates = format!("({}, {}, {})", p.x, p.y, -p.floor);
        assert!(edge.en.contains(&coordinates) && edge.pl.contains(&coordinates));
    }
    Ok(())
}

#[test]
fn hint_preserves_original_click_and_yields_to_refusal_and_cancel() {
    let mut state = WalkState {
        selected: true,
        ..Default::default()
    };
    let cliff = tile(32966, 32626, -5);
    assert_eq!(request(&mut state, cliff), Some(cliff));
    assert!(view::feedback(&state).is_some_and(|s| s.contains("(32968, 32626, 5)")));
    apply(
        &mut state,
        WalkResponse {
            status: CommandStatus::Accepted,
            disposition: Some(WalkDisposition::Accepted),
        },
    );
    assert_eq!(state.goal, Some(cliff));
    assert_eq!(view::feedback(&state), warning(cliff));
    cancel(&mut state);
    assert_eq!(view::feedback(&state), state.feedback);
    assert_eq!(request(&mut state, cliff), Some(cliff));
    apply(
        &mut state,
        WalkResponse {
            status: CommandStatus::Rejected,
            disposition: Some(WalkDisposition::Rejected),
        },
    );
    assert_eq!(view::feedback(&state), Some("Walk request refused"));
    assert!(warning(tile(32966, 32626, -6)).is_none());
    assert!(warning(tile(32968, 32630, -7)).is_none());
}
