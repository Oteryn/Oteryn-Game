//! Core part of `gameplay_transport::soul_war_callbacks::hatred`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::*;
use crate::foundation::GameSessionId;
use oteryn_gameplay_encounters::bosses::goshnars_hatred::BurningForm;
use oteryn_gameplay_encounters::bosses::goshnars_hatred::Effect;
use oteryn_gameplay_encounters::bosses::goshnars_hatred::HatredRoom;
use oteryn_gameplay_entities::carrier::soul_war_hatred::HatredEmpowerment;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BurningRules<'a> {
    pub hatred: &'a str,
    pub boss: (i32, i32, i16),
    pub ashes: (i32, i32, i16),
    pub speech: &'a str,
    pub empower_percent: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static BURNING_RULES: std::sync::LazyLock<BurningRules<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/encounters/hatred-burning.json"
        ))
        .expect("invalid hatred-burning content")
    });

#[test]
fn loads_burning_rules() {
    assert!(BURNING_RULES.boss != BURNING_RULES.ashes);
}

#[derive(Debug)]
pub struct HatredCallbacks {
    pub boss: ExactActorRef,
    pub burning: ExactActorRef,
    clock: HatredRoom,
    pub content: [u8; 32],
    pub entered: bool,
    pub removed: bool,
    removing: Option<[Option<ExactActorRef>; 4]>,
    pending_sorrow: Option<[u8; 16]>,
    entry_extras: Vec<EntryExtraMemo>,
}

#[derive(Debug, Clone)]
pub struct EntryExtraMemo {
    initiator: ExactActorRef,
    session: GameSessionId,
    connection: u64,
    command: u64,
    wire: [u8; 32],
    pads: [Option<(
        ExactActorRef,
        crate::durability::item_transfer::CurrentCharacterItemFence,
    )>; 5],
}

