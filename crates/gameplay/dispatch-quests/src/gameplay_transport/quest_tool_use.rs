//! Selected quest tools retain a live target through the fenced value commit.

use crate::durability::reward_claim_mint::quest_creature::{
    QuestCreatureRequest, QuestCreatureUseProof, QuestParticipantReservation, ReservedQuestCreature,
};
use crate::foundation::{ChannelRuntimeV1, CommandId};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Corpses;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::UseDisposition;
pub mod carried_demand;
pub mod corpse_transform;

use crate::foundation::{CommandRef, ExactActorRef};
use crate::gameplay_transport::cosmetic_item_use::capture_commit::{Capture, CaptureCommitGuard};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::facts::MovementSpeech;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_quests::quest::npc_magic;
use oteryn_protocol_oteryn::world_object::UseIntent;

fn is_carried(target: [u8; 16], mut carried: impl Iterator<Item = [u8; 16]>) -> bool {
    carried.any(|item| item == target)
}

/// Crystal TALKTYPE_MONSTER_SAY.
const MONSTER_SAY: u8 = 36;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CELESTIAL_CHART_UTC_MS: u64;
}

pub fn matches_carried_site(
    callback: &oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
    position: Option<crate::foundation::MovementLocalPosition>,
) -> bool {
    callback
        .survey
        .as_ref()
        .and_then(oteryn_gameplay_quests::quest::reward_callbacks::Survey::constellation_site)
        .is_none_or(|site| position.is_some_and(|at| site.contains(at.x, at.y, at.floor)))
}

fn points_at(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    callback: &oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
    target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> bool {
    if let Some(area) = &callback.self_target {
        return target.identity == actor.placement_identity()
            && runtime.read_actor_position(actor).is_ok_and(|at| {
                let at = at.position();
                area.contains(at.x, at.y, at.floor)
            });
    }
    let Some(key) = callback.creature_target.as_deref() else {
        // A row for another player stays with the peer admission.
        return true;
    };
    let visible = runtime.visible_entities();
    if let Some(npc) = callback.npc_tool_target() {
        return visible.npcs.iter().any(|c| {
            c.actor.placement_identity() == target.identity
                && c.generation == target.generation
                && runtime.npc_key(c.actor) == Some(npc)
        });
    }
    let summoned = callback.driven_out.as_ref().is_some_and(|out| out.summoned);
    visible.creatures.iter().any(|c| {
        c.actor.placement_identity() == target.identity
            && c.generation == target.generation
            && runtime
                .check_quest_capture_subject(c.actor, key, summoned)
                .is_ok()
    })
}

/// What an item says when none of its rows applies now, such as a reward taken before. A corpse
/// row has an own text only for its closed values, which the commit names.
pub fn carried_refusal<'a>(
    bound: &[&'a oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback],
) -> &'a [String] {
    bound
        .iter()
        .filter(|callback| callback.corpse_target.is_none())
        .map(|callback| callback.failure_reply.as_slice())
        .find(|lines| !lines.is_empty())
        .unwrap_or_default()
}

#[test]
fn an_item_without_a_fitting_row_says_its_refusal_unless_it_works_on_a_corpse()
-> Result<(), serde_json::Error> {
    use oteryn_gameplay_quests::quest::reward_callbacks::{CorpseTarget, RewardCallback};
    let mut silent: RewardCallback = serde_json::from_value(serde_json::json!({
        "key": "oteryn:quest-reward/test", "quest": "oteryn:quest.test", "npc": "oteryn:npc.test",
        "carried_item": "oteryn:item.test", "keywords": [], "topic": 0, "next_topic": 0,
        "storage": [], "take": [], "give": null, "outfit": null, "achievement": null,
        "reply": ["You have received the test outfit!"], "sources": []
    }))?;
    let mut speaking = silent.clone();
    speaking.failure_reply = vec!["You have already obtained this outfit!".into()];
    assert_eq!(
        carried_refusal(&[&silent, &speaking]),
        speaking.failure_reply.as_slice()
    );
    silent.failure_reply = vec!["Wait before you take another sample.".into()];
    silent.corpse_target = Some(serde_json::from_value::<CorpseTarget>(
        serde_json::json!({"appearance": 4240, "maximum_age_ms": 1000}),
    )?);
    assert!(carried_refusal(&[&silent]).is_empty());
    Ok(())
}

