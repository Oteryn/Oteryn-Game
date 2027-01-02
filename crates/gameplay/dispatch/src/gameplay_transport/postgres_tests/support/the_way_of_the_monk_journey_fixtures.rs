//! Fresh admission and production command helpers for the pilgrimage and monastery.
use std::{sync::Arc, time::Duration};

use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::starter_grant::StarterTemplate;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
        SessionContinuity,
    },
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::{QuestLogLines, QuestLogObservation},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::{ProjectedLine, QuestLogContent, loader::load_embedded_quest_log},
    world_callbacks::Position,
};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::{
    logout::LogoutResult,
    npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
        decode_npc_intent_result, encode_npc_talk_intent,
    },
    world_object::{
        COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
        encode_use_intent,
    },
    world_spatial::StepDirection,
    world_spatial_entities::EntityRef,
};

pub(super) struct Journey<'a, 'f, 's> {
    pub(super) owner: ComposedFreshAdmission<'a, 'f, 's>,
    pub(super) admitted: AdmittedSession,
    pub(super) h: &'a Harness,
    deps: &'a Dependencies,
    log: QuestLogContent,
    index: u32,
}

pub(super) fn run(
    name: &'static str,
    quest: &'static str,
    areas: Vec<(u16, u16)>,
    play: impl AsyncFnOnce(&mut Journey<'_, '_, '_>) -> TestResult + Send + 'static,
) -> TestResult {
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "quest_full_journey", false, false).await?;
        let result = admitted(&h, quest, &areas, play).await;
        h.cleanup().await?;
        result
    });
    result?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn admitted(
    h: &Harness,
    quest: &str,
    areas: &[(u16, u16)],
    play: impl AsyncFnOnce(&mut Journey<'_, '_, '_>) -> TestResult,
) -> TestResult {
    super::reset();
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("active production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::qc_pinned_world::world_near(native, areas)?;
    let start = local(Position {
        x: world.start().x,
        y: world.start().y,
        floor: world.start().floor,
    });
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activation.activation_sequence(),
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let index = u32::try_from(
        log.active()
            .quests()
            .iter()
            .position(|row| row.key == quest)
            .ok_or("quest log index")?,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log.clone()).ok_or("quest log bounds")?);
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh character")?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate::main(),
        )
        .await
        .map_err(debug)?;
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    eprintln!("POSTGRES_CASE_STARTED {quest}");
    play(&mut Journey {
        owner,
        admitted,
        h,
        deps: &deps,
        log,
        index,
    })
    .await
}

