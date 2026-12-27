//! Core part of `gameplay_transport::composed_admission::world_map`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod house_hireling_view;

use super::*;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterIcons {
    pub echo_name: String,
    cradle: (u8, u8, std::num::NonZeroU8),
    torment: (String, u8, u8),
    pub shield: (String, u8, u8, u16),
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static ENCOUNTER_ICONS: std::sync::LazyLock<EncounterIcons> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/presentations/encounter-icons.json"
    ))
    .expect("invalid embedded presentations/encounter-icons.json")
});

impl AdmissionOwners<'_, '_, '_> {
    /// Bundle runtimes own positive z; entry fixtures retain their authored frame.
    pub fn runtime_floor(&self, floor: i16) -> i16 {
        if self.bundle_map().is_some() {
            oteryn_protocol_oteryn::world_spatial::runtime_floor(floor)
        } else {
            floor
        }
    }

    pub fn observation(
        runtime: &ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
    ) -> WorldSpatialObservation {
        WorldSpatialObservation {
            content_generation: runtime.content_pin().client_artifact_digest(),
            actor_position: ActorPosition {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
        }
    }

    pub fn wire_observation(
        &self,
        runtime: &ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
    ) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: runtime.content_pin().client_artifact_digest(),
            actor_position: self.wire_position_frame(runtime)?.project(position)?,
        })
    }

    pub async fn observe_actor_position(
        &self,
        actor: ExactActorRef,
    ) -> Option<WorldSpatialObservation> {
        let wait = wait_runtime(RuntimeUser::View);
        let mut runtime = wait.held(self.runtime.lock().await);
        if let Some((_, state)) = runtime.house_observer(actor).ok()? {
            return self.wire_observation(
                &runtime,
                crate::foundation::MovementLocalPosition {
                    x: state.position.x,
                    y: state.position.y,
                    floor: state.position.floor,
                },
            );
        }
        let snapshot = runtime.borrow_movement_position().read(actor).ok()?;
        if snapshot.context() != runtime.pinned_movement_context() {
            return None;
        }
        self.wire_observation(&runtime, snapshot.position())
    }
}

/// Names an actor inside the one runtime scope and generation a view is taken from.
pub const fn slot_key(actor: ExactActorRef) -> (u32, u64) {
    (actor.actor_local_id(), actor.actor_local_generation())
}

/// Each key with its first value, as a search of the list from its start finds it.
pub fn first_by_key<K: Ord, V>(
    list: impl IntoIterator<Item = (K, V)>,
) -> std::collections::BTreeMap<K, V> {
    let mut first = std::collections::BTreeMap::new();
    for (key, value) in list {
        first.entry(key).or_insert(value);
    }
    first
}