pub struct CarriedQuestUseRead<'a> {
    pub command: CommandRef,
    pub encoded: Vec<u8>,
    pub inventory: &'a crate::durability::item_use::ItemUseInventory,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn carried_survey_position(
        &self,
        actor: ExactActorRef,
        candidates: &[&oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback],
    ) -> Result<Option<crate::foundation::MovementLocalPosition>, ()> {
        if candidates.iter().all(|callback| {
            callback
                .survey
                .as_ref()
                .and_then(
                    oteryn_gameplay_quests::quest::reward_callbacks::Survey::constellation_site,
                )
                .is_none()
        }) {
            return Ok(None);
        }
        self.runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map(|at| Some(at.position()))
            .map_err(|_| ())
    }

    /// Rows that share one item are told apart by what the player pointed at: the kind of
    /// creature, the NPC, or the area a self-use needs. The creature turn proves the target again.
    #[allow(clippy::result_unit_err)]
    pub async fn one_carried_callback(
        &self,
        actor: ExactActorRef,
        intent: &UseIntent,
        mut candidates: Vec<oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback>,
    ) -> Result<Option<oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback>, ()> {
        if candidates.len() > 1
            && let Some(target) = intent.use_with
        {
            let runtime = self.runtime.lock().await;
            candidates.retain(|callback| points_at(&runtime, actor, callback, target));
        }
        if candidates.len() > 1 {
            return Err(());
        }
        Ok(candidates.pop())
    }

    pub async fn quest_hotkey_source(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        inventory: &crate::durability::item_use::ItemUseInventory,
    ) -> Option<[u8; 16]> {
        let oteryn_protocol_oteryn::world_object::UseTarget::ItemByDefinition(reference) =
            intent.target
        else {
            return None;
        };
        let (runtime, states) =
            oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
        let index =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                &runtime,
                self.active_generation,
            )?;
        let definition =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition(
                index, reference,
            )?;
        let reserved = states
            .item_uses
            .reserved_sources(actor, command.game_session_id);
        match inventory.first_unreserved(&definition, reserved) {
            Err(oteryn_gameplay_items::hotkey_search::HotkeyRefusal::EquipmentSource)
                if definition.production_key == TOOL_BINDINGS.corpse_tool
                    && intent.use_with_map_item.is_some() =>
            {
                inventory
                    .equipment
                    .iter()
                    .find(|item| {
                        item.definition == definition && !reserved.contains(&item.item_instance_id)
                    })
                    .map(|item| item.item_instance_id)
            }
            result => result.ok(),
        }
    }

    /// Everyone nearby sees the effect. The removal line can be private. The receipt is already durable, so a full
    /// presentation queue loses only the cue.
    pub(crate) fn show_driven_out(
        &self,
        farewell: MovementSpeech,
        cues: &[npc_magic::Cue],
        private: Option<UseCommand>,
    ) {
        let Some(map) = self.bundle_map() else {
            return;
        };
        for effect in cues
            .iter()
            .filter(|cue| cue.target == npc_magic::Target::Creature)
            .filter_map(npc_magic::Cue::effect_id)
        {
            map.facts.emit_movement_effect(farewell.position, effect);
        }
        if let Some(command) = private {
            self.say_use_lines(command, &[farewell.text]);
        } else {
            map.facts.emit_movement_speech(farewell);
        }
    }

    /// Only a fresh commit may start a schedule, while the caller owns the spell lane.
    pub(crate) async fn apply_use_damage(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        cues: &[npc_magic::Cue],
    ) {
        if !cues.iter().any(|cue| cue.damage.is_some()) {
            return;
        }
        let (runtime, mut states) =
            oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
        states.apply_quest_damage(
            &runtime,
            actor,
            command.game_session_id,
            command.command_id,
            cues,
            self.owner_now().get(),
        );
    }

    pub fn say_use_lines(&self, command: UseCommand, lines: &[String]) {
        for line in lines {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, line);
        }
    }

    /// The authored effects of a committed carried use appear at the player. A cue at the
    /// creature belongs to `show_driven_out`.
    pub async fn show_use_cues(&self, actor: ExactActorRef, cues: &[npc_magic::Cue]) {
        if cues
            .iter()
            .all(|cue| cue.target == npc_magic::Target::Creature)
        {
            return;
        }
        let runtime = self.runtime.lock().await;
        if let Some(map) = self.bundle_map()
            && let Ok(position) = runtime.read_actor_position(actor)
            && let Some(tile) =
                oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native(
                    position.position(),
                )
        {
            for effect in cues
                .iter()
                .filter(|cue| cue.target != npc_magic::Target::Creature)
                .filter_map(npc_magic::Cue::effect_id)
            {
                map.facts.emit_movement_effect(tile, effect);
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolBindings<'a> {
    pub capture: &'a str,
    pub corpse_tool: &'a str,
    pub night_message: &'a str,
    pub tracking: &'a str,
    pub thermometer: &'a str,
    pub melted: &'a str,
    pub report: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TOOL_BINDINGS: std::sync::LazyLock<ToolBindings<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/quests/tool-bindings.json"
        ))
        .expect("invalid tool-bindings content")
    });

