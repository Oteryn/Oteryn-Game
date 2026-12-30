//! Source conditions are sampled by the existing live owner at command admission.
//! The sealed sample authorizes only that command, fence, callback and generation;
//! no runtime lock is acquired while the SQL reward transaction holds its locks.
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::{QuestCause, QuestTransitionRequest};
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_domain::domain::condition::{ConditionType, DotElement, StatusKind};
use oteryn_gameplay_foundation::foundation::condition::ConditionStore;
use oteryn_gameplay_quests::quest::reward_callbacks::ActorConditionRequirement;
use std::collections::BTreeSet;

#[derive(Debug)]
pub struct QuestActorConditionProof {
    fence: CurrentCharacterGameplayFence,
    cause: QuestCause,
    npc_source: Option<(String, u64)>,
    item_disguise: Option<(String, String)>,
    recifar_disguise: bool,
    callback: String,
    generation: [u8; 32],
    active: BTreeSet<ActorConditionRequirement>,
}

/// The quest condition that this status counts as.
const fn requirement_of(kind: ConditionType) -> Option<ActorConditionRequirement> {
    match kind {
        ConditionType::DamageOverTime(DotElement::Fire) => Some(ActorConditionRequirement::Fire),
        ConditionType::DamageOverTime(DotElement::Poison) => {
            Some(ActorConditionRequirement::Poison)
        }
        ConditionType::Status(StatusKind::Drunk) => Some(ActorConditionRequirement::Drunk),
        _ => None,
    }
}

/// The quest conditions `actor` shows now. A dialogue row reads them to choose its words;
/// they authorize no write.
pub fn active_conditions(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    spell_conditions: &ConditionStore<String>,
    now: u64,
) -> Option<BTreeSet<ActorConditionRequirement>> {
    let conditions = runtime
        .actor_conditions_at(actor, Some(session), now)
        .ok()?;
    Some(
        conditions
            .visible_statuses(now)
            .chain(spell_conditions.visible_statuses(now))
            .filter_map(|(kind, _)| requirement_of(kind))
            .chain(
                spell_conditions
                    .outfit_at(now)
                    .map(ActorConditionRequirement::Outfit),
            )
            .chain(
                spell_conditions
                    .outfit_at(now)
                    .map(ActorConditionRequirement::LookType),
            )
            .collect(),
    )
}