/// Source metadata is projected under the same current physical-owner lock as
/// position and health. It carries no authority to change the source state. `session` is the
/// player's while it holds control.
pub fn source_icons(
    runtime: &ChannelRuntimeV1,
    kind: world_spatial::VisibleKind,
    actor: ExactActorRef,
    session: Option<GameSessionId>,
    torment: Option<u16>,
    red_shield: bool,
) -> oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons {
    use oteryn_protocol_oteryn::world_spatial_entities::{
        NativeCreatureIcon, NativeCreatureIcons, SoulpitCreatureIcon,
    };
    let icons: Vec<_> = match kind {
        world_spatial::VisibleKind::Player => {
            let keys = runtime.rotten_blood_keyed_icons(actor).unwrap_or_default();
            let hazard = session.and_then(|session| {
                oteryn_gameplay_combat::hazard::effective_level(runtime, actor, session)
            });
            project_player_source_icons(keys, hazard, torment, red_shield)
        }
        world_spatial::VisibleKind::Creature
            if runtime.matches_live_creature_identity(
                actor,
                crate::gameplay_transport::kill_reward::cradle_boss().as_bytes(),
            ) =>
        {
            use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
            match runtime.encounter_damage_rule(actor) {
                Some(EncounterDamageRule::Reduction { percent })
                    if percent >= ENCOUNTER_ICONS.cradle.2.get() =>
                {
                    vec![NativeCreatureIcon {
                        category: ENCOUNTER_ICONS.cradle.0,
                        id: ENCOUNTER_ICONS.cradle.1,
                        count: u16::from(percent / ENCOUNTER_ICONS.cradle.2),
                    }]
                }
                _ => Vec::new(),
            }
        }
        world_spatial::VisibleKind::Creature => runtime
            .soulpit_variant(actor)
            .and_then(|tag| SoulpitCreatureIcon::from_stack(tag.stack as u8).ok())
            .map(|icon| NativeCreatureIcon {
                category: 1,
                id: icon.icon(),
                count: u16::from(icon.count()),
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    NativeCreatureIcons::new(&icons).unwrap_or_default()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimiraBonus {
    #[serde(rename = "water_x")]
    _water_x: serde::de::IgnoredAny,
    #[serde(rename = "water_y")]
    _water_y: serde::de::IgnoredAny,
    pub corruption_x: [i32; 2],
    pub corruption_y: [i32; 2],
    #[serde(rename = "passage_x")]
    _passage_x: serde::de::IgnoredAny,
    #[serde(rename = "passage_y")]
    _passage_y: serde::de::IgnoredAny,
    #[serde(rename = "water_gate")]
    _water_gate: serde::de::IgnoredAny,
    #[serde(rename = "corruption_gate")]
    _corruption_gate: serde::de::IgnoredAny,
    #[serde(rename = "duration_us")]
    _duration_us: serde::de::IgnoredAny,
    #[serde(rename = "open")]
    _open: serde::de::IgnoredAny,
    #[serde(rename = "closed")]
    _closed: serde::de::IgnoredAny,
    #[serde(rename = "water_minimum")]
    _water_minimum: serde::de::IgnoredAny,
    #[serde(rename = "water_floor")]
    _water_floor: serde::de::IgnoredAny,
    #[serde(rename = "corruption_minimum")]
    _corruption_minimum: serde::de::IgnoredAny,
    corruption_floor: i16,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static TIMIRA: std::sync::LazyLock<TimiraBonus> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-bonus.json"
    ))
    .expect("invalid embedded quests/timira-bonus.json")
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimiraShield {
    pub room: String,
    charges: String,
    pub at: String,
    stage: i64,
    pub charges_range: [i64; 2],
    pub seconds: i64,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static SHIELD: std::sync::LazyLock<TimiraShield> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-shield.json"
    ))
    .expect("invalid embedded quests/timira-shield.json")
});

pub fn timira_charge_room(at: crate::foundation::MovementLocalPosition) -> bool {
    at.floor == TIMIRA.corruption_floor
        && (TIMIRA.corruption_x[0]..=TIMIRA.corruption_x[1]).contains(&at.x)
        && (TIMIRA.corruption_y[0]..=TIMIRA.corruption_y[1]).contains(&at.y)
}

// Crystal actions_boss_timira_fight.lua:14 and 345–366.
pub fn timira_red_shield(
    tracks: &std::collections::BTreeMap<String, i64>,
    now: i64,
    shared: Option<bool>,
) -> bool {
    shared.unwrap_or_else(|| {
        tracks.get(&SHIELD.room) == Some(&SHIELD.stage)
            && tracks.get(&SHIELD.charges).is_some_and(|charges| {
                (SHIELD.charges_range[0]..SHIELD.charges_range[1]).contains(charges)
            })
    }) && tracks
        .get(&SHIELD.at)
        .is_some_and(|at| *at > 0 && (0..SHIELD.seconds).contains(&now.saturating_sub(*at)))
}

// All source keys must be combined before Creature's three-icon wire bound.
pub fn project_player_source_icons(
    keys: [Option<(&'static str, u8, u8, u16)>; 4],
    hazard: Option<u16>,
    torment: Option<u16>,
    red_shield: bool,
) -> Vec<oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcon> {
    use oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcon;
    let mut keyed: Vec<_> = keys
        .into_iter()
        .flatten()
        .chain(
            hazard
                .filter(|count| *count != 0)
                .map(|count| ("hazard", 0, 22, count)),
        )
        .chain(torment.filter(|count| *count != 0).map(|count| {
            (
                ENCOUNTER_ICONS.torment.0.as_str(),
                ENCOUNTER_ICONS.torment.1,
                ENCOUNTER_ICONS.torment.2,
                count,
            )
        }))
        .chain(red_shield.then_some((
            ENCOUNTER_ICONS.shield.0.as_str(),
            ENCOUNTER_ICONS.shield.1,
            ENCOUNTER_ICONS.shield.2,
            ENCOUNTER_ICONS.shield.3,
        )))
        .collect();
    // Crystal Creature::icons is std::map<string,CreatureIcon>; the protocol
    // takes its first three entries, including distinct keys sharing an ID.
    keyed.sort_unstable_by_key(|(key, _, _, _)| *key);
    keyed
        .into_iter()
        .take(3)
        .map(|(_, category, id, count)| NativeCreatureIcon {
            category,
            id,
            count,
        })
        .collect()
}