impl Journey<'_, '_, '_> {
    pub(super) async fn seat(&self, position: Position) -> TestResult {
        // These quests span disconnected source regions. Only inter-region travel
        // is arranged here, and all quest-affecting interactions use dispatch.
        self.owner
            .runtime
            .lock()
            .await
            .place_admitted_respawn(
                self.admitted.runtime_actor.ok_or("actor")?,
                self.admitted.game_session_id,
                Some(local(position)),
                |_| true,
            )
            .map_err(debug)?;
        Ok(())
    }

    pub(super) async fn position(&self) -> TestResult<Position> {
        let p = super::full_world_support::position(
            &self.owner,
            self.admitted.runtime_actor.ok_or("actor")?,
        )
        .await?;
        Ok(Position {
            x: u16::try_from(p.x)?,
            y: u16::try_from(p.y)?,
            floor: -i8::try_from(p.floor)?,
        })
    }

    pub(super) async fn step(&mut self, direction: StepDirection) -> TestResult {
        let id = self.admitted.continuity.next_command_id;
        super::m01b_explore_fixtures::koshei::step(
            &mut self.owner,
            &mut self.admitted,
            id,
            direction,
        )
        .await
    }

    pub(super) async fn use_at(
        &mut self,
        p: Position,
        ordinal: u8,
        expected: UseDisposition,
    ) -> TestResult {
        let map = self.owner.bundle_map().ok_or("source map")?;
        let key = oteryn_world_bundle::bundle::placement_key(p.floor, p.x, p.y, ordinal)
            .ok_or("placement key")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let payload = encode_use_intent(&WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })
        .map_err(debug)?;
        self.advance_clock(2)?;
        let id = self.admitted.continuity.next_command_id;
        let response = wire(
            &self.owner,
            &mut self.admitted,
            id,
            COMMAND_TYPE_USE_INTENT,
            payload,
        )
        .await?;
        assert_eq!(
            decode_use_result(&response).map_err(debug)?,
            expected,
            "USE {p:?} ordinal {ordinal}"
        );
        Ok(())
    }

    pub(super) async fn talk(
        &mut self,
        npc: EntityRef,
        words: &[&str],
    ) -> TestResult<NpcIntentDisposition> {
        self.advance_clock(2)?;
        let first = self.admitted.continuity.next_command_id;
        let commands = words
            .iter()
            .enumerate()
            .map(|(offset, text)| {
                let payload = encode_npc_talk_intent(&NpcTalkIntent {
                    npc_actor: npc,
                    text: (*text).into(),
                })
                .map_err(debug)?;
                Ok((
                    first + u64::try_from(offset)?,
                    COMMAND_TYPE_NPC_TALK_INTENT,
                    payload,
                ))
            })
            .collect::<TestResult<Vec<_>>>()?;
        let replies =
            super::questl2_fixture::wire_sequence(&self.owner, &mut self.admitted, commands)
                .await?;
        decode_npc_intent_result(replies.last().ok_or("NPC answer")?).map_err(debug)
    }

    pub(super) fn advance_clock(&mut self, seconds: u64) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(Duration::from_secs(seconds))
            .ok_or("owner clock")?;
        Ok(())
    }

    pub(super) async fn journal(&self) -> TestResult<Option<ProjectedLine>> {
        let observed = self
            .owner
            .quest_log_observation(
                self.admitted.runtime_actor.ok_or("actor")?,
                self.admitted.game_session_id,
                None,
            )
            .await;
        let QuestLogObservation::Changed(source) = observed else {
            return Err("live quest log unavailable".into());
        };
        Ok(self.log.line(&*source.copy, self.index))
    }

    pub(super) async fn assert_completed_log_on_wire(&self) -> TestResult {
        use oteryn_protocol_oteryn::quest_log::{
            COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, STATE_DOMAIN_QUEST_LOG,
            decode_quest_log, encode_quest_log_query,
        };
        use oteryn_protocol_oteryn::{
            ClientCommandValue, MessageType, decode_state_delta, decode_wire_envelope,
            encode_client_command,
        };
        let expected = self.journal().await?.ok_or("completed quest log line")?;
        let continuity = self.admitted.continuity;
        let command = encode_client_command(
            continuity.connection_generation,
            &ClientCommandValue {
                command_id: continuity.next_command_id,
                command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
                payload: &encode_quest_log_query(&QuestLogQuery::Quest {
                    quest_index: self.index,
                })
                .map_err(debug)?,
            },
        )
        .map_err(debug)?;
        let mut input = u32::try_from(command.len())?.to_be_bytes().to_vec();
        input.extend(command);
        let (_, output) = super::weather_wire_fixtures::fixture_access::serve_input(
            &self.owner,
            self.admitted,
            &input,
        )
        .await?;
        let mut frames = output.as_slice();
        while !frames.is_empty() {
            let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut frames).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_QUEST_LOG
                    && let Some(QuestLogView::Line(line)) =
                        decode_quest_log(delta.payload).map_err(debug)?.view
                {
                    assert_eq!(line.quest_index, self.index);
                    assert!(line.completed);
                    assert_eq!(line.missions.len(), expected.missions.len());
                    for (wire, expected) in line.missions.iter().zip(expected.missions) {
                        assert_eq!(
                            (wire.mission_index, &wire.name, &wire.text, wire.done),
                            (
                                expected.index,
                                &expected.name,
                                &expected.text,
                                expected.done
                            )
                        );
                    }
                    return Ok(());
                }
            }
        }
        Err("completed quest line missing from the successor's QUEST_LOG response".into())
    }

    pub(super) async fn claim_keys(&self) -> TestResult<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT claim_production_key FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key",
        ).bind(id(41).as_slice()).fetch_all(&self.h.pool).await?)
    }

    pub(super) async fn inventory(&self) -> TestResult<Vec<(String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity::bigint FROM game_item_container_entries e
             JOIN game_item_instances i USING (item_instance_id)
             WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
             ORDER BY i.definition_production_key,i.item_instance_id",
        ).bind(id(41).as_slice()).fetch_all(&self.h.pool).await?)
    }

    pub(super) async fn reconnect(&mut self) -> TestResult {
        self.advance_clock(120)?;
        let old = self.admitted;
        let store = FreshAdmissionStore::from_root(self.h.root.clone());
        let previous = store
            .current_session(old.game_session_id)
            .await?
            .current_character_lease();
        assert_eq!(
            self.owner.logout_session(old).await,
            LogoutReply::Result(LogoutResult::Accepted)
        );
        let successor = if old.game_session_id.as_bytes() == &id(110) {
            id(111)
        } else {
            id(110)
        };
        let session =
            super::full_world_support::relogin_as(self.h, id(41), id(40), successor).await?;
        assert_ne!(session, old.game_session_id);
        let current = store.current_session(session).await?;
        assert_eq!(
            current.current_character_lease().generation(),
            previous.generation() + 1
        );
        let fence = self
            .owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("successor session")?;
        let position = self
            .owner
            .read_admission_position(fence)
            .await
            .map_err(debug)?;
        assert!(matches!(position, AdmissionPosition::Stored(_)));
        let actor = {
            let mut runtime = self.owner.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .bind_attacker_lease(actor, session, current.current_character_lease())
                .map_err(debug)?;
            self.owner
                .initialize_admitted_position(&mut runtime, actor, session, &position)
                .await
                .map_err(debug)?;
            actor
        };
        assert!(self.owner.track_restored(session, actor, &position, fence));
        self.admitted = AdmittedSession {
            game_session_id: session,
            runtime_actor: Some(actor),
            controller: Some(ControllerBinding {
                transport: current.current_transport().ok_or("successor controller")?,
                account_id: id(40),
            }),
            item_fence: Some(fence.item_fence()),
            continuity: SessionContinuity {
                connection_generation: current.current_connection_generation().get(),
                selected_capabilities: old.continuity.selected_capabilities,
                ..SessionContinuity::FRESH
            },
            ..old
        };
        self.owner.admit_premium(id(40), session);
        self.owner
            .admit_progression_session(&mut self.admitted)
            .await;
        self.owner.admit_quest_session(&self.admitted).await;
        self.deps
            .initialize_player(&self.owner, actor, session)
            .await;
        self.owner
            .states
            .chat
            .admit(session, "Quest witness", self.owner.owner_now());
        self.owner.states.chat.set_npc_service(session);
        Ok(())
    }
}

