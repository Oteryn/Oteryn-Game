//! Retained Crystal 9f5a72c bindings for immutable historical tool receipts.
//! Fresh painting belongs to `ice_islands_seals` and its three-distinct-target rule.
use super::world_callbacks::{Callback, Position};
crate::quest::native_facts::objects::facts!("ice-seal-paint.json",
    prefix: &'static str => text,
    questline: &'static str => text,
    paint: &'static str => text,
    mission: &'static str => text,
    seals: [Position; 3] => positions,
    quest: &'static str => text,
    item: &'static str => text,
    speech: &'static str => text,
    sources: [&'static str; 2] => texts,
    ordinal: u8 => u8,
    count: u16 => u16,
    effect: u16 => u16,
    appearance: u16 => u16,
    transform: u16 => u16,
    reset_ms: u32 => u32,
    questline_start: i64 => i64,
    questline_end: i64 => i64,
    mission_start: i64 => i64,
    mission_end: i64 => i64,
    phases: u8 => u8,
);

const _: () = assert!(FACTS.phases > 0 && FACTS.phases <= 10 && SEALS.len() <= 10);

pub const PREFIX: &str = FACTS.prefix;
pub const QUESTLINE: &str = FACTS.questline;
pub const PAINT: &str = FACTS.paint;
pub const MISSION: &str = FACTS.mission;
pub const SEALS: [Position; 3] = FACTS.seals;

/// Keep old receipt identities without exposing their repeatable counter as a
/// fresh alternative to the current distinct-target owner.
pub fn historical_only(key: &str) -> bool {
    let Some((site, phase)) = key
        .strip_prefix(PREFIX)
        .and_then(|suffix| suffix.split_once('-'))
    else {
        return false;
    };
    matches!((site.as_bytes(), phase.as_bytes()), ([s @ b'0'..=b'9'], [p @ b'0'..=b'9'])
        if usize::from(*s - b'0') < SEALS.len() && *p - b'0' < FACTS.phases)
}

pub fn callbacks() -> Result<Vec<Callback>, String> {
    let mut result = Vec::new();
    for (site, position) in SEALS.into_iter().enumerate() {
        for phase in 0..FACTS.phases {
            let last = phase + 1 == FACTS.phases;
            let phase = i64::from(phase);
            let value = serde_json::json!({"schema":1,"callbacks":[{
                "key":format!("{PREFIX}{site}-{phase}"),"quest":FACTS.quest,"trigger":"use",
                "selector":{"native":{"position":position,"ordinal":FACTS.ordinal,"appearance":FACTS.appearance},"position":position,"unique":null,"action":null,"appearance":FACTS.appearance},
                "requires_world_admission":true,"lever":null,"reversible":false,"passages":[],"teleport":null,
                "storage":[
                    {"track":QUESTLINE,"minimum":FACTS.questline_start,"maximum":FACTS.questline_start,"set":if last {FACTS.questline_end}else{FACTS.questline_start},"preserve":!last},
                    {"track":MISSION,"minimum":FACTS.mission_start,"maximum":FACTS.mission_start,"set":if last {FACTS.mission_end}else{FACTS.mission_start},"preserve":!last},
                    {"track":PAINT,"minimum":phase-1,"maximum":phase-1,"set":phase}
                ],
                "offerings":[],"item_on_target":{"item":FACTS.item,"count":FACTS.count,"replacement":null,"target_replacement":null,"reusable":!last,"selected_instance":true},
                "effects":{"transform":FACTS.transform,"reset_after_ms":FACTS.reset_ms,"player_speech":FACTS.speech,"magic":{"position":position,"effect":FACTS.effect}},
                "return_on_failure":false,"failure_message":null,"success_message":null,
                "sources":FACTS.sources
            }]});
            result.extend(super::world_callbacks::parse(&value.to_string())?);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_seals_keep_negative_initial_count_thirty_second_reset_and_final_cost()
    -> Result<(), String> {
        let all = callbacks()?;
        assert_eq!(all.len(), 9);
        assert!(all.iter().all(|callback| historical_only(&callback.key)));
        for key in [
            "oteryn:quest-callback/engitem-ice-seal-0-3",
            "oteryn:quest-callback/engitem-ice-seal-3-0",
            "oteryn:quest-callback/ice-islands/paint-seal-120",
            "oteryn:quest-callback/srv7-reliable-ram",
        ] {
            assert!(!historical_only(key));
        }
        for group in all.as_chunks::<3>().0 {
            assert_eq!(group[0].storage[2].minimum, -1);
            for (phase, c) in group.iter().enumerate() {
                assert_eq!(c.effects.reset_after_ms, Some(30000));
                assert_eq!(c.effects.transform, Some(7252));
                assert_eq!(
                    c.item_on_target.as_ref().map(|i| i.reusable),
                    Some(phase < 2)
                );
                assert!(super::super::source_world_objects::source_is_ready(c, 7178));
                assert!(!super::super::source_world_objects::source_is_ready(
                    c, 7252
                ));
            }
            assert_eq!(
                (
                    group[2].storage[0].set,
                    group[2].storage[1].set,
                    group[2].storage[2].set
                ),
                (9, 2, 2)
            );
        }
        Ok(())
    }
}
