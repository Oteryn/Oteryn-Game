//! Non-vetoing PrepareDeath rewards keyed by creature (q115 Poltergeist outfits).
//! Content owns the rule table so the L1 death-event policy needs no quest crate.

/// A non-vetoing PrepareDeath callback. Room coordinates use the published
/// world's source frame and eligibility is frozen at lethal HP publication.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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
    pub achievement: Option<&'static str>,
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
static PREPARE_DEATH_REWARDS: std::sync::LazyLock<
    Result<Vec<PrepareDeathReward>, serde_json::Error>,
> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/prepare-death-rewards.json"
    ))
});

#[test]
fn prepare_death_rewards_load() -> Result<(), &'static serde_json::Error> {
    let rules = PREPARE_DEATH_REWARDS.as_ref()?;
    assert!(!rules.is_empty());
    assert!(
        rules
            .iter()
            .all(|rule| rule.room[0] <= rule.room[2] && rule.room[1] <= rule.room[3])
    );
    Ok(())
}

pub fn prepare_death_reward(creature: &str) -> Option<&'static PrepareDeathReward> {
    PREPARE_DEATH_REWARDS
        .as_ref()
        .ok()?
        .iter()
        .find(|rule| rule.creature == creature)
}

pub fn is_prepare_death_transition(transition: &str) -> bool {
    PREPARE_DEATH_REWARDS
        .as_ref()
        .is_ok_and(|rules| rules.iter().any(|rule| rule.transition == transition))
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
