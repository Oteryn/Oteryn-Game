//! Session-owned expert fight modes. World and skull facts always come from fenced SQL reads.

use oteryn_gameplay_combat_rules::pvp::ExpertMode as RuleMode;
use oteryn_protocol_oteryn::pvp_expert::ExpertMode;

pub fn effective_mode(mode: ExpertMode, black: bool) -> RuleMode {
    match mode {
        ExpertMode::Dove => RuleMode::Dove,
        ExpertMode::WhiteHand => RuleMode::WhiteHand,
        ExpertMode::YellowHand => RuleMode::YellowHand,
        ExpertMode::RedFist if black => RuleMode::Dove,
        ExpertMode::RedFist => RuleMode::RedFist,
    }
}