impl HatredCallbacks {
    pub fn current_actors(
        runtime: &ChannelRuntimeV1,
        native: &NativeGameplayState,
        boss: ExactActorRef,
        burning: ExactActorRef,
    ) -> Result<Self, ()> {
        runtime.owner_fence().map_err(|_| ())?;
        if !matches!(
            runtime.binding().runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) || !qualifies_source(runtime, native)
            || source_actor(runtime, native, boss).as_deref() != Some(BURNING_RULES.hatred)
            || source_actor(runtime, native, burning).as_deref() != Some(BurningForm::Ashes.key())
            || !runtime.contains_live_creature(boss)
            || !runtime.contains_live_creature(burning)
        {
            return Err(());
        }
        Ok(Self {
            boss,
            burning,
            clock: HatredRoom::default(),
            content: native.source_digest(),
            entered: false,
            removed: false,
            removing: None,
            pending_sorrow: None,
            entry_extras: Vec::new(),
        })
    }
    pub(super) fn initialize(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
    ) -> Result<Self, ()> {
        use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
        if room.pinned_activity_source_room() != Some(PinnedActivitySourceRoom::GoshnarsHatred)
            || runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
            || runtime.map_revision_digest() != room.map_revision_digest()
            || !runtime.read_actor_position(boss).is_ok_and(|position| {
                position.position()
                    == MovementLocalPosition {
                        x: BURNING_RULES.boss.0,
                        y: BURNING_RULES.boss.1,
                        floor: BURNING_RULES.boss.2,
                    }
            })
        {
            return Err(());
        }
        let at = MovementLocalPosition {
            x: BURNING_RULES.ashes.0,
            y: BURNING_RULES.ashes.1,
            floor: BURNING_RULES.ashes.2,
        };
        // boss_lever.lua228-229 creates this literal child with force=true.
        // Read the genuinely qualified current ground, never an injected map grant.
        let burning = runtime
            .spawn_soul_war_child(boss, BurningForm::Ashes.key(), at, |_, position| {
                super::super::soul_war_scene::current_ground(room, position).map(|_| true)
            })
            .map_err(|_| ())?;
        Self::current_actors(runtime, native, boss, burning)
    }
    pub fn committed_entry(&mut self) {
        self.clock.lever_pulled();
        self.entered = true;
    }
    /// A native think carries its original actor and sequence. No wall-clock
    /// catch-up or client interaction advances the source callback counter.
    pub fn think(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        occurrence: ThinkOccurrence,
        mut speech: impl FnMut(ExactActorRef, MovementLocalPosition, &str) -> bool,
    ) -> Result<bool, ()> {
        if occurrence.actor != self.burning
            || self.content != runtime.content_pin().server_artifact_digest()
            || !qualifies_source(runtime, native)
        {
            return Err(());
        }
        runtime.owner_fence().map_err(|_| ())?;
        if self.pending_sorrow.is_some() {
            return Err(());
        }
        if self
            .clock
            .last_think()
            .is_some_and(|sequence| occurrence.sequence <= sequence)
        {
            return Ok(false);
        }
        runtime
            .assert_actor_spell_unreserved(self.burning)
            .map_err(|_| ())?;
        let before = runtime.companion_snapshot(self.burning).map_err(|_| ())?;
        if before.health <= 0 {
            return Ok(false);
        }
        let current = [
            BurningForm::Ashes,
            BurningForm::Spark,
            BurningForm::Flame,
            BurningForm::Blaze,
        ]
        .into_iter()
        .find(|form| form.key() == before.state.policy.definition_key)
        .ok_or(())?;
        let boss = runtime
            .companion_snapshot(self.boss)
            .ok()
            .filter(|snapshot| {
                snapshot.health > 0 && snapshot.state.policy.definition_key == BURNING_RULES.hatred
            });
        let mut next = self.clock.clone();
        let effects = next.burning_think(occurrence.sequence, current, boss.is_some());
        let percent = if effects
            .iter()
            .any(|effect| matches!(effect, Effect::EmpowerBoss(_)))
        {
            runtime
                .assert_actor_spell_unreserved(self.boss)
                .map_err(|_| ())?;
            let value = runtime.soul_war_hatred_percent(self.boss).map_err(|_| ())?;
            value.checked_add(BURNING_RULES.empower_percent).ok_or(())?;
            Some(value)
        } else {
            None
        };
        for effect in effects {
            match effect {
                Effect::SetForm {
                    form,
                    restore_health: true,
                } => {
                    runtime
                        .change_soul_war_burning_form(&before, form.key())
                        .map_err(|_| ())?;
                }
                Effect::AshesSpeech => {
                    let position = runtime
                        .read_actor_position(self.burning)
                        .map_err(|_| ())?
                        .position();
                    let _ = speech(self.burning, position, BURNING_RULES.speech);
                }
                Effect::EmpowerBoss(amount) => {
                    runtime
                        .change_soul_war_hatred_percent(
                            boss.as_ref().ok_or(())?,
                            percent.ok_or(())?,
                            HatredEmpowerment::Add(amount),
                        )
                        .map_err(|_| ())?;
                }
                _ => return Err(()),
            }
        }
        self.clock = next;
        Ok(true)
    }
}

impl SoulWarCallbacks {
    /// The literal USE changes the existing Burning clock, with the selected
    /// actor and current source generation still owned by the native runtime.
    pub fn prepare_sorrow_use(
        &self,
        runtime: &ChannelRuntimeV1,
        native: &NativeGameplayState,
        target: &crate::durability::item_use::soul_war_source::QualifiedSoulWarUseTarget,
    ) -> Result<(HatredRoom, HatredRoom), ()> {
        use crate::durability::item_use::soul_war_source::SourceUse;
        runtime.owner_fence().map_err(|_| ())?;
        let owner = self.hatred.as_ref().ok_or(())?;
        let (actor, definition, at) = target.creature_target().ok_or(())?;
        let snapshot = runtime
            .companion_snapshot_including_dead(actor)
            .map_err(|_| ())?;
        if target.source_use() != SourceUse::Sorrow
            || !target.target_accepted()
            || !owner.entered
            || owner.removed
            || owner.removing.is_some()
            || owner.pending_sorrow.is_some()
            || owner.boss.runtime_scope() != runtime.binding().runtime_scope()
            || owner.boss.scope_generation() != runtime.binding().scope_generation()
            || owner.content != runtime.content_pin().server_artifact_digest()
            || !qualifies_source(runtime, native)
            || !runtime
                .source_creature_is_registered(actor)
                .map_err(|_| ())?
            || snapshot.position != at
            || snapshot.state.policy.definition_key != definition.production_key
            || snapshot.state.policy.definition_revision != definition.revision_ref
            || native
                .creature_record_at(&definition.production_key, &definition.revision_ref)
                .is_none()
        {
            return Err(());
        }
        let before = owner.clock.clone();
        let mut after = before.clone();
        after.sorrow_used().ok_or(())?;
        Ok((before, after))
    }

