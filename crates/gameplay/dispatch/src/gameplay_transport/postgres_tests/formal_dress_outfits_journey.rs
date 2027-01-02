//! The palace exhibition and its once-only outfit, accessories and achievement.
use std::{sync::Arc, time::Duration};

use super::fixture::{Harness, debug, id};
use super::m39_bone_journey_fixtures::carried;
use super::quest_world_callbacks_fixtures::{callback, wire};
use super::questpc7_outfit_items_fixtures::use_token;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::{QuestLogLines, QuestLogObservation};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::npc_service::{
    COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent, decode_npc_intent_result,
    encode_npc_talk_intent,
};
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
    encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::East;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command,
};

const QUEST: &str = "oteryn:quest.formal_dress_outfits_quest";
const TRACK: &str = "oteryn:quest-progress/questpc7/formal/programme";
const OUTFIT: &str = "oteryn:outfit.formal_dress";
const KING: &str = "oteryn:npc.king_tibianus";
const BUTTON: u32 = 37604;
const PLUME: u32 = 37605;

#[test]
fn formal_dress_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        super::reset();
        let h = Harness::create_quest_reward(admin, "formal_dress_journey", true).await?;
        eprintln!("POSTGRES_CASE_STARTED formal_dress_outfits_full_journey");
        let result = play(&h).await;
        h.cleanup().await?;
        result
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED formal_dress_outfits_full_journey duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&lowered)?.content;
    let journal_index = u32::try_from(
        journal
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == QUEST && quest.shown_in_quest_log)
            .ok_or("Formal Dress journal is absent")?,
    )?;
    let entry = callback("questpc7-formal-entry")?;
    let entry_cell = entry.selector.position.ok_or("exhibition entrance")?;
    let display = callback("questpc7-formal-display")?;
    let display_cell = display.selector.position.ok_or("exhibition display")?;
    let start = TilePos {
        x: entry_cell.x.checked_sub(1).ok_or("palace start")?,
        y: entry_cell.y,
        floor: entry_cell.floor,
    };
    let king_cell = king_position()?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_region(
        TilePos {
            x: king_cell.x,
            ..start
        },
        TilePos {
            x: display_cell.x,
            y: king_cell.y,
            ..start
        },
        start,
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
        4,
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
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
    owner.quest_log_content = Some(QuestLogLines::new(journal.clone()).ok_or("journal bounds")?);

    let mut admitted = deps.admitted;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "admission fence")?
        .ok_or("admission fence")?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(admitted.game_session_id).await?;
    admitted.item_fence = Some(fence.item_fence());
    admitted.controller = Some(ControllerBinding {
        transport: current.current_transport().ok_or("controller")?,
        account_id: id(40),
    });
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &[3, 4, 6, 11, 15, 16, 18, 25])
            .ok_or("journey capabilities")?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));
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
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    let (facts, build) = super::character_build_fixtures::initialize_build(
        &owner,
        admitted.game_session_id,
        "monk",
        90,
    )
    .await?;
    let level = entry.minimum_level.ok_or("exhibition level gate")?;
    assert!(facts.level < level);
    {
        let runtime = owner.runtime.lock().await;
        let mut spells = owner.states.spell_states.lock().await;
        assert!(
            spells
                .initialize(
                    &runtime,
                    deps.actor,
                    admitted.game_session_id,
                    facts,
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some()
        );
        assert!(spells.load_owned_build(&runtime, deps.actor, admitted.game_session_id, &build));
    }
    owner.admit_quest_session(&admitted).await;
    let [king] = super::questl2_fixture::install_at(&owner, &admitted, [KING], [king_cell]).await?;
    let mut journey = Journey {
        owner: &mut owner,
        admitted,
        h,
        king,
        journal: &journal,
        journal_index,
    };
    journey.owner.premium_coordinator = Some(&premium);
    journey
        .owner
        .admit_premium(id(40), admitted.game_session_id);
    journey.expect(None, (0, 0), None).await?;
    journey
        .talk("anniversary exhibition", NpcIntentDisposition::Rejected)
        .await?;
    super::qengine_outfit_stories_fixtures::earn_level(
        journey.owner,
        &journey.admitted,
        &authority,
        level,
    )
    .await?;
    journey
        .owner
        .states
        .level_refresh
        .mark([fence.character_id]);
    Box::pin(
        journey
            .owner
            .refresh_level_up_vitals(deps.actor, admitted.game_session_id),
    )
    .await;
    journey.owner.premium_coordinator = None;
    journey
        .talk("anniversary exhibition", NpcIntentDisposition::Rejected)
        .await?;
    journey.expect(None, (0, 0), None).await?;
    journey.owner.premium_coordinator = Some(&premium);
    journey
        .owner
        .admit_premium(id(40), admitted.game_session_id);
    journey
        .talk("anniversary exhibition", NpcIntentDisposition::Ok)
        .await?;
    journey.expect(Some(0), (0, 0), None).await?;

    super::annihilator_route_fixtures::step(journey.owner, &mut journey.admitted, East).await?;
    journey.expect(Some(1), (0, 0), None).await?;
    journey
        .display(display_cell, UseDisposition::Committed)
        .await?;
    journey.expect(Some(2), (0, 0), Some(0)).await?;
    journey
        .talk("formal brass button", NpcIntentDisposition::Ok)
        .await?;
    journey.expect(Some(3), (1, 0), Some(0)).await?;
    journey
        .talk("formal decorative plume", NpcIntentDisposition::Rejected)
        .await?;
    use_token(journey.owner, &mut journey.admitted, BUTTON).await?;
    journey.expect(Some(3), (0, 0), Some(2)).await?;
    journey
        .talk("formal decorative plume", NpcIntentDisposition::Ok)
        .await?;
    journey.expect(Some(4), (0, 1), Some(2)).await?;
    journey
        .talk("complete formal dress", NpcIntentDisposition::Rejected)
        .await?;
    use_token(journey.owner, &mut journey.admitted, PLUME).await?;
    journey.expect(Some(4), (0, 0), Some(3)).await?;
    journey
        .talk("complete formal dress", NpcIntentDisposition::Ok)
        .await?;
    journey.expect(Some(5), (0, 0), Some(3)).await?;
    journey.receipts().await?;

    journey.relog(&deps, level).await?;
    journey.expect(Some(5), (0, 0), Some(3)).await?;
    journey.receipts().await?;
    journey
        .display(display_cell, UseDisposition::Rejected)
        .await?;
    for text in [
        "formal brass button",
        "formal decorative plume",
        "complete formal dress",
    ] {
        journey.talk(text, NpcIntentDisposition::Rejected).await?;
    }
    journey.expect(Some(5), (0, 0), Some(3)).await?;
    journey.receipts().await?;
    journey.query_completed_line().await
}

