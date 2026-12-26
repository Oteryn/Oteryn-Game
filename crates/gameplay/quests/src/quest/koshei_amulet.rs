//! Crystal 201189f8, action_boss.lua:4-8; storages.lua:934 (RewardDoor=41351).
use super::mechanic_tables;
use super::world_callbacks::{Callback, Position};
use serde::Deserialize;

crate::quest::native_facts::objects::facts!("koshei-amulet.json",
    key: &'static str => text,
    sundial: &'static str => text,
    tomb_entry: &'static str => text,
    tomb_entered: &'static str => text,
    tomb_seal: &'static str => text,
    track: &'static str => text,
    quest: &'static str => text,
    donor: &'static str => text,
    failure: &'static str => text,
    success: &'static str => text,
    statue_prefix: &'static str => text,
    coffin: Position => position,
    sundial_position: Position => position,
    ordinal: u8 => u8,
    statue: u16 => u16,
    turned: u16 => u16,
    closed: u16 => u16,
    opened: u16 => u16,
    dial: u16 => u16,
    reset_ms: u32 => u32,
);

pub const KEY: &str = FACTS.key;
pub const SUNDIAL: &str = FACTS.sundial;
pub const TOMB_ENTRY: &str = FACTS.tomb_entry;
pub const TOMB_ENTERED: &str = FACTS.tomb_entered;
pub const TOMB_SEAL: &str = FACTS.tomb_seal;
pub const TRACK: &str = FACTS.track;

pub fn callback() -> Result<Callback, String> {
    let rows = super::world_callbacks::parse(include_str!(
        "../../../../../content/quests/world-callbacks/koshei-amulet.json"
    ))?;
    let [row]: [Callback; 1] = rows
        .try_into()
        .map_err(|_| "expected one Koshei callback")?;
    if row.key != KEY
        || row.quest != FACTS.quest
        || !matches!(row.storage.as_slice(), [step] if step.track == TRACK)
    {
        return Err("invalid Koshei callback".into());
    }
    Ok(row)
}

/// A catacomb statue and the appearance that the sundial needs it to have.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Statue {
    position: Position,
    appearance: u16,
}

/// The retained catacombs have the closed coffin and five unturned statues.
pub(super) fn catacomb_access() -> Result<Vec<Callback>, String> {
    let donor = FACTS.donor;
    let statues = &mechanic_tables::get().koshei_statues;
    let mut callbacks = Vec::new();
    for Statue { position, .. } in statues {
        let Position { x, y, .. } = position;
        callbacks.push(serde_json::json!({
            "key": format!("{}{x}-{y}", FACTS.statue_prefix),
            "quest": FACTS.quest,
            "trigger": "use",
            "selector": {"native": {
                "position": position, "ordinal": FACTS.ordinal, "appearance": FACTS.statue
            }},
            "lever": [FACTS.statue, FACTS.turned],
            "reversible": true,
            "passages": [], "teleport": null, "storage": [], "offerings": [],
            "return_on_failure": false, "failure_message": null, "success_message": null,
            "sources": [donor]
        }));
    }
    let coffin = FACTS.coffin;
    let mut world_requirements: Vec<_> = statues
        .iter()
        .map(|statue| {
            serde_json::json!({"position": statue.position, "appearance": statue.appearance})
        })
        .collect();
    world_requirements.push(serde_json::json!({"position": coffin, "appearance": FACTS.closed}));
    callbacks.push(serde_json::json!({
        "key": SUNDIAL,
        "quest": FACTS.quest,
        "trigger": "use",
        "selector": {"native": {
            "position": FACTS.sundial_position, "ordinal": FACTS.ordinal, "appearance": FACTS.dial
        }},
        "lever": null, "reversible": false,
        "passages": [{"position": coffin, "appearance": FACTS.closed, "replacement": FACTS.opened}],
        "effects": {"passages_reset_after_ms": FACTS.reset_ms},
        "world_requirements": world_requirements,
        "teleport": null, "storage": [], "offerings": [],
        "return_on_failure": false, "failure_message": FACTS.failure, "success_message": FACTS.success,
        "sources": [donor]
    }));
    super::world_callbacks::parse(
        &serde_json::json!({
            "schema": 1, "callbacks": callbacks
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn koshei_sundial_requires_all_five_statues_and_opens_coffin_for_two_minutes()
    -> Result<(), String> {
        let callbacks = catacomb_access()?;
        let (sundial, statues) = callbacks.split_last().ok_or("Koshei sundial")?;
        assert_eq!(statues.len(), 5);
        assert_eq!(sundial.effects.passages_reset_after_ms, Some(120_000));
        assert_eq!(sundial.world_requirements.len(), 6);
        let [coffin] = sundial.passages.as_slice() else {
            return Err("one Koshei coffin".into());
        };
        assert_eq!((coffin.appearance, coffin.replacement), (162, Some(167)));
        for (statue, requirement) in statues.iter().zip(&sundial.world_requirements) {
            let binding = statue.selector.native.as_ref().ok_or("native statue")?;
            assert_eq!(binding.position, requirement.position);
            assert_eq!(statue.lever, Some([2063, 2062]));
            assert!(statue.reversible);
        }
        assert!(callbacks.iter().all(|callback| !callback.has_state()));
        Ok(())
    }
}
