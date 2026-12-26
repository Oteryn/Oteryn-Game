//! Crystal's carried Secret Agent tool action rolls before applying any tool effect.
use crate::reward_bag::reward_bag_bounded_draw;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentTools<'a> {
    #[serde(borrow)]
    jammed: [(&'a str, u32); 3],
    chance: u64,
    draw: u64,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static AGENT_TOOLS: std::sync::LazyLock<AgentTools<'static>> = std::sync::LazyLock::new(|| {
    let data: AgentTools =
        serde_json::from_str(include_str!("../../../../content/items/secret-agent.json"))
            .expect("invalid secret-agent content");
    assert!(data.chance <= data.draw && data.draw > 0);
    data
});

#[test]
fn loads_agent_tools() {
    std::sync::LazyLock::force(&AGENT_TOOLS);
}

/// The three tools transform to their jammed successor and decay back to this form.
pub fn jammed_successor(key: &str) -> Option<u32> {
    AGENT_TOOLS
        .jammed
        .iter()
        .find_map(|&(item, after)| (key == item).then_some(after))
}

/// Select the same outcome for every retry of this exact session command.
pub fn jams(session: [u8; 16], command: u64, item: [u8; 16]) -> bool {
    reward_bag_bounded_draw(session, command, item, 4, AGENT_TOOLS.draw)
        .is_some_and(|roll| roll < AGENT_TOOLS.chance)
}
