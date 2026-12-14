use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::rust_lottery_fixtures::{bundle_action_room, exchange, exchange_with_visuals};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, IDLE_LIVENESS, UseCommand, serve_admitted,
};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory_with_equip_drop,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, decode_use_intent_target, encode_use_item_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, MessageType, decode_snapshot_chunk, encode_client_command,
};
use tokio::io::AsyncWriteExt;

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, GameSessionId, MovementLocalPosition, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_fence_of;
use oteryn_protocol_oteryn::presentation::{
    PresentationEvent, PresentationEventKind, PresentationSource,
};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[path = "client_e2e/w19c.rs"]
mod client_e2e;

const ROCKET: &str = "oteryn:item.tibia.i6576";
const VOODOO: &str = "oteryn:item.tibia.i3002";
const PRESENT: &str = "oteryn:item.tibia.i906";
const HAT: &str = "oteryn:item.tibia.i6578";
const TRUMPET: &str = "oteryn:item.tibia.i6572";

#[derive(Clone, Copy)]
enum Use {
    RocketClient,
    Rocket,
    GroundRocket(u64),
    RocketReconnect,
    PresentReconnect,
    EquippedHat,
    IllegalTarget,
    VoodooRoll(u64),
    InactiveHat,
    MissingTrumpet,
    Trumpet,
}

#[test]
fn f_w19c_carried_rocket_retires_in_postgres_and_burns_in_view_of_nearby_player() -> TestResult {
    run_case(
        Use::Rocket,
        "f_w19c_carried_rocket_retires_in_postgres_and_burns_in_view_of_nearby_player",
    )
}

#[test]
fn f_w19c_ground_rocket_draws_each_source_colour_once_without_burning_the_user() -> TestResult {
    run_cases(
        &[
            Use::GroundRocket(0),
            Use::GroundRocket(1),
            Use::GroundRocket(2),
        ],
        "f_w19c_ground_rocket_draws_each_source_colour_once_without_burning_the_user",
    )
}

#[test]
fn f_w19c_lost_rocket_reply_replays_after_resume_and_superseded_use_cannot_mutate() -> TestResult {
    run_case(
        Use::RocketReconnect,
        "f_w19c_lost_rocket_reply_replays_after_resume_and_superseded_use_cannot_mutate",
    )
}

#[test]
fn f_w19c_lost_explosive_present_reply_replays_without_another_grant_or_burst() -> TestResult {
    run_case(
        Use::PresentReconnect,
        "f_w19c_lost_explosive_present_reply_replays_without_another_grant_or_burst",
    )
}

#[test]
fn f_w19c_equipped_party_hat_emits_gift_wraps_without_spending_the_hat() -> TestResult {
    run_case(
        Use::EquippedHat,
        "f_w19c_equipped_party_hat_emits_gift_wraps_without_spending_the_hat",
    )
}

#[test]
fn f_w19c_voodoo_refuses_a_creature_target_without_emitting_a_cue() -> TestResult {
    run_case(
        Use::IllegalTarget,
        "f_w19c_voodoo_refuses_a_creature_target_without_emitting_a_cue",
    )
}

#[test]
fn f_w19c_voodoo_rolls_four_and_five_straddle_the_private_effect_cutoff() -> TestResult {
    run_cases(
        &[Use::VoodooRoll(4), Use::VoodooRoll(5)],
        "f_w19c_voodoo_rolls_four_and_five_straddle_the_private_effect_cutoff",
    )
}

#[test]
fn f_w19c_hat_in_backpack_refuses_without_emitting_a_cue() -> TestResult {
    run_case(
        Use::InactiveHat,
        "f_w19c_hat_in_backpack_refuses_without_emitting_a_cue",
    )
}

#[test]
fn f_w19c_absent_trumpet_refuses_definition_use_without_emitting_a_cue() -> TestResult {
    run_case(
        Use::MissingTrumpet,
        "f_w19c_absent_trumpet_refuses_definition_use_without_emitting_a_cue",
    )
}

#[test]
fn f_w19c_carried_trumpet_reverts_on_its_original_deadline_without_world_cue() -> TestResult {
    run_case(
        Use::Trumpet,
        "f_w19c_carried_trumpet_reverts_on_its_original_deadline_without_world_cue",
    )
}

fn run_case(case: Use, name: &'static str) -> TestResult {
    run_cases(&[case], name)
}