#[test]
pub fn loads_tool_bindings() {
    assert!(TOOL_BINDINGS.corpse_tool != TOOL_BINDINGS.thermometer);
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn survey_allows_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        survey: Option<&oteryn_gameplay_quests::quest::reward_callbacks::Survey>,
    ) -> Result<bool, ()> {
        let Some(survey) = survey else {
            return Ok(true);
        };
        let character = command.item_fence.ok_or(())?.character_id;
        let position = self
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(|_| ())?
            .position();
        if let Some(site) = survey.constellation_site() {
            use crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS;
            use crate::world_clock::SUNRISE_START;
            use crate::world_clock::WorldClockSource;
            use crate::world_clock::in_world_time;
            let utc = self.host.world_clock_utc_ms();
            #[cfg(any(test, feature = "test-support"))]
            let utc = CELESTIAL_CHART_UTC_MS.try_with(|clock| *clock).ok().or(utc);
            let night = utc
                .and_then(|now| {
                    WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS).tibian_minute(now)
                })
                .is_some_and(|minute| in_world_time(minute, 18 * 60, SUNRISE_START));
            if !night {
                self.states
                    .chat
                    .push_quest_feedback(command.game_session_id, TOOL_BINDINGS.night_message);
            }
            return Ok(night && site.contains(position.x, position.y, position.floor));
        }
        let reported_at = self
            .states
            .quest_sessions
            .lock()
            .map_err(|_| ())?
            .get(&command.game_session_id)
            .and_then(|session| session.copy.as_ref())
            .ok_or(())?
            .tracks()
            .get(TOOL_BINDINGS.tracking)
            .copied()
            .unwrap_or(0);
        if let Some(clue) = survey.clue(
            character.as_bytes(),
            reported_at,
            oteryn_gameplay_world_change::daily::draw_for_epoch(
                self.world_id.as_bytes(),
                self.reset_epoch,
                "spike.hottest_pool",
            ),
            position.x,
            position.y,
            position.floor,
        ) {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, &clue);
            return Ok(false);
        }
        Ok(true)
    }
}

pub struct CreatureTurn<'a, 'lane> {
    pub runtime: &'a tokio::sync::Mutex<ChannelRuntimeV1>,
    pub cancelled: &'a std::sync::Mutex<Vec<ExactActorRef>>,
    pub cleanup: &'a std::sync::Mutex<Vec<QuestParticipantReservation>>,
    pub capture: bool,
    pub actor: ExactActorRef,
    pub reservation: Option<ReservedQuestCreature<'lane>>,
}

