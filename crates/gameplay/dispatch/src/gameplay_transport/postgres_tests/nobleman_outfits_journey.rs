//! Irmana's full-payment route, from first login in Venore to the restored outfit.
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{input_item, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::domain::currency::Coin;
use crate::durability::{fresh_admission::FreshAdmissionStore, starter_grant::StarterTemplate};
use crate::foundation::{ChannelContentPin, MovementFacing, MovementLocalPosition};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
        SessionContinuity,
    },
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    npc_talk::NpcTalkBook,
    quest_log::QuestLogLines,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    authored_bindings::native_dialogue_npcs,
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    reward_callbacks::offered_for,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    logout::LogoutResult,
    npc_service::NpcIntentDisposition,
    quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    },
    world_spatial::StepDirection,
    world_spatial_entities::EntityRef,
};
use std::{ffi::OsStr, path::Path, sync::Arc, time::Duration};

const NAME: &str = "nobleman_outfits_full_journey";
const QUEST: &str = "oteryn:quest.nobleman_outfits_quest";
const FIRST: &str = "oteryn:quest-progress/quest/u7_8/nobleman_outfits/nobleman_first_addon";
const SECOND: &str = "oteryn:quest-progress/quest/u7_8/nobleman_outfits/nobleman_second_addon";
const OUTFIT: &str = "oteryn:outfit.nobleman";
const ACHIEVEMENT: &str = "oteryn:achievement/aristocrat";
const NPC: &str = "oteryn:npc.irmana";

