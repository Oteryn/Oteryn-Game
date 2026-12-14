//! Non-vetoing PrepareDeath rewards keyed by creature (q115 Poltergeist outfits).
//! Content owns the rule table so the L1 death-event policy needs no quest crate.

/// A non-vetoing PrepareDeath callback. Room coordinates use the published
/// world's source frame and eligibility is frozen at lethal HP publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepareDeathReward {
    pub creature: &'static str,
    pub event: &'static str,
    pub corpse_item: &'static str,
    pub source_path: &'static str,
    pub source_sha256: [u8; 32],
    pub room: [i32; 5],
    pub transition: &'static str,
    pub received_track: &'static str,
    pub outfit: &'static str,
    pub outfit_grant: &'static str,
    pub outfit_provenance: &'static str,
    pub achievement: &'static str,
    pub notification: &'static str,
}

impl PrepareDeathReward {
    pub fn includes(&self, [x, y, z]: [i32; 3]) -> bool {
        let [x1, y1, x2, y2, floor] = self.room;
        z == floor && (x1..=x2).contains(&x) && (y1..=y2).contains(&y)
    }
}

// Crystal 201189f8 and Canary 47dfd51f, paleWormDeath:1–26.
// The generated quest-state catalogue already owns the Received transition;
// oteryn-gameplay-quests checks it with `valid_prepare_death_transition`.
const PREPARE_DEATH_REWARDS: &[PrepareDeathReward] = &[PrepareDeathReward {
    creature: "oteryn:creature.the_pale_worm",
    event: "paleWormDeath",
    corpse_item: "oteryn:item.tibia.i32702",
    source_path: "data-global/scripts/quests/feaster_of_souls/creaturescripts_pale_worm_death.lua",
    source_sha256: [
        0x3e, 0x49, 0x46, 0xec, 0x86, 0x1f, 0x34, 0x76, 0xc8, 0x43, 0x97, 0x6b, 0x29, 0x6f, 0x51,
        0x06, 0x89, 0x23, 0x89, 0x14, 0x54, 0xa7, 0x5f, 0x63, 0x70, 0x8c, 0x6f, 0x9b, 0x53, 0xc5,
        0x50, 0xa1,
    ],
    room: [33794, 31493, 33816, 31515, 14],
    transition: "oteryn:quest-transition/quest/u12_30/poltergeist_outfits/received/creature_event_1",
    received_track: "oteryn:quest-progress/quest/u12_30/poltergeist_outfits/received",
    outfit: "oteryn:outfit.poltergeist",
    outfit_grant: "oteryn:item-grant.outfit.1270-1271.base",
    outfit_provenance: "crystal-item-cosmetics-201189f-v1",
    achievement: "oteryn:achievement/beyonder",
    notification: "You unlocked the Poltergeist Outfit.",
}];

pub fn prepare_death_reward(creature: &str) -> Option<&'static PrepareDeathReward> {
    PREPARE_DEATH_REWARDS
        .iter()
        .find(|rule| rule.creature == creature)
}

pub fn is_prepare_death_transition(transition: &str) -> bool {
    PREPARE_DEATH_REWARDS
        .iter()
        .any(|rule| rule.transition == transition)
}

#[cfg(test)]
#[test]
fn poltergeist_prepare_death_uses_inclusive_room() -> Result<(), String> {
    let rule = prepare_death_reward("oteryn:creature.the_pale_worm").ok_or("Pale Worm")?;
    let [x1, y1, x2, y2, floor] = rule.room;
    assert!(rule.includes([x1, y1, floor]));
    assert!(rule.includes([x2, y2, floor]));
    assert!(!rule.includes([x1 - 1, y1, floor]));
    assert!(!rule.includes([x2, y2, floor + 1]));
    assert!(prepare_death_reward("oteryn:creature.the_unwelcome").is_none());
    assert!(is_prepare_death_transition(rule.transition));
    Ok(())
}