fn run_cases(cases: &[Use], name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let cases = cases.to_vec();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            for case in cases {
                scenario(case).map_err(|error| error.to_string())?;
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| "W19c dispatch thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn magic_cues(events: &[PresentationEvent]) -> Vec<(u32, ActorPosition, PresentationSource)> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            PresentationEventKind::MagicEffect {
                effect_id,
                position,
                source,
            } => Some((effect_id, position, source)),
            _ => None,
        })
        .collect()
}

fn scenario(case: Use) -> TestResult {
    run(async |admin| {
        reset();
        let harness = Harness::create_with_admission_seed(admin, "f_w19c", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("item reference")
        };
        let origin = MovementLocalPosition {
            x: 6,
            y: 0,
            floor: 7,
        };
        let bag = "oteryn:item.tibia.i2854";
        let oven = "oteryn:item.tibia.i2535";
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag)?.get() - 1),
            (oven, reference(oven)?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map_revision = crate::map::overlay::map_revision(&base);
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: map_revision.clone(),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key).ok()?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let bundle_room = bundle_action_room(pin.qualified_room(), &map, world, &cells)?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            bundle_room.frame_binding().digest(),
            bundle_room.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            3,
        )?;
        let session = deps.admitted.game_session_id;
        let observer_session = GameSessionId::decode(&id(67)).map_err(debug)?;
        let observer = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_pinned_test_position(deps.actor, origin)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    session,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(observer_session)
                .map_err(debug)?;
            let observer = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    observer,
                    MovementLocalPosition {
                        x: origin.x - 1,
                        ..origin
                    },
                )
                .map_err(debug)?;
            observer
        };
        let recovery = if matches!(case, Use::RocketReconnect | Use::PresentReconnect) {
            Some(RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let mut owner = deps.owner(&harness, &authority);
        if let Some(recovery) = recovery.as_ref() {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&bundle_room));
        deps.initialize(&owner).await;
        let current = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(session)
            .await?
            .0;
        let fence = item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

        let (seeded, wanted, expected) = match case {
            Use::Rocket | Use::RocketClient | Use::GroundRocket(_) | Use::RocketReconnect => {
                (ROCKET, ROCKET, UseDisposition::Committed)
            }
            Use::PresentReconnect => (PRESENT, PRESENT, UseDisposition::Committed),
            Use::EquippedHat => (HAT, HAT, UseDisposition::Committed),
            Use::IllegalTarget => (VOODOO, VOODOO, UseDisposition::TargetIllegal),
            Use::VoodooRoll(_) => (VOODOO, VOODOO, UseDisposition::Committed),
            Use::InactiveHat => (HAT, HAT, UseDisposition::NotPossible),
            Use::MissingTrumpet => (HAT, TRUMPET, UseDisposition::NothingToUse),
            Use::Trumpet => (TRUMPET, TRUMPET, UseDisposition::Committed),
        };
        if matches!(case, Use::RocketReconnect | Use::PresentReconnect) {
            seed_main_backpack(&harness, &[(seeded, 1), (seeded, 1)]).await?;
        } else {
            seed_main_backpack(&harness, &[(seeded, 1)]).await?;
        }
        if matches!(case, Use::EquippedHat) {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,1,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(71).as_slice()).bind(id(42).as_slice()).bind(id(79).as_slice())
                .execute(&mut *tx).await?;
            tx.commit().await?;
        }
        let roll_seed = match case {
            Use::VoodooRoll(roll) => Some((194, 100, roll)),
            Use::GroundRocket(roll) => Some((195, 3, roll)),
            _ => None,
        };
        let source = if let Some((domain, upper, roll)) = roll_seed {
            let source = (0..=u16::MAX)
                .find_map(|suffix| {
                    let mut candidate = id(71);
                    candidate[14..].copy_from_slice(&suffix.to_be_bytes());
                    (oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw(
                        *session.as_bytes(),
                        1,
                        candidate,
                        domain,
                        upper,
                    ) == Some(roll))
                    .then_some(candidate)
                })
                .ok_or("seeded novelty roll")?;
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for statement in [
                "UPDATE game_item_instances SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
                "UPDATE game_item_container_entries SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
            ] {
                let changed = sqlx::query(statement)
                    .bind(id(71).as_slice())
                    .bind(source.as_slice())
                    .execute(&mut *tx)
                    .await?;
                assert_eq!(changed.rows_affected(), 1);
            }
            tx.commit().await?;
            source
        } else {
            id(71)
        };
        if matches!(case, Use::GroundRocket(_)) {
            let location = {
                let runtime = owner.runtime.lock().await;
                crate::durability::item_loop_move::LoopGround::from_native_owner(
                    &bundle_room,
                    &runtime,
                    origin,
                    &map_revision,
                )
                .map_err(debug)?
            };
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(source.as_slice()).execute(&mut *tx).await?;
            let source_ref = [
                crate::durability::item_loop_move::ITEM_LOOP_DROP_REF_PREFIX,
                id(79).as_slice(),
            ]
            .concat();
            sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,$4,$5,$6,$7,$8,1)")
                .bind(source.as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(&location.spatial_position).bind(source_ref).bind(&location.map_revision)
                .bind(&location.content_revision).bind(&location.placement_context).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        let use_with = match case {
            Use::IllegalTarget => {
                // A current, nearby creature is a valid wire target but cannot receive
                // the player-only effect (Crystal voodoo_doll.lua:3-6).
                let mut runtime = owner.runtime.lock().await;
                let rat = runtime
                    .admit_pinned_monster_lab_creature(
                        MovementLocalPosition {
                            x: origin.x + 1,
                            ..origin
                        },
                        "oteryn:creature.rat",
                        20,
                    )
                    .map_err(debug)?;
                Some(EntityRef {
                    identity: rat.placement_identity(),
                    generation: rat.actor_local_generation(),
                })
            }
            Use::VoodooRoll(_) => {
                let runtime = owner.runtime.lock().await;
                let visible = runtime.visible_entities();
                let self_target = visible
                    .players
                    .iter()
                    .find(|player| player.actor == deps.actor)
                    .ok_or("self target")?;
                Some(EntityRef {
                    identity: deps.actor.placement_identity(),
                    generation: self_target.generation,
                })
            }
            _ => None,
        };
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        // TargetIllegal is a widened USE result under capability 22.
        let supported: &[u32] = if matches!(case, Use::IllegalTarget) {
            &[4, 6, 11, 12, 15, 18, 22, 350]
        } else {
            &[4, 6, 11, 12, 15, 18, 350]
        };
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), supported)
                .ok_or("USE and ITEM-EFFECTS capabilities")?;
        if matches!(case, Use::IllegalTarget) {
            assert!(admitted.continuity.selected_capabilities.contains(22));
        }
        if matches!(case, Use::RocketClient) {
            let result = client_e2e::exercise(&harness, &owner, admitted, reference(ROCKET)?).await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }
        let missing = matches!(case, Use::MissingTrumpet);
        let intent = UseIntent {
            target: if missing {
                UseTarget::ItemByDefinition(reference(wanted)?)
            } else {
                UseTarget::Item(NonZeroU64::MIN)
            },
            use_with,
            use_with_map_item: None,
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let expiry = if matches!(case, Use::Trumpet) {
            Some((reference("oteryn:item.tibia.i6573")?, reference(TRUMPET)?))
        } else {
            None
        };
        let before = {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .get(&runtime, deps.actor, session)
                .ok_or("vitals before USE")?
                .vitals()
        };
        let (cursor, _) = owner
            .observe_sounds(observer, observer_session, 0)
            .await
            .ok_or("observer before USE")?;
        let position = ActorPosition {
            x: origin.x,
            y: origin.y,
            floor: origin.floor,
        };
        if matches!(case, Use::RocketReconnect | Use::PresentReconnect) {
            let (lost, actual) =
                send_use_and_discard_reply(&owner, admitted, reference(wanted)?).await?;
            let (committed_cursor, effects) = owner
                .observe_sounds(observer, observer_session, cursor)
                .await
                .ok_or("observer after lost reply")?;
            let rocket = matches!(case, Use::RocketReconnect);
            // Crystal 201189f8 data/scripts/actions/items/fireworks_rocket.lua:7-15
            // and data/scripts/actions/items/explosive_present.lua:3-8.
            let observer_cues = if rocket { &[7, 16][..] } else { &[7][..] };
            assert_eq!(
                magic_cues(&effects),
                observer_cues
                    .iter()
                    .map(|&effect| (effect, position, PresentationSource::Others))
                    .collect::<Vec<_>>(),
            );
            let grants = || {
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key='oteryn:achievement/joke_s_on_you'",
                )
            };
            assert_eq!(grants().fetch_one(&harness.pool).await?, i64::from(!rocket));
            let committed = item_rows(&harness, wanted).await?;
            assert_eq!(
                committed
                    .iter()
                    .map(|(_, quantity, lifecycle)| (*quantity, *lifecycle))
                    .collect::<Vec<_>>(),
                [(0, 2), (1, 1)],
            );
            let remaining_source = committed[1].0.as_slice().try_into()?;
            owner.root.await_ready().await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded
            );
            let token = RecoverySource::token(81)?;
            owner.root.await_ready().await?;
            let resumed = resume_same_session(
                &owner,
                session,
                &token,
                81,
                admitted.continuity.selected_capabilities.as_slice(),
            )
            .await?;
            assert_eq!(
                resumed.continuity.connection_generation,
                lost.continuity.connection_generation + 1
            );
            let (_, replayed, _) = exchange(&owner, resumed, 1, &actual, None, None).await?;
            assert_eq!(replayed, UseDisposition::Committed);
            owner.root.await_ready().await?;
            let stale = owner
                .use_event_item(
                    deps.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: 2,
                        item_fence: Some(fence),
                    },
                    decode_use_intent_target(
                        admitted.continuity.selected_capabilities.as_slice(),
                        &actual,
                    )
                    .map_err(debug)?,
                    Some(ItemKey::Instance(remaining_source)),
                    true,
                )
                .await
                .map_err(debug)?;
            assert_eq!(
                stale.map(|reply| reply.disposition),
                Some(UseDisposition::Rejected)
            );
            assert_eq!(item_rows(&harness, wanted).await?, committed);
            assert_eq!(grants().fetch_one(&harness.pool).await?, i64::from(!rocket));
            let receipt_count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_consume_transform_records")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(receipt_count, 1);
            let progress: Vec<(String, i64)> = sqlx::query_as(
                "SELECT achievement_key,progress FROM game_character_achievement_progress WHERE achievement_key IN ('oteryn:achievement/fireworks_in_the_sky','oteryn:achievement/rocket_in_pocket') ORDER BY achievement_key",
            ).fetch_all(&harness.pool).await?;
            let expected_progress = if rocket {
                vec![
                    ("oteryn:achievement/fireworks_in_the_sky".to_owned(), 1),
                    ("oteryn:achievement/rocket_in_pocket".to_owned(), 1),
                ]
            } else {
                Vec::new()
            };
            assert_eq!(progress, expected_progress);
            let after = {
                let runtime = owner.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .get(&runtime, deps.actor, session)
                    .ok_or("vitals after recovery")?
                    .vitals()
            };
            assert_eq!(after.health, before.health - if rocket { 10 } else { 0 });
            let (_, effects) = owner
                .observe_sounds(observer, observer_session, committed_cursor)
                .await
                .ok_or("observer after replay")?;
            assert!(magic_cues(&effects).is_empty());
            drop(owner);
            drop(recovery);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let (_, result, _, wire) = exchange_with_visuals(
            &owner,
            admitted,
            1,
            &payload,
            if missing {
                None
            } else {
                Some(reference(wanted)?)
            },
            expiry,
        )
        .await?;
        assert_eq!(result, expected);
        let after = {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .get(&runtime, deps.actor, session)
                .ok_or("vitals after USE")?
                .vitals()
        };
        let (_, nearby) = owner
            .observe_sounds(observer, observer_session, cursor)
            .await
            .ok_or("nearby observer after USE")?;
        let quantity_and_lifecycle: (i64, i16) = sqlx::query_as(
            "SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(source.as_slice()).fetch_one(&harness.pool).await?;
        match case {
            Use::RocketClient => return Err("rocket client handled above".into()),
            Use::Rocket => {
                // Crystal 201189f8 data/scripts/actions/items/fireworks_rocket.lua:3-15.
                assert_eq!(quantity_and_lifecycle, (0, 2));
                assert_eq!(after.health, before.health - 10);
                assert_eq!(
                    magic_cues(&wire),
                    [
                        (7, position, PresentationSource::Own),
                        (16, position, PresentationSource::Own)
                    ]
                );
                assert_eq!(
                    magic_cues(&nearby),
                    [
                        (7, position, PresentationSource::Others),
                        (16, position, PresentationSource::Others)
                    ]
                );
            }
            Use::GroundRocket(roll) => {
                // Crystal 201189f8 data/scripts/actions/items/fireworks_rocket.lua:4-5,14-15
                // and src/utils/utils_definitions.hpp:62-86.
                let effect = [29, 30, 31][usize::try_from(roll)?];
                assert_eq!(quantity_and_lifecycle, (0, 2));
                assert_eq!(after, before);
                assert_eq!(
                    magic_cues(&wire),
                    [(effect, position, PresentationSource::Own)]
                );
                assert_eq!(
                    magic_cues(&nearby),
                    [(effect, position, PresentationSource::Others)]
                );
            }
            Use::EquippedHat => {
                // Crystal 201189f8 data/scripts/actions/items/party_hat.lua:3-12.
                assert_eq!(quantity_and_lifecycle, (1, 1));
                assert_eq!(after, before);
                assert_eq!(magic_cues(&wire), [(28, position, PresentationSource::Own)]);
                assert_eq!(
                    magic_cues(&nearby),
                    [(28, position, PresentationSource::Others)]
                );
            }
            Use::RocketReconnect | Use::PresentReconnect => {
                return Err("recovery case must complete at resume".into());
            }
            Use::Trumpet => {
                // Crystal 201189f8 data/scripts/actions/items/party_trumpet.lua:3-11
                // and data/items/items.xml:18237-18242.
                let deadline: (i64, i64) = sqlx::query_as(
                    "SELECT s.duration_millis,s.expires_at_unix_ms-r.occurred_at FROM game_spell_item_temporal_schedules s JOIN game_item_consume_transform_records r ON s.source_transaction_id=r.transaction_id",
                ).fetch_one(&harness.pool).await?;
                assert_eq!(deadline, (4000, 4000));
                let restored: (String, i64) = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_spell_item_temporal_schedules s JOIN game_item_instances i USING(item_instance_id) WHERE i.lifecycle=1",
                ).fetch_one(&harness.pool).await?;
                assert_eq!(restored, (TRUMPET.to_owned(), 1));
                let receipts: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_spell_item_temporal_receipts WHERE custody_kind=2",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(receipts, 1);
                assert!(magic_cues(&wire).is_empty());
                assert_eq!(after, before);
            }
            Use::VoodooRoll(roll) => {
                // Crystal 201189f8 data/scripts/actions/items/voodoo_doll.lua:3-22.
                assert_eq!(quantity_and_lifecycle, (1, 1));
                assert_eq!(after, before);
                assert!(magic_cues(&nearby).is_empty());
                let achievement: Option<String> = sqlx::query_scalar(
                    "SELECT effects->>'achievement' FROM game_item_consume_transform_records",
                )
                .fetch_one(&harness.pool)
                .await?;
                if roll == 4 {
                    assert_eq!(magic_cues(&wire), [(1, position, PresentationSource::Own)]);
                    assert_eq!(
                        achievement.as_deref(),
                        Some("oteryn:achievement/dark_voodoo_priest")
                    );
                } else {
                    assert_eq!(roll, 5);
                    assert!(magic_cues(&wire).is_empty());
                    assert_eq!(achievement, None);
                }
            }
            Use::IllegalTarget | Use::InactiveHat | Use::MissingTrumpet => {
                assert_eq!(quantity_and_lifecycle, (1, 1));
                assert_eq!(after, before);
                assert!(magic_cues(&wire).is_empty());
                assert!(magic_cues(&nearby).is_empty());
                let receipts: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_item_consume_transform_records")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(receipts, 0);
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn item_rows(harness: &Harness, key: &str) -> TestResult<Vec<(Vec<u8>, i64, i16)>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(item_instance_id),quantity,lifecycle FROM game_item_instances WHERE definition_production_key=$1 ORDER BY lifecycle DESC,item_instance_id",
    )
    .bind(key)
    .fetch_all(&harness.pool)
    .await?)
}

async fn send_use_and_discard_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: NonZeroU32,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = async {
        let mut handle = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(envelope.payload())?;
                    for domain in domains {
                        if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                            let inventory =
                                decode_character_inventory_with_equip_drop(domain.payload, true)
                                    .map_err(debug)?;
                            handle = handle.or(inventory
                                .entries
                                .iter()
                                .find(|item| item.item_definition_ref == definition)
                                .map(|item| item.handle));
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let payload = encode_use_item_intent(handle.ok_or("published USE source handle")?);
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: 1,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        client.shutdown().await?;
        // Keep the receive half open so the server can finish the commit and send its
        // reply, which this client never reads or acknowledges.
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let server_task = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err(format!("original USE connection ended with {end:?}").into());
        };
        Ok::<_, Box<dyn std::error::Error>>(lost)
    };
    let (lost, payload) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            result = async { tokio::try_join!(server_task, client_task) } => result,
            result = super::item_craft_fixtures::maintain_ready(owner) => {
                result?;
                Err("holder maintenance ended before item USE".into())
            }
        }
    })
    .await??;
    assert_eq!(lost.continuity.next_command_id, 2);
    Ok((lost, payload))
}