impl Journey<'_, '_, '_> {
    pub(super) async fn check_monks_pack(&self, handed_in: bool) -> TestResult {
        let children: Vec<(String, bool)> = sqlx::query_as(
            "SELECT i.definition_production_key, coalesce(t.text = r.contents_plan->2->>'text'
                       AND t.writer_character_id IS NULL AND t.text_revision=1 AND t.text LIKE '%THEY ARE COMING', false)
             FROM game_reward_claim_mint_receipts r
             JOIN game_item_nested_entries e ON e.parent_item_instance_id=r.item_instance_id
             JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
             LEFT JOIN game_item_texts t ON t.item_instance_id=i.item_instance_id
             WHERE r.claim_production_key='oteryn:quest-callback/white-raven-monks-diary'
             AND i.lifecycle=1 AND i.quantity=1 ORDER BY e.placement_ordinal"
        ).fetch_all(&self.h.pool).await?;
        let mut expected = vec![(19148, false), (3123, false), (3212, true), (8275, false)];
        if handed_in {
            expected.remove(2);
        }
        assert_eq!(
            children,
            expected
                .into_iter()
                .map(|(id, written)| (format!("oteryn:item.tibia.i{id}"), written))
                .collect::<Vec<_>>()
        );
        Ok(())
    }
}