fn king_position() -> TestResult<Position> {
    let source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json",
    )))?;
    let rows = source["records"]
        .as_array()
        .ok_or("palace NPC placements")?;
    let king = rows
        .iter()
        .map(|row| &row["declaration"])
        .find(|record| record["npc"] == KING)
        .ok_or("King Tibianus placement")?;
    let cell = &king["cell"];
    Ok(Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("king x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("king y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("king floor")?)?,
    })
}

struct Journey<'a, 'b, 'c, 'd> {
    owner: &'a mut ComposedFreshAdmission<'b, 'c, 'd>,
    admitted: AdmittedSession,
    h: &'a Harness,
    king: EntityRef,
    journal: &'a oteryn_gameplay_quests::quest::log::QuestLogContent,
    journal_index: u32,
}

impl Journey<'_, '_, '_, '_> {
    fn advance_clock(&mut self) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("owner clock")?;
        Ok(())
    }

    async fn talk(&mut self, text: &str, expected: NpcIntentDisposition) -> TestResult {
        self.advance_clock()?;
        let first = self.admitted.continuity.next_command_id;
        let commands = ["Hail King!", text]
            .into_iter()
            .zip(first..)
            .map(|(word, id)| {
                let payload = encode_npc_talk_intent(&NpcTalkIntent {
                    npc_actor: self.king,
                    text: word.into(),
                })
                .map_err(debug)?;
                Ok((id, COMMAND_TYPE_NPC_TALK_INTENT, payload))
            })
            .collect::<TestResult<_>>()?;
        let replies =
            super::questl2_fixture::wire_sequence(self.owner, &mut self.admitted, commands).await?;
        assert_eq!(
            decode_npc_intent_result(&replies[0]).map_err(debug)?,
            NpcIntentDisposition::Ok,
            "greet the king"
        );
        assert_eq!(
            decode_npc_intent_result(&replies[1]).map_err(debug)?,
            expected,
            "{text}"
        );
        Ok(())
    }

    async fn display(&mut self, cell: Position, expected: UseDisposition) -> TestResult {
        self.advance_clock()?;
        let map = self.owner.bundle_map().ok_or("palace map")?;
        let key = oteryn_world_bundle::bundle::placement_key(cell.floor, cell.x, cell.y, 2)
            .ok_or("exhibition object")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let payload = encode_use_intent(&WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })
        .map_err(debug)?;
        let next = self.admitted.continuity.next_command_id;
        let result = wire(
            self.owner,
            &mut self.admitted,
            next,
            COMMAND_TYPE_USE_INTENT,
            payload,
        )
        .await?;
        assert_eq!(
            decode_use_result(&result).map_err(debug)?,
            expected,
            "exhibition display"
        );
        Ok(())
    }

    async fn expect(
        &self,
        stage: Option<i64>,
        items: (i64, i64),
        addons: Option<u8>,
    ) -> TestResult {
        let actor = self.admitted.runtime_actor.ok_or("actor")?;
        let session = self.admitted.game_session_id;
        let QuestLogObservation::Changed(source) =
            self.owner.quest_log_observation(actor, session, None).await
        else {
            return Err("quest log source unavailable".into());
        };
        assert_eq!(source.copy.track_value(TRACK), stage);
        let line = self.journal.line(&*source.copy, self.journal_index);
        if let Some(stage) = stage {
            let line = line.ok_or("Formal Dress quest line missing after a committed stage")?;
            assert_eq!(line.completed, stage == 5);
            assert_eq!(line.missions.len(), 1);
            assert_eq!(line.missions[0].done, stage == 5);
            let expected = [
                "Visit the anniversary exhibition.",
                "Use the display to claim your Formal Dress.",
                "Ask the king for a Brass Button.",
                "Attach the Brass Button, then ask the king for a Decorative Plume.",
                "Attach the Decorative Plume, then report back to the king.",
                "You completed the exhibition and earned Sharp Dressed.",
            ];
            assert_eq!(line.missions[0].text, expected[usize::try_from(stage)?]);
        } else {
            assert!(line.is_none(), "the quest is hidden before admission");
        }
        assert_eq!(
            (
                carried(self.h, BUTTON).await?,
                carried(self.h, PLUME).await?
            ),
            items
        );
        let appearance = self
            .owner
            .appearance_observation(actor, session, vec![])
            .await
            .ok_or("appearance")?;
        assert_eq!(
            appearance
                .catalogue
                .outfits
                .iter()
                .find(|outfit| outfit.key == OUTFIT)
                .map(|outfit| outfit.permitted_addons),
            addons
        );
        Ok(())
    }

    async fn receipts(&self) -> TestResult {
        let unlocks: Vec<String> = sqlx::query_scalar(
            "SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE account_id=encode($1,'hex')::uuid AND (unlock_key LIKE 'oteryn:outfit.formal_dress/%' OR unlock_key LIKE 'oteryn:item-grant.outfit.1460-1461.%') ORDER BY unlock_key"
        ).bind(id(40).as_slice()).fetch_all(&self.h.pool).await?;
        assert_eq!(
            unlocks,
            [
                "oteryn:item-grant.outfit.1460-1461.addon1",
                "oteryn:item-grant.outfit.1460-1461.addon2",
                "oteryn:outfit.formal_dress/quest-grant/0",
            ]
        );
        let achievement: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/sharp_dressed'"
        ).fetch_one(&self.h.pool).await?;
        assert_eq!(achievement, 1);
        let receipts: Vec<i64> = sqlx::query_scalar(
            "SELECT values_after[1] FROM game_character_quest_receipts WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid ORDER BY committed_character_revision"
        ).bind(QUEST).bind(id(41).as_slice()).fetch_all(&self.h.pool).await?;
        assert_eq!(receipts, [0, 1, 2, 3, 4, 5]);
        let completed: bool = sqlx::query_scalar(
            "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid"
        ).bind(QUEST).bind(id(41).as_slice()).fetch_one(&self.h.pool).await?;
        assert!(completed);
        Ok(())
    }

    async fn relog(&mut self, deps: &Dependencies, level: u32) -> TestResult {
        let old = self.admitted.game_session_id;
        let store = FreshAdmissionStore::from_root(self.h.root.clone());
        let previous = store
            .current_session(old)
            .await?
            .current_character_lease()
            .generation();
        assert_eq!(
            self.owner.logout_session(self.admitted).await,
            LogoutReply::Result(LogoutResult::Accepted)
        );
        let session = super::full_world_support::relogin(self.h).await?;
        assert_ne!(session, old);
        let current = store.current_session(session).await?;
        let lease = current.current_character_lease();
        assert_eq!(lease.generation(), previous + 1);
        let fence = self
            .owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "successor fence")?
            .ok_or("successor session")?;
        let position = self
            .owner
            .read_admission_position(fence)
            .await
            .map_err(|()| "successor position")?;
        assert!(matches!(position, AdmissionPosition::Stored(_)));
        let actor = {
            let mut runtime = self.owner.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .bind_attacker_lease(actor, session, lease)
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
                selected_capabilities: self.admitted.continuity.selected_capabilities,
                ..SessionContinuity::FRESH
            },
            ..self.admitted
        };
        self.owner.admit_premium(id(40), session);
        self.owner
            .admit_progression_session(&mut self.admitted)
            .await;
        self.owner.admit_quest_session(&self.admitted).await;
        deps.initialize_player(self.owner, actor, session).await;
        self.owner.states.level_refresh.mark([fence.character_id]);
        Box::pin(self.owner.refresh_level_up_vitals(actor, session)).await;
        {
            let runtime = self.owner.runtime.lock().await;
            let spells = self.owner.states.spell_states.lock().await;
            let live = spells
                .get(&runtime, actor, session)
                .ok_or("successor level")?;
            assert_eq!(live.character_facts().level, level);
        }
        assert!(
            self.owner
                .session_premium_gate(session)
                .await
                .premium_current()
        );
        self.owner
            .states
            .chat
            .admit(session, "Quest witness", self.owner.owner_now());
        self.owner.states.chat.set_npc_service(session);
        Ok(())
    }

    async fn query_completed_line(&self) -> TestResult {
        let command_id = self.admitted.continuity.next_command_id;
        let frame = encode_client_command(
            self.admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
                payload: &encode_quest_log_query(&QuestLogQuery::Quest {
                    quest_index: self.journal_index,
                })
                .map_err(debug)?,
            },
        )
        .map_err(debug)?;
        let mut input = u32::try_from(frame.len())?.to_be_bytes().to_vec();
        input.extend(frame);
        let (_, output) = super::weather_wire_fixtures::fixture_access::serve_input(
            self.owner,
            self.admitted,
            &input,
        )
        .await?;
        let mut frames = output.as_slice();
        let mut accepted = false;
        let mut completed = false;
        while !frames.is_empty() {
            let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut frames).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(result.status, CommandStatus::Accepted);
                    accepted = true;
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id == 16
                        && let Some(QuestLogView::Line(line)) =
                            decode_quest_log(delta.payload).map_err(debug)?.view
                    {
                        assert_eq!(line.quest_index, self.journal_index);
                        assert!(line.completed);
                        assert_eq!(line.missions.len(), 1);
                        assert!(line.missions[0].done);
                        completed = true;
                    }
                }
                _ => {}
            }
        }
        assert!(
            accepted && completed,
            "completed Formal Dress line over the relogged connection"
        );
        Ok(())
    }
}