    pub fn retain_sorrow_use(&mut self, event: [u8; 16]) {
        if let Some(owner) = &mut self.hatred {
            owner.pending_sorrow = Some(event);
        }
    }

    pub fn validate_sorrow_use(&self, event: [u8; 16], before: &HatredRoom) -> Result<(), ()> {
        let owner = self.hatred.as_ref().ok_or(())?;
        if owner.pending_sorrow != Some(event)
            || owner.clock.remaining() != before.remaining()
            || owner.clock.last_think() != before.last_think()
        {
            return Err(());
        }
        Ok(())
    }

    pub fn publish_sorrow_use(
        &mut self,
        event: [u8; 16],
        before: &HatredRoom,
        after: Option<&HatredRoom>,
    ) -> Result<(), ()> {
        self.validate_sorrow_use(event, before)?;
        let owner = self.hatred.as_mut().ok_or(())?;
        if let Some(after) = after {
            owner.clock = after.clone();
        }
        owner.pending_sorrow = None;
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hatred_entry_for_test(&self) -> Option<(u64, bool)> {
        self.hatred
            .as_ref()
            .map(|owner| (owner.clock.remaining(), owner.entered))
    }

    /// Crystal's qualifying pad predicate resets this Player before testing the
    /// next pad. Both physical runtimes stay borrowed by the original handoff;
    /// no destination Player or successful whole-roster entry is manufactured.
    pub fn apply_hatred_source_prefix(
        &mut self,
        source: &ChannelRuntimeV1,
        source_states: &mut ChannelSpellStates,
        destination: &ChannelRuntimeV1,
        native: &NativeGameplayState,
        prefix: &crate::durability::activity_handoff::boss_room::QualifiedBossPadPrefix,
        connection: u64,
    ) -> Result<(), ()> {
        use crate::durability::activity_handoff::boss_room::SourceBossLeverExtra;
        let first = prefix.pads().first().ok_or(())?;
        if connection == 0
            || first.kind() != SourceBossLeverExtra::Hatred
            || !qualifies_source(source, native)
            || !qualifies_source(destination, native)
        {
            return Err(());
        }
        source.owner_fence().map_err(|_| ())?;
        destination.owner_fence().map_err(|_| ())?;
        let owner = self.hatred.as_mut().ok_or(())?;
        if owner.entered
            || owner.removed
            || owner.boss.runtime_scope() != destination.binding().runtime_scope()
            || owner.boss.scope_generation() != destination.binding().scope_generation()
            || owner.content != native.source_digest()
            || source_actor(destination, native, owner.boss).as_deref()
                != Some(BURNING_RULES.hatred)
            || !destination.contains_live_creature(owner.boss)
        {
            return Err(());
        }
        let command = first.command();
        let session = command.game_session_id();
        let (initiator, _) = source
            .positioned_player_for_session(session)
            .map_err(|_| ())?
            .ok_or(())?;
        if source
            .player_control_facts(initiator, session)
            .map_err(|_| ())?
            .control_loss
            .is_some()
        {
            return Err(());
        }
        owner.entry_extras.retain(|memo| {
            source
                .player_control_facts(memo.initiator, memo.session)
                .is_ok()
                && (memo.initiator != initiator || memo.connection == connection)
        });
        let prior = owner
            .entry_extras
            .iter()
            .position(|memo| memo.initiator == initiator && memo.connection == connection);
        let mut memo = EntryExtraMemo {
            initiator,
            session,
            connection,
            command: command.command_id().get(),
            wire: first.wire_binding(),
            pads: [None; 5],
        };
        if let Some(index) = prior {
            let old = &owner.entry_extras[index];
            if old.command > memo.command || (old.command == memo.command && old.wire != memo.wire)
            {
                return Err(());
            }
            if old.command == memo.command {
                memo = old.clone();
            }
        } else {
            owner.entry_extras.try_reserve(1).map_err(|_| ())?;
        }
        let mut resets = Vec::new();
        for pad in prefix.pads() {
            let fence = pad.source();
            if pad.kind() != SourceBossLeverExtra::Hatred
                || pad.command() != command
                || pad.wire_binding() != memo.wire
                || fence.runtime_scope != source.binding().runtime_scope()
                || fence.scope_ownership_generation != source.binding().scope_generation()
            {
                return Err(());
            }
            let (actor, at) = source
                .positioned_player_for_session(fence.game_session_id)
                .map_err(|_| ())?
                .ok_or(())?;
            let lease = source
                .bound_attacker_lease(actor, fence.game_session_id)
                .map_err(|_| ())?;
            if lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation
                || source_states.is_dead(actor)
                || source_states.has_pending_spell_commit(actor, fence.game_session_id)
                || (at.position().x, at.position().y, at.position().floor)
                    != (
                        pad.position().cell.x,
                        pad.position().cell.y,
                        pad.position().cell.floor,
                    )
            {
                return Err(());
            }
            let retained = memo
                .pads
                .get_mut(usize::from(pad.pad_ordinal()))
                .ok_or(())?;
            if let Some(old) = retained {
                if *old != (actor, fence) {
                    return Err(());
                }
                continue;
            }
            let current = source_states
                .get(source, actor, fence.game_session_id)
                .ok_or(())?;
            let next = current.stage_soul_war_torment_counter(0).ok_or(())?;
            resets.push((
                actor,
                fence.game_session_id,
                (next.revision() != current.revision()).then_some(next),
            ));
            *retained = Some((actor, fence));
        }
        // All current facts and every exact successor are checked before the
        // first reset. Publication below has no await and no second writer.
        if !resets.is_empty() {
            for (actor, session, next) in resets {
                if let Some(next) = next
                    && !source_states.commit(source, actor, session, next)
                {
                    return Err(());
                }
            }
            owner.clock.lever_pulled();
            if let Some(index) = prior {
                owner.entry_extras[index] = memo;
            } else {
                owner.entry_extras.push(memo);
            }
        }
        Ok(())
    }
}

impl HatredCallbacks {
    pub fn remove_source_forms(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        native: &NativeGameplayState,
    ) -> Result<(), ()> {
        runtime.owner_fence().map_err(|_| ())?;
        if self.boss.runtime_scope() != runtime.binding().runtime_scope()
            || self.boss.scope_generation() != runtime.binding().scope_generation()
            || self.content != runtime.content_pin().server_artifact_digest()
            || !qualifies_source(runtime, native)
        {
            return Err(());
        }
        if self.removed {
            return Ok(());
        }
        // Copied death handlers require their occupied slots until source completion.
        // The native owner drains them before this onDisappear callback.
        if runtime.has_pending_source_creature_deaths() || self.pending_sorrow.is_some() {
            return Err(());
        }
        let forms = [
            BurningForm::Ashes,
            BurningForm::Spark,
            BurningForm::Flame,
            BurningForm::Blaze,
        ];
        if self.removing.is_none() {
            let mut actors = [None; 4];
            for (actor, _) in runtime
                .source_registered_creature_census()
                .map_err(|_| ())?
            {
                let Some(key) = source_actor(runtime, native, actor) else {
                    continue;
                };
                let Some(index) = forms.iter().position(|form| form.key() == key) else {
                    continue;
                };
                // Creature(name) selects one actor. As with source_names, refuse
                // an ambiguous name instead of inventing registry order or removing all.
                if actors[index].replace(actor).is_some() {
                    return Err(());
                }
            }
            self.removing = Some(actors);
        }
        for retained in self.removing.as_mut().ok_or(())? {
            let Some(actor) = *retained else {
                continue;
            };
            match runtime.companion_snapshot_including_dead(actor) {
                Ok(_) => {
                    if !source_actor(runtime, native, actor)
                        .is_some_and(|key| forms.iter().any(|form| form.key() == key))
                    {
                        return Err(());
                    }
                    runtime.remove_encounter_actor(actor).map_err(|_| ())?;
                }
                Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration
                    | oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature,
                ) => {}
                Err(_) => return Err(()),
            }
            states.monster_melee.creature_ai.remove(actor);
            // Retain exact refs across a partial refusal; a retry never captures
            // another actor subsequently admitted under the same name or slot.
            *retained = None;
        }
        self.removed = true;
        Ok(())
    }
}