impl<'a, 'lane> CreatureTurn<'a, 'lane> {
    pub async fn acquire(
        owner: &'a QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        request: QuestCreatureRequest<'_>,
        corpse: Option<[u8; 16]>,
        fresh: Option<crate::durability::reward_claim_mint::quest_creature::QuestCorpseOperand>,
        permit: &'lane crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<Option<Self>, UseDisposition> {
        let QuestCreatureRequest {
            actor,
            fence,
            callback,
            ..
        } = request;
        if callback.creature_target.is_none() && callback.self_target.is_none() {
            return Ok(None);
        }
        let corpse_cell = if let Some(operand) = &fresh {
            Some(operand.ground.spatial_position.clone())
        } else if let Some(target) = &callback.corpse_target {
            let (definition, _, position) = owner
                .root
                .read_world_callback_ground_target(
                    fence.runtime_scope,
                    corpse.ok_or(UseDisposition::Rejected)?,
                )
                .await
                .map_err(|_| UseDisposition::Rejected)?
                .ok_or(UseDisposition::Rejected)?;
            if definition != format!("oteryn:item.tibia.i{}", target.appearance) {
                return Err(UseDisposition::Rejected);
            }
            Some(position)
        } else {
            None
        };
        let mut runtime = owner.runtime.lock().await;
        if callback.key == TOOL_BINDINGS.capture {
            let proof = QuestCreatureUseProof::read_current(
                &runtime,
                actor,
                fence,
                request.command,
                callback,
                request.intent,
            )
            .ok_or(UseDisposition::Rejected)?;
            let creature = proof.live_target().ok_or(UseDisposition::Rejected)?;
            if !owner.owns_lured_damselfly(&runtime, (actor, fence.game_session_id), creature) {
                return Err(UseDisposition::NothingToUse);
            }
        }
        if let Some(position) = corpse_cell {
            let cell = crate::durability::spell_items_abi::decode_ground_cell(&position)
                .map_err(|_| UseDisposition::Rejected)?;
            let at = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?
                .position();
            if at.x.abs_diff(cell.x) > 1
                || at.y.abs_diff(cell.y) > 1
                || i32::from(at.floor) != cell.z
            {
                return Err(UseDisposition::TooFar);
            }
        }
        let reservation =
            ReservedQuestCreature::acquire(&mut runtime, request, corpse, fresh, permit)
                .ok_or(UseDisposition::Rejected)?;
        Ok(Some(Self {
            runtime: &owner.runtime,
            cleanup: &owner.states.quest_participant_cleanup,
            capture: callback.capture_creature || callback.corpse_transform().is_some(),
            cancelled: &owner.states.quest_callbacks.cancelled_creature_uses,
            actor,
            reservation: Some(reservation),
        }))
    }

    pub fn proof(&self) -> Option<&QuestCreatureUseProof<'_>> {
        self.reservation.as_ref().map(ReservedQuestCreature::proof)
    }

    /// Settles the turn. A creature that this commit drove out leaves its last line, read
    /// while it still stood there.
    #[allow(clippy::result_unit_err)]
    pub async fn finish(
        turn: Option<Self>,
        outcome: &crate::durability::quest_state::QuestTransitionOutcome,
        capture: Option<Capture<'_>>,
    ) -> Result<Option<MovementSpeech>, ()> {
        let Some(mut turn) = turn else {
            return Ok(None);
        };
        let mut runtime = turn.runtime.lock().await;
        let reservation = turn.reservation.take().ok_or(())?;
        let target = reservation.proof().live_target();
        if reservation.release(&mut runtime).is_err() {
            runtime.retire_owner_cycle();
            return Err(());
        }
        let farewell = capture
            .and_then(|capture| capture.driven_out)
            .zip(target)
            .filter(|_| {
                matches!(
                    outcome,
                    crate::durability::quest_state::QuestTransitionOutcome::Committed(_)
                )
            })
            .and_then(|(out, target)| {
                MovementSpeech::capture_monster(&runtime, target, MONSTER_SAY, &out.says)
            });
        let mut guard = CaptureCommitGuard::new(&mut runtime, capture.is_some());
        guard.arm();
        guard.finish(outcome, target, capture)?;
        Ok(farewell)
    }
}

