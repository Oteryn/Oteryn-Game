//! Core part of `gameplay_transport::paced_movement::underwater_drown`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_domain::domain::condition::ConditionType;
use oteryn_gameplay_domain::domain::condition::ConditionValues;
use oteryn_gameplay_domain::domain::condition::ConflictKey;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
use oteryn_gameplay_foundation::foundation::condition::ConditionProvenance;
use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
use oteryn_simulation_determinism::DecisionOccurrenceId;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use sha2::Digest;
use sha2::Sha256;

/// The frozen source of the environment drown condition. No actor owns it.
pub const DROWN_SOURCE: &str = "environment:drowning";

pub const DROWN_DEFINITION_KEY: &str = "environment.drowning";

/// Global: 20 drowning damage per tick.
pub(in crate::gameplay_transport) const DROWN_DAMAGE_PER_TICK: u32 = 20;

/// Global: one tick every four seconds, the first four seconds after entry.
pub(in crate::gameplay_transport) const DROWN_INTERVAL_MS: u32 = 4_000;

/// Global: five ticks per entry.
pub(in crate::gameplay_transport) const DROWN_TICKS: u32 = 5;

/// The Global drown definition: five delayed ticks of 20 drowning damage, four seconds apart.
pub fn drown_definition() -> Option<ConditionDefinition> {
    let total = DROWN_DAMAGE_PER_TICK.checked_mul(DROWN_TICKS)?;
    ConditionDefinition::new(
        DROWN_DEFINITION_KEY,
        1,
        ConditionValues::DamageOverTime {
            element: DotElement::Drown,
            total_min: total,
            total_max: total,
            per_tick: DROWN_DAMAGE_PER_TICK,
            interval_ms: DROWN_INTERVAL_MS,
            delayed: true,
        },
    )
}

/// The damage owners deal this provenance as environment damage: it has no creature or player
/// source, no PvP legality and no field lineage.
pub fn is_environment_drown(provenance: &ConditionProvenance<String>) -> bool {
    provenance.source_kind == ConditionSourceKind::Field
        && provenance.source.as_deref() == Some(DROWN_SOURCE)
        && provenance.definition_key == DROWN_DEFINITION_KEY
        && provenance.lineage.is_none()
}

impl ChannelSpellStates {
    /// One committed step: leaving underwater ground removes drown and positive haste (Crystal
    /// StepOut), entering it applies a fresh environment drown (Crystal StepIn). Drown suppression
    /// blocks the application on entry. Returns whether the Player state changed.
    pub fn stage_underwater_step(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        left: bool,
        entered: bool,
    ) -> bool {
        if !left && !entered {
            return false;
        }
        let Some(definition) = drown_definition() else {
            return false;
        };
        let content = runtime.content_pin().server_artifact_digest();
        let Some(state) = self.get_mut(runtime, actor, session) else {
            return false;
        };
        if state.vitals().health == 0 || !state.owned_conditions().accepts_time(now_us) {
            return false;
        }
        let mut next = state.clone();
        if left {
            next.conditions
                .dispel_key(ConflictKey::Element(DotElement::Drown));
            // Haste and paralysis share the speed slot.
            if next
                .conditions
                .get(ConflictKey::Speed)
                .is_some_and(|speed| {
                    speed.definition().condition_type() == ConditionType::Haste
                        && speed.speed_delta() > 0
                })
            {
                next.conditions.dispel_key(ConflictKey::Speed);
            }
        }
        if entered {
            let root = GameplayDecisionRoot::from_bytes(content);
            let digest = Sha256::new()
                .chain_update(b"oteryn:environment-drown:v1")
                .chain_update(actor.placement_identity())
                .chain_update(now_us.to_be_bytes())
                .finalize();
            let mut occurrence = [0; 16];
            occurrence.copy_from_slice(&digest[..16]);
            let facts = ApplicationFacts {
                now: now_us,
                base_speed: 1,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes(occurrence),
            };
            // Immune (a diving helmet) and every other refusal leave the step's state as is.
            // Drowning is delayed: the STEP may install its condition but cannot
            // consume a later HP tick belonging to the periodic damage owner.
            if let Some((updated, _)) = next.stage_environment_field_contact(
                DROWN_SOURCE.to_owned(),
                &definition,
                &facts,
                Some(DotElement::Drown),
                |_, _, _, _| None,
            ) {
                next = updated;
            }
        }
        if next == *state {
            return false;
        }
        let Some(revision) = state.revision().checked_add(1) else {
            return false;
        };
        next.source_set_batch_revision(revision);
        *state = next;
        true
    }
}

/// The ground ids Crystal `drowning.lua` registers (5404-5409, 5743, 5764, 8755-8757, 9291).
pub const UNDERWATER_GROUND_IDS: [u16; 12] = [
    5404, 5405, 5406, 5407, 5408, 5409, 5743, 5764, 8755, 8756, 8757, 9291,
];

/// Whether the bundle ground of `position` is one of [`UNDERWATER_GROUND_IDS`].
pub fn underwater(map: &BundleMap, position: MovementLocalPosition) -> bool {
    let Some(pos) = (|| {
        Some(TilePos {
            x: position.x.try_into().ok()?,
            y: position.y.try_into().ok()?,
            floor: i8::try_from(position.floor).ok()?.checked_neg()?,
        })
    })() else {
        return false;
    };
    map.overlay
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .and_then(|tile| tile.ground())
        .and_then(|(ordinal, id)| map.facts.base_entry(pos, ordinal, id))
        .is_some_and(|entry| UNDERWATER_GROUND_IDS.contains(&entry.appearance_id))
}