#[test]
fn nobleman_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        run(async |admin| {
            let h = Harness::create_quest_reward(admin, NAME, true).await?;
            let result = play(&h).await;
            h.cleanup().await?;
            result
        })
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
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
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    // The region contains Irmana's canonical Venore placement.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let project = oteryn_world_bundle_compiler::source::project_regions(&root, &[(128, 125)])?;
    let placement = project
        .families
        .npc_placements
        .iter()
        .find(|row| row.npc == NPC)
        .ok_or("production Irmana placement")?;
    let (x, y, floor) = placement.cell;
    let floor = -i8::try_from(floor)?;
    let tile = |x, y| TilePos { x, y, floor };
    let start = tile(x + 1, y + 1);
    let approach = tile(x + 1, y);
    let world = super::source_world_crop::world(tile(x, y), start, start, native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        world.frame_binding_digest(world_id),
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
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let (consumer, clock, premium_activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &premium_activation.activation_id,
            premium_activation.switch_over_us,
            premium_activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(premium_activation),
        Some(h.root.clone()),
    );
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&loaded)?.content;
    let hidden_index = journal
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST);
    assert!(hidden_index.is_none_or(|index| !journal.active().quests()[index].shown_in_quest_log));
    let callbacks = offered_for(loaded.catalogue())?;
    let callback = |suffix: &str| {
        let key = format!("oteryn:quest-reward/l4-nobleman-{suffix}");
        callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or("Irmana source callback")
    };
    let fee = |suffix| -> TestResult<u64> {
        let price = callback(suffix)?.fee.as_ref().ok_or("accessory fee")?;
        assert!(!price.include_bank);
        Ok(price.gold)
    };
    let second_fee = fee("second")?;
    // Leave enough cash for a repeat attempt after both purchases.
    let opening_balance = fee("first")? + 2 * second_fee;
    assert_eq!(opening_balance % Coin::Crystal.worth(), 0);
    let coins = u16::try_from(opening_balance / Coin::Crystal.worth())?;

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal).ok_or("quest log bounds")?);
    owner.premium_coordinator = Some(&premium);
    let catalogue = NpcDataCatalogue::load(
        &root.join("content"),
        OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let services = catalogue.service_model_for_project().map_err(debug)?;
    let contacts = native_dialogue_npcs()?;
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::from_model_with_native_quests(
            &services,
            &contacts.iter().map(String::as_str).collect::<Vec<_>>(),
        )));
    let mut admitted = deps.admitted;
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &[3, 4, 6, 13, 15, 16, 25])
            .ok_or("journey capabilities")?;

    let store = FreshAdmissionStore::from_root(h.root.clone());
    let session = admitted.game_session_id;
    let current = store.current_session(session).await?;
    let lease = current.current_character_lease();
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("first login fence")?;
    let npc = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, lease)
            .map_err(debug)?;
        let direction = match placement.direction {
            oteryn_world_bundle::npc::Direction::North => MovementFacing::North,
            oteryn_world_bundle::npc::Direction::South => MovementFacing::South,
            oteryn_world_bundle::npc::Direction::East => MovementFacing::East,
            oteryn_world_bundle::npc::Direction::West => MovementFacing::West,
        };
        runtime
            .place_npcs(
                &crate::foundation::NpcPlacementTable {
                    npcs: vec![crate::foundation::NpcPlacements {
                        key: NPC.into(),
                        placements: vec![crate::foundation::NpcPlacement {
                            x,
                            y,
                            floor,
                            direction,
                        }],
                    }],
                },
                |_| true,
                true,
            )
            .map_err(debug)?;
        let npc = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .next()
            .ok_or("live Irmana")?;
        EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        }
    };
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    // Publish the frame used by the crop before the inventory owners admit it.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(world.frame_binding_digest(world_id).as_slice()).execute(&h.pool).await?;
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
    admit_projections(&owner, &mut admitted, &deps).await?;
    assert!(owner.session_premium_gate(session).await.premium_current());

    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, StepDirection::North)
        .await?;
    assert_at(&owner, &admitted, approach).await?;
    let mut journey = Journey {
        owner: &mut owner,
        admitted: &mut admitted,
        h,
        hidden_index,
        opening_balance,
    };
    journey.expect([None, None], &[], 0).await?;

    // Supply carried tender through item custody. Each purchase runs through Irmana
    // and the carried-gold fee owner.
    input_item(
        journey.owner,
        fence.item_fence(),
        &Offering {
            position: Position {
                x: approach.x,
                y: approach.y,
                floor: approach.floor,
            },
            item: Coin::Crystal.production_key().into(),
            count: coins,
        },
        1,
        true,
    )
    .await?;
    journey.expect([None, None], &[], opening_balance).await?;

    for (suffix, tracks, grants, balance) in [
        ("first-start", [Some(1), None], &[][..], opening_balance),
        ("first", [Some(2), None], &[1][..], 2 * second_fee),
        ("second-start", [Some(2), Some(1)], &[1][..], 2 * second_fee),
        ("second", [Some(2), Some(2)], &[1, 2][..], second_fee),
    ] {
        let (disposition, _, _) = super::qengine_rewards_fixtures::wire_reward(
            journey.owner,
            journey.admitted,
            npc,
            callback(suffix)?,
            !suffix.ends_with("-start"),
        )
        .await?;
        assert_eq!(disposition, NpcIntentDisposition::Ok, "{suffix}");
        if suffix.ends_with("-start") {
            assert!(
                journey
                    .owner
                    .states
                    .chat
                    .engaged(journey.admitted.game_session_id)
                    .is_none(),
                "ordering must dismiss the customer"
            );
            let id = journey.admitted.continuity.next_command_id;
            assert_eq!(
                super::qengine_rewards_fixtures::talk(
                    journey.owner,
                    journey.admitted,
                    npc,
                    id,
                    "yes"
                )
                .await?,
                NpcIntentDisposition::NoConversation
            );
        }
        journey.expect(tracks, grants, balance).await?;
    }

    journey.reconnect(&deps, lease.generation()).await?;
    assert_at(journey.owner, journey.admitted, approach).await?;
    journey
        .expect([Some(2), Some(2)], &[1, 2], second_fee)
        .await?;
    let (refusal, _, _) = super::qengine_rewards_fixtures::wire_reward(
        journey.owner,
        journey.admitted,
        npc,
        callback("second")?,
        false,
    )
    .await?;
    assert_eq!(
        refusal,
        NpcIntentDisposition::Rejected,
        "Irmana must refuse a second collection despite sufficient funds"
    );
    journey
        .expect([Some(2), Some(2)], &[1, 2], second_fee)
        .await
}

struct Journey<'a, 'b, 'f, 's> {
    owner: &'a mut ComposedFreshAdmission<'b, 'f, 's>,
    admitted: &'a mut AdmittedSession,
    h: &'a Harness,
    hidden_index: Option<usize>,
    opening_balance: u64,
}