impl Drop for CreatureTurn<'_, '_> {
    fn drop(&mut self) {
        if let Some(reservation) = self.reservation.take() {
            // Only capture has a live removal to publish after the durable commit.
            if !self.capture {
                let participants = reservation.into_participants();
                if let Ok(mut runtime) = self.runtime.try_lock() {
                    participants.release_if_current(&mut runtime);
                } else {
                    self.cleanup
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(participants);
                }
                return;
            }
            if let Ok(mut runtime) = self.runtime.try_lock() {
                if runtime.binding().runtime_scope() == self.actor.runtime_scope()
                    && runtime.binding().scope_generation() == self.actor.scope_generation()
                {
                    runtime.retire_owner_cycle();
                }
            } else {
                self.cancelled
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(self.actor);
            }
        }
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Ordinary carried quest tools borrow the same fenced quest/value owner as
    /// NPC exchanges. The selected instance and ingress remain in its input proof.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_unit_err)]
    pub async fn use_carried_quest_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        corpse: Option<[u8; 16]>,
        views: Option<
            &oteryn_gameplay_dispatch_core::gameplay_transport::item_view::SessionItemView,
        >,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        use crate::durability::character_progression::CharacterProgressionError;
        use crate::durability::quest_state::QuestCause;
        use crate::durability::quest_state::QuestTransitionOutcome;
        use crate::durability::quest_state::QuestTransitionRequest;
        use crate::durability::reward_claim_mint::QuestCarriedUse;
        use crate::durability::reward_claim_mint::QuestRewardAdmission;
        use oteryn_gameplay_quests::quest::reward_callbacks;
        let Some(item_fence) = command.item_fence else {
            return Ok(None);
        };
        if !matches!(
            item_fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) {
            return Ok(None);
        }
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let encoded =
            oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent).map_err(|_| ())?;
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        // This read also precedes ordinary map tools such as a rope. Give a busy
        // checkout the normal command budget before deciding whether to dispatch.
        let receipt = AdmissionRetryBudget::for_command(self.root)
            .retry_durability("carried_quest_use_receipt", || async {
                if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::is_fresh(command) {
                    return Ok(Ok(None));
                }
                match self
                    .root
                    .reconcile_quest_carried_use(
                        self.character,
                        item_fence.character_id,
                        command_ref,
                        encoded.clone(),
                    )
                    .await
                {
                    Err(CharacterProgressionError::Unavailable(error)) => {
                        Err(oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read(error))
                    }
                    result => Ok(result),
                }
            })
            .await
            // The receipt read precedes every write of this owner: nothing was issued. A busy
            // holder parks the command, any other failure leaves the receipt unread.
            .map_err(|error| oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error))?
            .map_err(|_| ())?;
        if let Some(matches) = receipt {
            if matches && intent.use_with_map_item.is_some() {
                self.states.loop_ground.invalidate();
                self.refresh_quest_session(command.game_session_id, false)
                    .await;
            }
            if matches {
                self.resume_carried_quest_creature(command_ref, actor)
                    .await?;
            }
            return Ok(Some(outcome(if matches {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            })));
        }
        let selected = match (&intent.target, source) {
            (_, Some(ItemKey::Instance(item))) => Some(item),
            (oteryn_protocol_oteryn::world_object::UseTarget::ItemByDefinition(_), None)
                if corpse.is_some() =>
            {
                None
            }
            _ => return Ok(None),
        };
        let Ok(inventory) = self.use_inventory(item_fence).await else {
            return Ok(None);
        };
        if let Some(outcome) = self
            .use_ground_definition_callback(
                actor, command, intent, selected, corpse, &inventory, &encoded,
            )
            .await?
        {
            return Ok(Some(outcome));
        }
        let Some(source) = selected else {
            return self
                .use_carried_quest_item_selected(
                    oteryn_gameplay_dispatch_core::gameplay_transport::cosmetic_item_use::QuestItemCommand { actor, command },
                    intent,
                    None,
                    corpse.map(ItemKey::Instance),
                    false,
                    Some(CarriedQuestUseRead {
                        command: command_ref,
                        encoded,
                        inventory: &inventory,
                    }),
                    views,
                )
                .await;
        };
        let Some(item) = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
            .chain(inventory.equipment.iter().filter(|item| {
                corpse.is_some() && item.definition.production_key == TOOL_BINDINGS.corpse_tool
            }))
            .find(|item| item.item_instance_id == source)
        else {
            return self
                .use_survey_tool(actor, command, intent, source, None)
                .await;
        };
        if let Some(outcome) = self
            .use_survey_tool(
                actor,
                command,
                intent,
                source,
                Some(&item.definition.production_key),
            )
            .await?
        {
            return Ok(Some(outcome));
        }
        let Some(catalogue) = self.quest_catalogue.as_deref() else {
            return Ok(None);
        };
        // Historical exchange commands still reconcile above. Fresh packages use the Item writer.
        if item.definition.production_key == crate::durability::consume_transform::CRYSTAL_PACKAGE {
            return Ok(None);
        }
        // The lantern's own writer also names the hidden door; an exchange row must not hide it.
        if oteryn_gameplay_items::novelty_items::is_ghostsilver_lantern(
            &item.definition.production_key,
        ) {
            return Ok(None);
        }
        let callbacks = reward_callbacks::resolved_callbacks(catalogue).map_err(|_| ())?;
        let mut bound = callbacks
            .iter()
            .filter(|c| c.carried_item.as_deref() == Some(&item.definition.production_key))
            // Selected two-input recipes retain their own M20 admission owner.
            .filter(|c| c.carried_target.is_none() && !c.fresh_corpse)
            .filter(|c| c.corpse_target.is_some() == corpse.is_some())
            .collect::<Vec<_>>();
        // An item target of the actor's own inventory, such as the stone under a pick, arrives
        // as `corpse` too. No body lies in a bag, so a row for a body does not claim it.
        if corpse.is_some_and(|target| {
            is_carried(
                target,
                inventory
                    .backpack
                    .iter()
                    .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
                    .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
                    .chain(inventory.equipment.iter())
                    .map(|item| item.item_instance_id),
            )
        }) {
            bound.clear();
        }
        let use_selected = || {
            self.use_carried_quest_item_selected(
                oteryn_gameplay_dispatch_core::gameplay_transport::cosmetic_item_use::QuestItemCommand { actor, command },
                intent,
                Some(ItemKey::Instance(source)),
                corpse.map(ItemKey::Instance),
                false,
                Some(CarriedQuestUseRead {
                    command: command_ref,
                    encoded: encoded.clone(),
                    inventory: &inventory,
                }),
                views,
            )
        };
        let target_appearance = if let Some(corpse) = corpse
            && !bound.is_empty()
            // Without a World map no body has a known appearance: the row's own target decides.
            && let Some(map) = self.bundle_map()
        {
            let index = {
                let runtime = self.runtime.lock().await;
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                )
                .ok_or(())?
            };
            self.host
                .loop_ground(map.overlay.base(), Some(index))
                .await
                .and_then(|ground| ground.appearance(corpse))
        } else {
            None
        };
        // A row for one body does not take the tool away from every other body: a knife with
        // a quest corpse still skins the ordinary ones. A body this row already transformed
        // stays with the row, so a repeated command finds its receipt.
        if let Some(appearance) = target_appearance {
            bound.retain(|callback| {
                callback.corpse_target.as_ref().is_none_or(|target| {
                    target.appearance == appearance
                        || target
                            .transform
                            .as_ref()
                            .is_some_and(|spec| u32::from(spec.replacement) == appearance)
                })
            });
        }
        if bound.is_empty() {
            return if corpse.is_some() || intent.use_with.is_some() {
                use_selected().await
            } else {
                Ok(None)
            };
        }
        // A carried row never names a World object. The same tool can have a row of its own
        // there, like the birdcage at the parrots' tree, and an ordinary tool its handler.
        if corpse.is_none()
            && matches!(
                intent.use_with_map_item,
                Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Object(
                    _
                ))
            )
        {
            return Ok(None);
        }
        if (corpse.is_none() && intent.use_with_map_item.is_some())
            || (corpse.is_some()
                && (!matches!(
                    intent.use_with_map_item,
                    Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(_))
                ) || intent.use_with.is_some()))
            || intent.use_with_position.is_some()
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(source))
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        {
            let (runtime, states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        let Some(catalogue) = self.quest_catalogue.as_ref() else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let survey_position = self.carried_survey_position(actor, &bound).await?;
        let refused = carried_refusal(&bound);
        let selected = {
            let sessions = self.states.quest_sessions.lock().map_err(|_| ())?;
            let tracks = sessions
                .get(&command.game_session_id)
                .and_then(|s| s.copy.as_ref())
                .ok_or(())?
                .tracks();
            let eligible =
                |storage: &[oteryn_gameplay_quests::quest::world_callbacks::Storage]| {
                    storage.iter().all(|s| {
                        tracks
                            .get(&s.track)
                            .copied()
                            .or_else(|| catalogue.track(&s.track).map(|t| t.initial))
                            .is_some_and(|v| (s.minimum..=s.maximum).contains(&v))
                    })
                };
            bound
                .into_iter()
                .filter(|c| {
                    (if let Some(target) = &c.corpse_target {
                        corpse.is_some_and(|id| target.accepts_body(id))
                            && (!target.advance_decay
                                || target_appearance == Some(target.appearance))
                    } else {
                        (c.peer_requires.is_some()
                            || c.creature_target.is_some()
                            || c.self_target.is_some())
                            == intent.use_with.is_some()
                    }) && matches_carried_site(c, survey_position)
                        && reward_callbacks::fresh_carried_source(c, catalogue, tracks)
                        && eligible(&c.storage)
                        && c.requires.iter().all(|r| r.holds(catalogue, tracks))
                        && c.state_ops
                            .iter()
                            .all(|op| op.advisory_holds(catalogue, tracks))
                        && c.participants.iter().all(|p| {
                            eligible(&p.storage)
                                && p.state_ops
                                    .iter()
                                    .all(|op| op.advisory_holds(catalogue, tracks))
                        })
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        let Ok(callback) = self.one_carried_callback(actor, intent, selected).await else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let Some(callback) = callback else {
            // The same tool's fresh-corpse callback keeps its target owner.
            if corpse.is_some()
                && callbacks.iter().any(|c| {
                    c.fresh_corpse
                        && c.carried_item.as_deref() == Some(&item.definition.production_key)
                })
            {
                return use_selected().await;
            }
            self.say_use_lines(command, refused);
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        // A queued duplicate may have probed before the first use committed.
        // Reconcile again after serialization, while its former target can be absent.
        if (callback.capture_creature
            || callback.temporary_creature.is_some()
            || callback.npc_tool_target().is_some())
            && let Some(matches) = self
                .root
                .reconcile_quest_carried_use(
                    self.character,
                    item_fence.character_id,
                    command_ref,
                    encoded.clone(),
                )
                .await
                .map_err(|_| ())?
        {
            if matches && callback.temporary_creature.is_some() {
                self.settle_carried_quest_creature(command_ref, actor, true)
                    .await;
            }
            return Ok(Some(outcome(if matches {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            })));
        }
        let fence = self
            .current_quest_fence(command.game_session_id)
            .await
            .map_err(|_| ())?
            .ok_or(())?;
        if fence.item_fence() != item_fence {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        if !self
            .survey_allows_use(actor, command, callback.survey.as_ref())
            .await?
        {
            return Ok(Some(outcome(UseDisposition::Committed)));
        }
        let peer = if callback.peer_requires.is_some() {
            match self.quest_peer_use(actor, command, intent).await {
                Ok(peer) => peer,
                Err(()) => return Ok(Some(outcome(UseDisposition::Rejected))),
            }
        } else {
            None
        };
        let Some(scripted) = self
            .admit_reward_scripts(&callback.key, actor, command_ref, intent)
            .await
        else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        // Some of these tools take the corpse with what is in it. The lane is held, so the use is
        // tried again while loot from it is unsaved.
        let used: Vec<_> = corpse.into_iter().collect();
        let Some(_corpse_write) = self.states.corpse_write(Corpses::These(&used)) else {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::park_unsaved_corpse();
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        // Reserve only the participants during the Character commit.
        let mut revision = self.revision_sequencer.acquire(fence.character_id).await;
        let npc_tool = callback.npc_tool_target().is_some();
        let npc_snapshot = if npc_tool {
            if !visible_target {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let (runtime, states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let Some(proof) = QuestCreatureUseProof::read_current(
                &runtime,
                actor,
                fence,
                command_ref,
                &callback,
                intent,
            )
            .and_then(QuestCreatureUseProof::into_npc_snapshot) else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            Some(proof)
        } else {
            None
        };
        let native = self
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or(())?;
        let creature = if npc_tool {
            None
        } else {
            match CreatureTurn::acquire(
                self,
                QuestCreatureRequest {
                    actor,
                    fence,
                    command: command_ref,
                    callback: &callback,
                    intent,
                },
                corpse,
                None,
                &permit,
            )
            .await
            {
                Ok(turn) => turn,
                Err(disposition) => return Ok(Some(outcome(disposition))),
            }
        };
        let weights = NativeItemWeights(native).for_admission(&self.0);
        let use_ = QuestCarriedUse {
            recipe_target: None,
            source,
            intent: encoded,
        };
        let samples_corpse = callback.corpse_target.is_some();
        let capture = callback
            .creature_target
            .as_deref()
            .filter(|_| callback.capture_creature)
            .map(|key| Capture {
                key,
                driven_out: callback.driven_out.as_ref(),
            });
        let transform = callback.corpse_transform().cloned();
        let ground_change =
            oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::GroundChange(
                transform.as_ref().map(|_| &self.states.loop_ground),
            );
        let temporary_creature = if let Some(effect) = callback.temporary_creature.clone() {
            let Some(new) =
                self.reserve_carried_quest_creature(actor, command_ref, item_fence, effect)
            else {
                return Ok(Some(outcome(UseDisposition::Exhausted)));
            };
            Some(new)
        } else {
            None
        };
        let result = revision
            .commit_quest_reward(
                self.root,
                self.character,
                self.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key,
                    cause: QuestCause::Command(command_ref),
                },
                std::sync::Arc::clone(catalogue),
                QuestRewardAdmission {
                    selected_fish: None,
                    native,
                    weights: &weights,
                    fee_payment: None,
                    actor_conditions: None,
                    carried_use: Some(&use_),
                    creature_use: creature
                        .as_ref()
                        .and_then(|turn| turn.proof())
                        .or(npc_snapshot.as_ref()),
                    peer_use: peer.as_ref(),
                },
                &self.premium_coordinator,
            )
            .await
            .map_err(|_| ())?;
        let transformed = creature
            .as_ref()
            .and_then(CreatureTurn::proof)
            .and_then(|proof| proof.staged_corpse_outcome());
        if let Some(farewell) = CreatureTurn::finish(creature, &result, capture).await? {
            let private = callback.driven_out.as_ref().is_some_and(|out| out.private);
            self.show_driven_out(
                farewell,
                &callback.magic_effects,
                private.then_some(command),
            );
        }
        if matches!(result, QuestTransitionOutcome::Committed(_))
            && let Some(rule) = &transform
        {
            let (draw, cell) = transformed.ok_or(())?;
            let mut runtime = self.runtime.lock().await;
            self.project_corpse_outcome(&mut runtime, actor, command_ref, rule, draw, cell)
                .await?;
        }
        drop(ground_change);
        if let Some(new) = temporary_creature {
            #[cfg(any(test, feature = "test-support"))]
            if matches!(result, QuestTransitionOutcome::Committed(_))
                && self
                    .states
                    .quest_callbacks
                    .interrupt_after_commit
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
            {
                return Err(());
            }
            let publish = matches!(result, QuestTransitionOutcome::Committed(_))
                || (!new && matches!(result, QuestTransitionOutcome::AlreadyCommitted(_)));
            self.settle_carried_quest_creature(command_ref, actor, publish)
                .await;
        }
        drop(revision);
        if matches!(result, QuestTransitionOutcome::Committed(_)) {
            self.apply_use_damage(actor, command, &callback.magic_effects)
                .await;
            self.say_use_lines(command, &callback.reply);
            self.show_use_cues(actor, &callback.magic_effects).await;
        }
        if matches!(result, QuestTransitionOutcome::Committed(_)) && callback.survey.is_some() {
            let session = command.game_session_id;
            if callback.carried_item.as_deref() == Some(TOOL_BINDINGS.thermometer) {
                self.states
                    .chat
                    .push_quest_feedback(session, TOOL_BINDINGS.melted);
                let runtime = self.runtime.lock().await;
                if let Some(map) = self.bundle_map()
                    && let Ok(position) = runtime.read_actor_position(actor)
                    && let Some(tile) =
                        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native(
                            position.position(),
                        )
                {
                    map.facts.emit_movement_effect(tile, 16);
                }
            } else if !callback.take.is_empty() {
                self.states
                    .chat
                    .push_quest_feedback(session, TOOL_BINDINGS.report);
            }
        }
        drop(permit);
        let disposition = if matches!(
            result,
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)
        ) {
            if samples_corpse {
                self.states.loop_ground.invalidate();
            }
            self.refresh_quest_session(command.game_session_id, false)
                .await;
            UseDisposition::Committed
        } else {
            // Of a corpse only the closed values, such as its waiting time, have an own text.
            if !samples_corpse
                || matches!(
                    result,
                    QuestTransitionOutcome::Refused(
                        oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch
                    )
                )
            {
                self.say_use_lines(command, &callback.failure_reply);
            }
            UseDisposition::Rejected
        };
        self.settle_reward_scripts(scripted, disposition).await;
        Ok(Some(outcome(disposition)))
    }
}

#[cfg(test)]
mod tests {
    use super::is_carried;

    #[test]
    fn a_stone_in_the_bag_is_no_body_on_the_ground() {
        let (stone, body) = ([1; 16], [2; 16]);
        assert!(is_carried(stone, [[3; 16], stone].into_iter()));
        assert!(!is_carried(body, [[3; 16], stone].into_iter()));
    }
}