impl QuestActorConditionProof {
    /// The caller retains runtime -> current player-state locks while sampling.
    #[allow(
        clippy::too_many_arguments,
        reason = "binds independent live condition owners to one fenced source command"
    )]
    pub fn read_current(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        callback: &str,
        native: &NativeGameplayState,
        spell_conditions: &ConditionStore<String>,
        now: u64,
    ) -> Option<Self> {
        let lease = runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .ok()?;
        if lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
            || command.game_session_id() != fence.game_session_id
            || !spell_conditions.accepts_time(now)
        {
            return None;
        }
        let active =
            active_conditions(runtime, actor, fence.game_session_id, spell_conditions, now)?;
        Some(Self {
            fence,
            cause: QuestCause::Command(command),
            npc_source: None,
            item_disguise: None,
            recifar_disguise: false,
            callback: callback.into(),
            generation: native.source_digest(),
            active,
        })
    }
    /// STEP uses the same sealed occurrence proof as command-only condition gates.
    #[allow(
        clippy::too_many_arguments,
        reason = "binds the live condition sample to one fenced native STEP occurrence"
    )]
    pub fn read_world_current(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        cause: QuestCause,
        callback: &str,
        native: &NativeGameplayState,
        spell_conditions: &ConditionStore<String>,
        now: u64,
    ) -> Option<Self> {
        let QuestCause::Step(command) = cause else {
            return None;
        };
        let mut proof = Self::read_current(
            runtime,
            actor,
            fence,
            command,
            callback,
            native,
            spell_conditions,
            now,
        )?;
        proof.cause = cause;
        if callback == oteryn_gameplay_quests::quest::make_believe::CULT_PORTAL {
            proof.recifar_disguise = Self::wears_cult_look(spell_conditions, now);
        }
        if let Some(
            oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance::Item(
                item,
            ),
        ) = spell_conditions.displayed_temporary_appearance_at(now)
            && item.artifact_digest() == native.source_digest()
            && item.revision_ref() == "definition-r1"
            && native
                .spell_appearances()?
                .for_item(item.definition_key(), item.revision_ref())
                .is_some()
        {
            let condition = spell_conditions
                .get(oteryn_gameplay_domain::domain::condition::ConflictKey::Outfit)?;
            proof.item_disguise = Some((
                item.definition_key().into(),
                condition.definition().key().into(),
            ));
        }
        Some(proof)
    }

    pub fn wears_cult_look(conditions: &ConditionStore<String>, now: u64) -> bool {
        use oteryn_gameplay_domain::domain::condition::ConflictKey;
        conditions.outfit_at(now) == Some(oteryn_gameplay_quests::quest::make_believe::CULT_LOOK)
            && conditions.active_at(ConflictKey::Outfit, now)
                .is_some_and(|condition| condition.definition().key() == "quest.disguise")
    }

    pub(crate) fn permits_recifar(
        &self,
        fence: CurrentCharacterGameplayFence,
        request: &QuestTransitionRequest,
        generation: [u8; 32],
    ) -> bool {
        self.permits(fence, request, generation, &[]) && self.recifar_disguise
    }

    /// Seal an exact nearby dialogue actor and the live World occurrence.
    pub fn with_npc_source(
        mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
        key: &str,
        companion: Option<&str>,
    ) -> Option<Self> {
        let at = runtime.read_actor_position(actor).ok()?.position();
        let visible = runtime.visible_players_and_npcs();
        let nearby = |npc: &&crate::foundation::carrier::VisibleRuntimeActor| {
            npc.position.floor == at.floor
                && npc.position.x.abs_diff(at.x) <= 1
                && npc.position.y.abs_diff(at.y) <= 1
        };
        visible.npcs.iter().filter(nearby).find(|npc| {
            npc.actor.placement_identity() == target.identity
                && npc.generation == target.generation
                && runtime.npc_key(npc.actor) == Some(key)
        })?;
        if let Some(companion) = companion
            && !visible.npcs.iter().filter(nearby)
                .any(|npc| runtime.npc_key(npc.actor) == Some(companion))
        {
            return None;
        }
        self.npc_source = Some((key.into(), runtime.world_change_cycles()?.0));
        Some(self)
    }

    pub(super) fn npc_epoch(
        &self,
        fence: CurrentCharacterGameplayFence,
        request: &QuestTransitionRequest,
        generation: [u8; 32],
        key: &str,
    ) -> Option<u64> {
        let (npc, epoch) = self.npc_source.as_ref()?;
        (npc == key && self.permits(fence, request, generation, &[])).then_some(*epoch)
    }

    pub(crate) fn permits_world(
        &self,
        fence: CurrentCharacterGameplayFence,
        request: &QuestTransitionRequest,
        generation: [u8; 32],
        required: &oteryn_gameplay_quests::quest::world_callbacks::ItemDisguiseRequirement,
    ) -> bool {
        self.permits(fence, request, generation, &[])
            && self
                .item_disguise
                .as_ref()
                .is_some_and(|(item, condition)| {
                    item == &required.item && condition == &required.condition
                })
    }

    pub(super) fn permits(
        &self,
        fence: CurrentCharacterGameplayFence,
        request: &QuestTransitionRequest,
        generation: [u8; 32],
        required: &[ActorConditionRequirement],
    ) -> bool {
        self.fence.item_fence() == fence.item_fence()
            && request.cause == self.cause
            && request.transition_key == self.callback
            && generation == self.generation
            && required.iter().all(|kind| self.active.contains(kind))
    }
}

#[cfg(test)]
mod tests {
    use super::{ActorConditionRequirement, requirement_of};
    use oteryn_gameplay_domain::domain::condition::{ConditionType, DotElement, StatusKind};

    #[test]
    fn a_quest_reads_fire_poison_and_drunkenness_only() {
        for (kind, wanted) in [
            (
                ConditionType::DamageOverTime(DotElement::Fire),
                Some(ActorConditionRequirement::Fire),
            ),
            (
                ConditionType::DamageOverTime(DotElement::Poison),
                Some(ActorConditionRequirement::Poison),
            ),
            (
                ConditionType::Status(StatusKind::Drunk),
                Some(ActorConditionRequirement::Drunk),
            ),
            (ConditionType::DamageOverTime(DotElement::Energy), None),
        ] {
            assert_eq!(requirement_of(kind), wanted);
        }
    }
}