impl Journey<'_, '_, '_, '_> {
    async fn expect(&mut self, tracks: [Option<i64>; 2], grants: &[u8], gold: u64) -> TestResult {
        let fence = self
            .owner
            .current_quest_fence(self.admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("journey fence")?;
        let character = fence.character_id.as_bytes().as_slice();
        let state = self
            .h
            .root
            .read_character_quest_state(self.owner.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(
            [FIRST, SECOND].map(|key| state.tracks().get(key).copied()),
            tracks
        );
        // Crystal records completion in the two terminal purchase tracks.
        let complete = tracks == [Some(2), Some(2)];

        let query = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
        let command = self.admitted.continuity.next_command_id;
        let reply = wire(
            self.owner,
            self.admitted,
            command,
            COMMAND_TYPE_QUEST_LOG_QUERY,
            query,
        )
        .await?;
        let Some(QuestLogView::List(lines)) = decode_quest_log(&reply).map_err(debug)?.view else {
            return Err("quest log list missing".into());
        };
        assert!(
            self.hidden_index
                .is_none_or(|index| lines.iter().all(|line| line.quest_index as usize != index))
        );

        let appearance = self
            .owner
            .appearance_observation(
                self.admitted.runtime_actor.ok_or("admitted actor")?,
                self.admitted.game_session_id,
                vec![],
            )
            .await
            .ok_or("appearance observation")?;
        let option = appearance
            .catalogue
            .outfits
            .iter()
            .find(|entry| entry.key == OUTFIT)
            .ok_or("Premium Nobleman base outfit")?;
        assert_eq!(
            option.permitted_addons,
            grants.iter().fold(0, |mask, bit| mask | bit)
        );
        let unlocks: Vec<String> = sqlx::query_scalar(
            "SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE granting_character_id=encode($1,'hex')::uuid ORDER BY unlock_key",
        ).bind(character).fetch_all(&self.h.pool).await?;
        assert_eq!(
            unlocks,
            // The first purchase records the base grant and its addon.
            (!grants.is_empty())
                .then_some(0)
                .into_iter()
                .chain(grants.iter().copied())
                .map(|addon| format!("{OUTFIT}/quest-grant/{addon}"))
                .collect::<Vec<_>>()
        );
        let achievement_requests: Vec<String> = sqlx::query_scalar(
            "SELECT achievement_key FROM game_account_achievement_grant_requests WHERE character_id=encode($1,'hex')::uuid ORDER BY achievement_key",
        ).bind(character).fetch_all(&self.h.pool).await?;
        assert_eq!(
            achievement_requests,
            if complete { vec![ACHIEVEMENT] } else { vec![] }
        );
        let claims: Vec<String> = sqlx::query_scalar(
            "SELECT transition_key FROM game_quest_reward_sources
             WHERE character_id=encode($1,'hex')::uuid AND plan->>'quest'=$2 AND cardinality(grant_keys)>0
             ORDER BY transition_key",
        ).bind(character).bind(QUEST).fetch_all(&self.h.pool).await?;
        let reward_keys = [
            "oteryn:quest-reward/l4-nobleman-first",
            "oteryn:quest-reward/l4-nobleman-second",
        ];
        assert_eq!(claims, reward_keys[..grants.len()]);
        let fees: (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*),coalesce(sum(fee_gold_units),0)::bigint,
                    coalesce(sum(bank_debit_gold_units),0)::bigint FROM game_item_fee_burns
             WHERE character_id=encode($1,'hex')::uuid AND cause_kind=18",
        )
        .bind(character)
        .fetch_one(&self.h.pool)
        .await?;
        let paid = if grants.is_empty() {
            0
        } else {
            self.opening_balance - gold
        };
        assert_eq!(
            fees,
            (i64::try_from(grants.len())?, i64::try_from(paid)?, 0)
        );
        let carried: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity::bigint FROM game_item_container_entries e
             JOIN game_item_instances i USING (item_instance_id)
             WHERE e.character_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
        ).bind(character).fetch_all(&self.h.pool).await?;
        if gold == 0 {
            assert!(carried.is_empty(), "unexpected backpack items: {carried:?}");
        } else {
            assert_eq!(
                carried,
                [(
                    Coin::Crystal.production_key().to_owned(),
                    i64::try_from(gold / Coin::Crystal.worth())?,
                )]
            );
        }
        Ok(())
    }

    async fn reconnect(&mut self, deps: &Dependencies, previous_lease: u64) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(Duration::from_secs(120))
            .ok_or("owner clock")?;
        let old = *self.admitted;
        assert_eq!(
            self.owner.logout_session(old).await,
            LogoutReply::Result(LogoutResult::Accepted)
        );
        let session = super::full_world_support::relogin(self.h).await?;
        assert_ne!(session, old.game_session_id);
        let current = FreshAdmissionStore::from_root(self.h.root.clone())
            .current_session(session)
            .await?;
        assert_eq!(
            current.current_character_lease().generation(),
            previous_lease + 1
        );
        let fence = self
            .owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("successor fence")?;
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
        *self.admitted = AdmittedSession {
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
        admit_projections(self.owner, self.admitted, deps).await
    }
}

async fn admit_projections(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    deps: &Dependencies,
) -> TestResult {
    let session = admitted.game_session_id;
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    deps.initialize_player(
        owner,
        admitted.runtime_actor.ok_or("admitted actor")?,
        session,
    )
    .await;
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    Ok(())
}

async fn assert_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: TilePos,
) -> TestResult {
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position();
    assert_eq!(
        position,
        MovementLocalPosition {
            x: at.x.into(),
            y: at.y.into(),
            floor: -i16::from(at.floor)
        }
    );
    Ok(())
}
