//! Crystal 201189f8 data-global/npc/hairycles.lua:223-237.
//! Quest-gated aid. Check the session copy before taking the conversation lock.
use super::*;
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Aid {
    npc: String,
    keyword: String,
    track: String,
    minimum: i64,
    health: u32,
    refusal: String,
    heal_effect: u16,
    fire_effect: u16,
    poison_effect: u16,
}

static AID: LazyLock<Result<Aid, serde_json::Error>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/npcs/quest-healing.json"
    ))
});

pub(super) fn request<H: NpcHost>(
    admission: &super::host::NpcOwner<'_, '_, '_, '_, H>,
    command: super::host::UseCommand,
    npc: &str,
    text: &str,
) -> Option<(&'static Aid, bool)> {
    let aid = AID.as_ref().ok()?;
    if npc != aid.npc || !oteryn_gameplay_npc::greeting::words(text).contains(&aid.keyword) {
        return None;
    }
    let sessions = admission.host.quest_sessions().lock().ok()?;
    let copy = sessions.get(&command.game_session_id)?.copy.as_ref()?;
    let tracks = copy.read_tracks(admission.quest_catalogue.as_ref()?)?;
    Some((
        aid,
        tracks
            .get(&aid.track)
            .is_some_and(|value| *value >= aid.minimum),
    ))
}

impl Aid {
    pub(super) fn treat(
        &self,
        unlocked: bool,
        health: u32,
        has: impl Fn(ConditionType) -> bool,
        cures: &mut Vec<ConditionType>,
    ) -> (u32, Option<u16>, &str) {
        if unlocked {
            if health < self.health {
                return (self.health, Some(self.heal_effect), "");
            }
            for (element, effect) in [
                (DotElement::Fire, self.fire_effect),
                (DotElement::Poison, self.poison_effect),
            ] {
                let kind = ConditionType::DamageOverTime(element);
                if has(kind) {
                    cures.push(kind);
                    return (health, Some(effect), "");
                }
            }
        }
        (health, None, &self.refusal)
    }
}
