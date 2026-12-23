use tokio::io::AsyncWriteExt;
use super::fixture::{Harness, debug, id, run};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::gameplay_transport::capabilities::SelectedCapabilities;

use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};

use oteryn_protocol_oteryn::CommandStatus;

use oteryn_protocol_oteryn::imbuement::*;

use oteryn_protocol_oteryn::item_view::*;

use std::num::NonZeroU32;

const SWORD: &str = "oteryn:item.tibia.i3264";

const SHRINE: &str = "oteryn:item.tibia.i25060";

const CRYSTAL: &str = "oteryn:item.tibia.i3043";

/// Strike tier 1 consumes 20 protective charms (Canary `imbuements.xml`).
const CHARM: &str = "oteryn:item.tibia.i11444";

const SABRE_TOOTH: &str = "oteryn:item.tibia.i10311";

const GOLD_INGOT: &str = "oteryn:item.tibia.i9058";

const ETCHER: &str = "oteryn:item.tibia.i51443";

#[path = "imbuement/catalogue.rs"]
mod catalogue;

#[path = "imbuement/elapsed.rs"]
pub(super) mod elapsed;

/// The test map holds the sword's bag at x 6, where the actor stands, and at x 7 either a
/// loose gold coin or an imbuing shrine.
pub(super) fn details_scenario() -> TestResult {
    scenario(false, None, true, false, false)
}

pub(super) fn lost_ack_scenario() -> TestResult {
    lost_ack_variant(ImbuementAction::Apply { slot: 1, imbuement: 0 })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImbuementFault {
    LostAck,
    Combined,
    PrewriteRead,
    ParkedWriterTargetRead,
}

pub(super) fn imbuement_prewrite_read_failure() -> TestResult {
    scenario_with_lost_ack_action(true, None, false, false,
        Some((ImbuementAction::Apply { slot: 1, imbuement: 0 }, ImbuementFault::PrewriteRead)))
}

pub(super) fn imbuement_parked_writer_target_read_failure() -> TestResult {
    scenario_with_lost_ack_action(true, None, false, false,
        Some((ImbuementAction::Apply { slot: 1, imbuement: 0 }, ImbuementFault::ParkedWriterTargetRead)))
}

pub(super) fn combined_imbuement_fault() -> TestResult {
    scenario_with_lost_ack_action(true, None, false, false,
        Some((ImbuementAction::Apply { slot: 1, imbuement: 0 }, ImbuementFault::Combined)))
}

pub(super) fn clear_lost_ack_scenario() -> TestResult {
    lost_ack_variant(ImbuementAction::Clear { slot: 0 })
}

pub(super) fn inscribe_lost_ack_scenario() -> TestResult {
    scenario_with_lost_ack_action(
        true,
        None,
        false,
        true,
        Some((ImbuementAction::Apply { slot: 0, imbuement: 0 }, ImbuementFault::LostAck)),
    )
}

pub(super) fn u7_targeted_use_lost_ack_scenario(source: &'static str) -> TestResult {
    scenario_with_targeted_use_lost_ack(source)
}

fn scenario_with_targeted_use_lost_ack(source: &'static str) -> TestResult {
    run(async move |admin| {
        // Reuse the production-shaped catalogue fixture; its setup is deliberately kept in one
        // place so the targeted USE proof has the same item fence, runtime and carried view as
        // the ordinary scroll catalogue coverage.
        let harness = Harness::create_with_admission_seed(admin, "u7_targeted_use", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
        let recovery = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(deps.admitted.world_id, None);
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let bag = "oteryn:item.tibia.i2854";
        let shrine = SHRINE;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (shrine, reference(shrine).ok_or("shrine")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos { x: 6, y: 0, floor: -7 },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                if key == SHRINE {
                    return Some(crate::map::facts::ItemDefinition {
                        reference: reference(key)?, solid: Some(true), blocks_projectile: true,
                        pickupable: false, door: false,
                    });
                }
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical else { return None; };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?, solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true), door: false,
                })
            },
        ).map_err(debug)?;
        let cells = map.movement_cells(deps.room.movement_cells()).map_err(debug)?;
        super::arena_match_fixtures::fixture::runtime_at(&mut deps, active, &pin, &map, MovementLocalPosition { x: 6, y: 0, floor: 7 })?;
        let mut owner = deps.owner(&harness, &authority);
        owner.evidence = &recovery.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone()).current_session_at(deps.admitted.game_session_id).await?.0;
        deps.runtime.lock().await.bind_attacker_lease(deps.actor, deps.admitted.game_session_id, current.current_character_lease()).map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(map.frame_binding_digest(deps.admitted.world_id).as_slice()).execute(&harness.pool).await?;
        super::item_look_fixtures::seed_main_backpack(&harness, &[(SWORD, 1), (source, 1)]).await?;
        seed_imbuement(&harness).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 12, 14, 15, 18, CAPABILITY_IMBUE_V1, CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1]).ok_or("capabilities")?;
        targeted_item_lost_ack(&harness, &owner, admitted, reference(SWORD).ok_or("sword")?, reference(source).ok_or("source")?, source).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

fn lost_ack_variant(action: ImbuementAction) -> TestResult {
    scenario_with_lost_ack_action(true, None, false, false, Some((action, ImbuementFault::LostAck)))
}

pub(super) fn scenario(
    shrine: bool,
    elapsed: Option<elapsed::Case>,
    details: bool,
    catalogue: bool,
    lost_ack: bool,
) -> TestResult {
    scenario_with_lost_ack_action(shrine, elapsed, details, catalogue, lost_ack.then_some((ImbuementAction::Apply { slot: 1, imbuement: 0 }, ImbuementFault::LostAck)))
}

/// Every direct shrine imbuement needs the Forgotten Knowledge tomes (IMBUE-FORGE0 §3).
pub(super) async fn seed_shrine_knowledge(pool: &sqlx::PgPool, character: &[u8]) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,1,greatest(character_revision,2) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(character)
        .bind("oteryn:quest-progress/quest/u11_02/forgotten_knowledge/tomes")
        .bind("oteryn:quest.forgotten_knowledge_quest")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub(super) fn world_object_use(shrine: bool, success_chance: bool) -> TestResult {
    scenario_with_world_object_use(shrine, None, false, false, None, Some(success_chance))
}

fn scenario_with_lost_ack_action(
    shrine: bool,
    elapsed: Option<elapsed::Case>,
    details: bool,
    catalogue: bool,
    lost_ack: Option<(ImbuementAction, ImbuementFault)>,
) -> TestResult {
    scenario_with_world_object_use(shrine, elapsed, details, catalogue, lost_ack, None)
}

fn scenario_with_world_object_use(
    shrine: bool,
    elapsed: Option<elapsed::Case>,
    details: bool,
    catalogue: bool,
    lost_ack: Option<(ImbuementAction, ImbuementFault)>,
    world_object_use: Option<bool>,
) -> TestResult {
    run(async move |admin| {
        let name = if details {
            "imbuement_details"
        } else if shrine {
            "imbuement_shrine"
        } else {
            "imbuement_wire"
        };
        let harness = Harness::create_with_admission_seed(admin, name, true, false).await?;
        let version: String = sqlx::query_scalar("SHOW server_version")
            .fetch_one(&harness.pool)
            .await?;
        eprintln!("IMBUEMENT_BASIC POSTGRES_STARTED version={version}");
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if lost_ack.is_some() {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let coin = "oteryn:item.tibia.i3031";
        let bag = "oteryn:item.tibia.i2854";
        let beside = match (shrine, world_object_use) {
            (true, Some(_)) => "oteryn:item.tibia.i25061",
            (true, None) => SHRINE,
            (false, _) => coin,
        };
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let sword_ref = reference(SWORD).ok_or("sword")?;
        let etcher_ref = reference(ETCHER).ok_or("etcher")?;
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (beside, reference(beside).ok_or("beside")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                // The shrine has no native item policy in the fixture content: it is placed
                // as fixed, solid scenery, as the served World places it.
                if shrine && key == beside {
                    return Some(crate::map::facts::ItemDefinition {
                        reference: reference(key)?,
                        solid: Some(true),
                        blocks_projectile: true,
                        pickupable: false,
                        door: false,
                    });
                }
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                let pickupable =
                    physical.pickupable == crate::content::ReferenceItemField::Known(true);
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (6, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        if catalogue {
            harness
                .root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
        }
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(harness.root.clone()),
            );
        let mut owner = deps.owner(&harness, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        if catalogue {
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), deps.admitted.game_session_id);
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        deps.runtime.lock().await.bind_attacker_lease(
            deps.actor, deps.admitted.game_session_id, current.current_character_lease(),
        ).map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        if catalogue && lost_ack.is_none() {
            super::item_look_fixtures::seed_main_backpack(
                &harness,
                &[
                    (SWORD, 1),
                    ("oteryn:item.tibia.i3079", 1),
                    ("oteryn:item.tibia.i51442", 1),
                ],
            )
            .await?;
        } else if catalogue {
            super::item_look_fixtures::seed_main_backpack(
                &harness,
                &[
                    (SWORD, 1),
                    ("oteryn:item.tibia.i51442", 1),
                    (CHARM, 25),
                    (SABRE_TOOTH, 25),
                    (CRYSTAL, 6),
                ],
            )
            .await?;
        } else if details {
            super::item_look_fixtures::seed_main_backpack(&harness, &[(SWORD, 1), (CRYSTAL, 1)]).await?;
        } else if elapsed.is_some() {
            super::item_look_fixtures::seed_main_backpack(
                &harness,
                &[(SWORD, 1), (GOLD_INGOT, 1), (GOLD_INGOT, 1)],
            )
            .await?;
        } else if shrine {
            super::item_look_fixtures::seed_main_backpack(
                &harness,
                &[(SWORD, 1), (CHARM, 25), (CRYSTAL, 3), (ETCHER, 1)],
            )
            .await?;
        } else {
            super::item_look_fixtures::seed_main_backpack(&harness, &[(SWORD, 1), (coin, 100)]).await?;
        }
        if !catalogue || lost_ack.is_some() {
            seed_imbuement(&harness).await?;
        }
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        let mut capabilities = vec![4, 6, 11, 12, 14, 15, 18, CAPABILITY_IMBUE_V1];
        if world_object_use == Some(true) {
            capabilities.push(CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1);
        }
        if catalogue {
            capabilities.push(CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1);
        }
        if elapsed.is_some() {
            capabilities.push(oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1);
        }
        if details {
            use oteryn_protocol_oteryn::imbuement_details::*;
            capabilities.extend([CAPABILITY_IMBUEMENT_DETAILS_V1, CAPABILITY_IMBUEMENT_AFFORDABILITY_V1]);
        }
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
                .ok_or("imbuement capability selectable")?;
        seed_shrine_knowledge(&harness.pool, &id(41)).await?;
        if let Some(success_chance) = world_object_use {
            let pos = crate::map::overlay::TilePos {
                x: 7,
                y: 0,
                floor: -7,
            };
            let key = crate::map::view::placement_key(pos, 1).ok_or("fixture placement")?;
            let mut placement = map.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let target = oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement,
                expected_revision: 0,
            };
            assert_world_object_use(&owner, admitted, sword_ref, &target, shrine, success_chance)
                .await?;
        } else if let Some((action, combined)) = lost_ack {
            let target = if catalogue {
                reference("oteryn:item.tibia.i51442").ok_or("blank scroll")?
            } else {
                sword_ref
            };
            imbuement_lost_ack(&harness, &owner, target, admitted, action, catalogue, combined).await?;
        } else if catalogue {
            catalogue::exercise(&harness, &owner, admitted, index).await?;
        } else if details {
            super::imbuement_details_fixtures::exercise(&harness, &owner, admitted).await?;
        } else if let Some(case) = elapsed {
            elapsed::exercise(&harness, &mut owner, sword_ref, admitted, deps.actor, case).await?;
        } else if shrine {
            at_the_shrine(&harness, &owner, sword_ref, etcher_ref, admitted).await?;
        } else {
            out_of_reach(&harness, &owner, sword_ref, admitted).await?;
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn assert_world_object_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    sword_ref: NonZeroU32,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    shrine: bool,
    success_chance: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object as use_wire;
    let (_, status, payload) = exchange_raw(
        owner,
        sword_ref,
        admitted,
        1,
        use_wire::COMMAND_TYPE_USE_INTENT,
        |_| use_wire::encode_use_intent(target).map_err(debug),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    if shrine {
        let expected = ImbuementReply {
            result: ImbuementResult::Ok,
            window: Some(ImbuementWindow {
                slot_count: 0,
                applied: Vec::new(),
                offers: Vec::new(),
                clear_gold: u32::try_from(oteryn_gameplay_items::imbuement::IMBUEMENT_CLEAR_GOLD)?,
            }),
        };
        let decoded = if success_chance {
            decode_imbuement_reply_with_success(&payload)
        } else {
            decode_imbuement_reply(&payload).map(|reply| (reply, Vec::new()))
        };
        assert_eq!(
            decoded,
            Ok((expected, Vec::new())),
            "world-object Use result: {:?}",
            use_wire::decode_use_result(&payload),
        );
    } else {
        assert_eq!(
            use_wire::decode_use_result(&payload),
            Ok(use_wire::UseDisposition::NothingToUse)
        );
    }
    eprintln!("POSTGRES_CASE_COMPLETED world-object Use shrine={shrine} success_chance={success_chance}");
    Ok(())
}

/// Without a shrine in reach the window still opens, but apply and clear are
/// `REQUIREMENT_NOT_MET` and nothing is written.
async fn out_of_reach(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    sword_ref: NonZeroU32,
    admitted: AdmittedSession,
) -> TestResult {
    let before = snapshot(harness).await?;
    let (mut next, status, reply) = exchange(
        owner,
        sword_ref,
        admitted,
        1,
        Some(ImbuementAction::Query),
        true,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let window = reply.and_then(|reply| reply.window).ok_or("window")?;
    assert_eq!(window.slot_count, 2);
    assert_eq!(window.applied.len(), 1);
    for (command, action) in [
        (
            2,
            ImbuementAction::Apply {
                slot: 1,
                imbuement: 0,
            },
        ),
        (3, ImbuementAction::Clear { slot: 0 }),
    ] {
        let (end, status, reply) =
            exchange(owner, sword_ref, next, command, Some(action), true).await?;
        assert_eq!(status, CommandStatus::Accepted, "command {command}");
        assert_eq!(
            reply.map(|reply| reply.result),
            Some(ImbuementResult::RequirementNotMet),
            "command {command}"
        );
        next = end;
    }
    // A handle that names no current item is NOT_ALLOWED.
    let (end, status, reply) = exchange(owner, sword_ref, next, 4, None, true).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        reply.map(|reply| reply.result),
        Some(ImbuementResult::NotAllowed)
    );
    next = end;
    // A malformed payload and a session without capability 68 are rejected.
    let (end, status, _) = exchange(owner, sword_ref, next, 5, None, false).await?;
    assert_eq!(status, CommandStatus::Rejected);
    let mut legacy = end;
    legacy.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 12, 14, 18])
            .ok_or("legacy selection")?;
    let (_, status, _) = exchange(
        owner,
        sword_ref,
        legacy,
        6,
        Some(ImbuementAction::Query),
        true,
    )
    .await?;
    assert_eq!(status, CommandStatus::Rejected);
    assert_eq!(snapshot(harness).await?, before);
    Ok(())
}

async fn imbuement_lost_ack(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    sword_ref: NonZeroU32,
    mut admitted: AdmittedSession,
    action: ImbuementAction,
    inscribe: bool,
    fault: ImbuementFault,
) -> TestResult {
    let combined = fault == ImbuementFault::Combined;
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::session_ingress::UseReceipt;
    use sha2::{Digest, Sha256};

    if fault == ImbuementFault::ParkedWriterTargetRead {
        use crate::gameplay_transport::{ROPE_HOLDER_REGISTRATIONS, RopeHolderRegistration, fixture_checkout, imbuement::IMBUEMENT_WRITE_CHECKOUT_BARRIER};
        use crate::gameplay_transport::store::{STORE_LOOKUP_PROBE, StoreLookupProbe};
        use tokio::sync::Notify;

        let barrier = std::sync::Arc::new((Notify::new(), Notify::new()));
        let (registrations, mut parked) = tokio::sync::mpsc::unbounded_channel();
        let teardown = std::sync::Arc::new(StoreLookupProbe::default());
        let command = IMBUEMENT_WRITE_CHECKOUT_BARRIER.scope(
            barrier.clone(),
            ROPE_HOLDER_REGISTRATIONS.scope(registrations,
                STORE_LOOKUP_PROBE.scope(
                    teardown.clone(), exchange(owner, sword_ref, admitted, 1, Some(action), true),
                ),
            ),
        );
        let contention = async {
            barrier.0.notified().await;
            let held = fixture_checkout(harness.root.checkout_semantic_pass())?;
            barrier.1.notify_one();
            let writer_parked = loop {
                tokio::select! {
                    () = teardown.actor_ended.notified() => break false,
                    registration = parked.recv() => match registration {
                        Some(RopeHolderRegistration::Command) => break true,
                        Some(RopeHolderRegistration::Inner) => {}
                        None => break false,
                    },
                }
            };
            if !writer_parked {
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                teardown.continue_teardown.notify_one();
                return Err("shrine Apply disconnected before its busy writer could park".into());
            }
            eprintln!("IMBUEMENT_PG valid Apply parked before its writer acquired a holder");
            sqlx::query("ALTER TABLE game_item_imbuements RENAME TO unreadable_imbuement_target")
                .execute(&harness.pool).await?;
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            teardown.continue_teardown.notify_one();
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (result, contention) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            tokio::join!(command, contention)
        }).await?;
        contention?;
        sqlx::query("ALTER TABLE unreadable_imbuement_target RENAME TO game_item_imbuements")
            .execute(&harness.pool).await?;
        let (next, status, _) = result?;
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(next.continuity.next_command_id, 2);
        assert!(owner.states.command_ingress.resumable(&next));
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_imbuement_records")
            .fetch_one(&harness.pool).await?, 0);
        return Ok(());
    }
    if fault == ImbuementFault::PrewriteRead {
        sqlx::query("ALTER TABLE game_item_imbuement_records RENAME TO unreadable_imbuement_records")
            .execute(&harness.pool).await?;
        let result = exchange(owner, sword_ref, admitted, 1, Some(action), true).await;
        sqlx::query("ALTER TABLE unreadable_imbuement_records RENAME TO game_item_imbuement_records")
            .execute(&harness.pool).await?;
        let (next, status, _) = result?;
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(next.continuity.next_command_id, 2);
        assert!(owner.states.command_ingress.resumable(&next));
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_imbuement_records").fetch_one(&harness.pool).await?, 0);
        return Ok(());
    }
    if combined {
        sqlx::raw_sql("CREATE FUNCTION reject_imbuement_commit() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN RAISE EXCEPTION 'test imbuement rollback' USING ERRCODE='25P04'; END $$;
            CREATE CONSTRAINT TRIGGER reject_imbuement_commit AFTER INSERT ON game_item_imbuement_records
                DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION reject_imbuement_commit()")
            .execute(&harness.pool).await?;
        let (next, status, _) = exchange(owner, sword_ref, admitted, 1, Some(action), true).await?;
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(next.continuity.next_command_id, 2);
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_imbuement_records").fetch_one(&harness.pool).await?, 0);
        sqlx::query("DROP TRIGGER reject_imbuement_commit ON game_item_imbuement_records")
            .execute(&harness.pool).await?;
        super::maintain_ready(owner.root).await?;
        admitted = next;
    }
    let ordinal = admitted.continuity.next_command_id;
    let last_sequence = admitted.continuity.server_sequence;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = async {
        let mut sword = None;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::SnapshotChunk {
                let (_, domains) =
                    oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory_with_equip_drop(domain.payload, true)
                                .map_err(debug)?;
                        sword = inventory
                            .entries
                            .iter()
                            .find(|entry| entry.item_definition_ref == sword_ref)
                            .map(|entry| entry.handle);
                    }
                }
            }
            if envelope.message_type() == crate::foundation::MessageType::SnapshotCommit {
                break;
            }
        }
        let payload = encode_imbuement_request(&ImbuementRequest {
            item: sword.ok_or("carried sword")?,
            action,
        })
        .map_err(debug)?;
        send(&mut client, ordinal, COMMAND_TYPE_IMBUEMENT, &payload).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        if combined {
            crate::gameplay_transport::command_write::with_lost_use_ack(serve).await
        } else {
            crate::gameplay_transport::imbuement::IMBUEMENT_LOST_ACK.scope((), serve).await
        }
    };
    let (end, payload) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        async { tokio::join!(serving, client_task) },
    )
    .await?;
    let payload = payload?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("lost imbuement acknowledgement ended with {end:?}").into());
    };
    let reference = CommandRef::new(lost.game_session_id, CommandId::new(ordinal).map_err(debug)?);
    let binding: [u8; 32] = Sha256::digest(&payload).into();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_item_imbuement_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric"
        )
        .bind(lost.game_session_id.as_bytes().as_slice())
        .bind(ordinal.to_string())
        .fetch_one(&harness.pool)
        .await?,
        1
    );
    let ingress = &owner.states.command_ingress;
    assert!(ingress.pending_reconciliation(reference));
    let (pending, original, receipt) = ingress
        .pending_use_receipt(lost.game_session_id, lost.item_fence)
        .flatten()
        .ok_or("imbuement receipt")?;
    assert_eq!(pending, reference);
    assert_eq!(original, payload);
    assert!(matches!(receipt, UseReceipt::Imbuement { binding: retained } if retained == binding));
    if combined {
        super::maintain_ready(owner.root).await?;
    }
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    if combined {
        sqlx::query("ALTER TABLE game_item_imbuement_records RENAME TO unreadable_imbuement_records")
            .execute(&harness.pool).await?;
        let unavailable = owner.recover_pending_use_receipt(&lost).await;
        sqlx::query("ALTER TABLE unreadable_imbuement_records RENAME TO game_item_imbuement_records")
            .execute(&harness.pool).await?;
        assert_eq!(unavailable, None);
        assert!(ingress.pending_reconciliation(reference));
    }
    let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        reference,
        COMMAND_TYPE_IMBUEMENT,
        &payload,
        last_sequence,
    )
    .await?;
    assert_eq!(resumed.continuity.next_command_id, ordinal + 1);
    assert!(!ingress.pending_reconciliation(reference));
    assert_eq!(decode_imbuement_reply(&replay).map_err(debug)?.result, ImbuementResult::Ok);
    match action {
        ImbuementAction::Apply { .. } => {
            if inscribe {
                assert_eq!(snapshot(harness).await?.0, [(0, 1, 1_000)]);
                assert_eq!(coin_value(harness).await?, 0);
            } else {
                assert_eq!(snapshot(harness).await?.0, [(0, 1, 1_000), (1, 1, 72_000_000)]);
                assert_eq!(coin_value(harness).await?, 22_500);
            }
            assert_eq!(charms(harness).await?, 5);
        }
        ImbuementAction::Clear { .. } => {
            assert_eq!(snapshot(harness).await?.0, []);
            assert_eq!(charms(harness).await?, 25);
            assert_eq!(coin_value(harness).await?, 15_000);
        }
        ImbuementAction::Query => return Err("lost-ack query cannot commit".into()),
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fee_burns")
            .fetch_one(&harness.pool)
            .await?,
        1
    );
    eprintln!("IMBUEMENT_LOST_ACK_OK");
    Ok(())
}

/// Beside a shrine: the item gates, one apply that consumes the charms and burns 7,500 gold,
/// its replay, a clear that burns 15,000 gold, and refusals that roll back.
async fn at_the_shrine(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    sword_ref: NonZeroU32,
    etcher_ref: NonZeroU32,
    admitted: AdmittedSession,
) -> TestResult {
    let mut next = admitted;
    let apply = |slot, imbuement| ImbuementAction::Apply { slot, imbuement };
    let initial = snapshot(harness).await?;
    assert_eq!(coin_value(harness).await?, 30_000);
    // The sword's offers run Critical Hit (family 1), Elemental Damage (2), Life Leech (11),
    // Mana Leech (12) and Skill Sword (20), three tiers each. The fixture row is Life Leech
    // in slot 0.
    step(
        owner,
        sword_ref,
        &mut next,
        1,
        apply(0, 0),
        ImbuementResult::SlotOccupied,
    )
    .await?;
    step(
        owner,
        sword_ref,
        &mut next,
        2,
        apply(1, 6),
        ImbuementResult::NotAllowed,
    )
    .await?;
    assert_eq!(snapshot(harness).await?, initial);
    // Strike tier 1 into slot 1.
    step(
        owner,
        sword_ref,
        &mut next,
        3,
        apply(1, 0),
        ImbuementResult::Ok,
    )
    .await?;
    let applied = snapshot(harness).await?;
    assert_eq!(
        applied.0,
        [(0, 1, 1_000), (1, 1, 72_000_000)],
        "one new Strike row"
    );
    assert_eq!(charms(harness).await?, 5);
    assert_eq!(coin_value(harness).await?, 22_500);
    let (key, revision): (String, String) = sqlx::query_as(
        "SELECT imbuement_key, imbuement_revision FROM game_item_imbuements WHERE slot=1",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(key, "oteryn:imbuement.strike");
    assert_eq!(
        revision,
        oteryn_gameplay_items::imbuement::IMBUEMENT_CATALOGUE_REVISION
    );
    // The session replays a retained command id without dispatching it again.
    for action in [apply(1, 0), ImbuementAction::Clear { slot: 1 }] {
        let (end, status, reply) = exchange(owner, sword_ref, next, 3, Some(action), true).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(reply.map(|reply| reply.result), Some(ImbuementResult::Ok));
        next = end;
    }
    // The durable record replays it beyond that window: the accepted request is OK again,
    // another request under its id is REVISION_CHANGED, and an unknown id is not replayed.
    let stored: Vec<u8> = sqlx::query_scalar(
        "SELECT request_binding FROM game_item_imbuement_records WHERE command_id = 3",
    )
    .fetch_one(&harness.pool)
    .await?;
    let binding: [u8; 32] = stored.try_into().map_err(|_| "binding")?;
    let session = next.game_session_id;
    for (command, binding, expected) in [
        (3, binding, Some(ImbuementResult::Ok)),
        (3, [0; 32], Some(ImbuementResult::RevisionChanged)),
        (99, binding, None),
    ] {
        let replayed = owner
            .root
            .read_imbuement_command(owner.character, session, command, binding)
            .await
            .map_err(debug)?;
        assert_eq!(replayed, expected, "command {command}");
    }
    assert_eq!(snapshot(harness).await?, applied);
    // Clear the fixture row in slot 0: 15,000 gold.
    step(
        owner,
        sword_ref,
        &mut next,
        4,
        ImbuementAction::Clear { slot: 0 },
        ImbuementResult::Ok,
    )
    .await?;
    assert_eq!(snapshot(harness).await?.0, [(1, 1, 72_000_000)]);
    assert_eq!(coin_value(harness).await?, 7_500);
    let cleared = snapshot(harness).await?;
    // Elemental Damage has no single recipe (declared difference); Vampirism tier 1 needs
    // materials the bag does not hold; tier 2 needs Premium; a second clear needs 15,000 of
    // the 7,500 gold left. Each rolls back.
    step(
        owner,
        sword_ref,
        &mut next,
        5,
        apply(0, 3),
        ImbuementResult::NotAllowed,
    )
    .await?;
    step(
        owner,
        sword_ref,
        &mut next,
        6,
        apply(0, 6),
        ImbuementResult::MaterialsMissing,
    )
    .await?;
    step(
        owner,
        sword_ref,
        &mut next,
        7,
        apply(0, 7),
        ImbuementResult::RequirementNotMet,
    )
    .await?;
    step(
        owner,
        sword_ref,
        &mut next,
        8,
        ImbuementAction::Clear { slot: 1 },
        ImbuementResult::InsufficientFunds,
    )
    .await?;
    assert_eq!(snapshot(harness).await?, cleared);
    assert_eq!(coin_value(harness).await?, 7_500);
    let (records, burns): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_imbuement_records), \
                (SELECT count(*) FROM game_item_fee_burns)",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!((records, burns), (2, 2));
    let cause_kinds: Vec<i16> = sqlx::query_scalar(
        "SELECT cause_kind FROM game_item_fee_burns ORDER BY transaction_id LIMIT 3",
    )
    .fetch_all(&harness.pool)
    .await?;
    assert_eq!(
        cause_kinds,
        [7, 7],
        "apply and clear both use Imbuement cause 7"
    );
    // The production USE-with router resolves both inventory handles. The receipt trigger
    // consumes the one etcher and clears every remaining row as one transaction.
    let session = next.game_session_id;
    let (_end, status, disposition) =
        exchange_item_use(owner, sword_ref, etcher_ref, next, 9).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        disposition,
        oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    );
    assert!(snapshot(harness).await?.0.is_empty());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_imbuement_item_records")
            .fetch_one(&harness.pool)
            .await?,
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
            .bind(ETCHER).fetch_one(&harness.pool).await?,
        0
    );
    // The durable receipt remains authoritative after source retirement.
    let binding: Vec<u8> = sqlx::query_scalar(
        "SELECT request_binding FROM game_item_imbuement_item_records WHERE command_id=9",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(
        owner
            .root
            .read_imbuement_item_command(
                owner.character,
                session,
                9,
                binding.try_into().map_err(|_| "binding")?
            )
            .await
            .map_err(debug)?,
        Some(ImbuementResult::Ok)
    );
    Ok(())
}

async fn targeted_item_lost_ack(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target_ref: NonZeroU32,
    source_ref: NonZeroU32,
    source_key: &str,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::session_ingress::UseReceipt;
    use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};

    let last_sequence = admitted.continuity.server_sequence;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = async {
        let (mut source, mut target) = (None, None);
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::SnapshotChunk {
                let (_, domains) = oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory = decode_character_inventory_with_equip_drop(domain.payload, true).map_err(debug)?;
                        source = inventory.entries.iter().find(|entry| entry.item_definition_ref == source_ref).map(|entry| entry.handle);
                        target = inventory.entries.iter().find(|entry| entry.item_definition_ref == target_ref).map(|entry| entry.handle);
                    }
                }
            }
            if envelope.message_type() == crate::foundation::MessageType::SnapshotCommit { break; }
        }
        let payload = oteryn_protocol_oteryn::world_object::encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(source.ok_or("source handle")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(target.ok_or("target handle")?)),
            use_with_position: None,
        }).map_err(debug)?;
        send(&mut client, 1, oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT, &payload).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let serving = crate::gameplay_transport::imbuement::IMBUEMENT_ITEM_LOST_ACK.scope(
        (),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    );
    let (end, payload) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(serving, client_task)
    }).await?;
    let payload = payload?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("targeted USE lost acknowledgement ended with {end:?}").into());
    };
    let reference = CommandRef::new(lost.game_session_id, CommandId::new(1).map_err(debug)?);
    let ingress = &owner.states.command_ingress;
    assert!(ingress.pending_reconciliation(reference));
    let (_, retained_wire, receipt) = ingress.pending_use_receipt(lost.game_session_id, lost.item_fence).flatten().ok_or("targeted USE receipt")?;
    assert_eq!(retained_wire, payload);
    assert!(matches!(receipt, UseReceipt::ImbuementItem { .. }));
    owner.root.await_ready().await?;
    assert_eq!(owner.lose_control_for_cause(lost, std::time::Duration::ZERO, None).await, crate::gameplay_transport::connection::ControlLossResult::Recorded);
    let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        reference,
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        &payload,
        last_sequence,
    ).await?;
    assert_eq!(resumed.continuity.next_command_id, 2);
    assert!(!ingress.pending_reconciliation(reference));
    assert_eq!(oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?, UseDisposition::Committed);
    let (receipts, remaining_source, applied): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_imbuement_item_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=1), \
                (SELECT count(*) FROM game_item_instances WHERE definition_production_key=$2 AND quantity > 0), \
                (SELECT count(*) FROM game_item_imbuements b JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$3)"
    ).bind(lost.game_session_id.as_bytes().as_slice()).bind(source_key).bind(SWORD).fetch_one(&harness.pool).await?;
    assert_eq!(receipts, 1, "one durable targeted USE receipt");
    assert_eq!(remaining_source, 0, "the one-shot source is consumed once");
    assert_eq!(
        applied,
        i64::from(source_key != ETCHER) * 2,
        "apply preserves the seeded slot and installs one more; etcher clears the seeded slot"
    );
    eprintln!("U7_TARGETED_USE_LOST_ACK_OK source={source_key}");
    Ok(())
}

async fn exchange_item_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    target_ref: NonZeroU32,
    source_ref: NonZeroU32,
    admitted: AdmittedSession,
    command_id: u64,
) -> TestResult<(
    AdmittedSession,
    CommandStatus,
    oteryn_protocol_oteryn::world_object::UseDisposition,
)> {
    use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseIntent, UseTarget};
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = async {
        let (mut source, mut target) = (None, None);
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::SnapshotChunk {
                let (_, domains) =
                    oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory_with_equip_drop(domain.payload, true)
                                .map_err(debug)?;
                        source = inventory
                            .entries
                            .iter()
                            .find(|e| e.item_definition_ref == source_ref)
                            .map(|e| e.handle);
                        target = inventory
                            .entries
                            .iter()
                            .find(|e| e.item_definition_ref == target_ref)
                            .map(|e| e.handle);
                    }
                }
            }
            if envelope.message_type() == crate::foundation::MessageType::SnapshotCommit {
                break;
            }
        }
        let payload = oteryn_protocol_oteryn::world_object::encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(source.ok_or("source")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(target.ok_or("target")?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        send(
            &mut client,
            command_id,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
            &payload,
        )
        .await?;
        client.shutdown().await?;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                if result.command_id == command_id {
                    let use_result =
                        oteryn_protocol_oteryn::world_object::decode_use_result(result.payload)
                            .map_err(debug)?;
                    return Ok::<_, Box<dyn std::error::Error>>((result.status, use_result));
                }
            }
        }
    };
    use std::future::Future;
    use std::task::Poll;
    let mut serving = std::pin::pin!(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS));
    let mut client_task = std::pin::pin!(client_task);
    let (mut end, mut result) = (None, None);
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        std::future::poll_fn(|cx| {
            if end.is_none()
                && let Poll::Ready(value) = serving.as_mut().poll(cx)
            {
                end = Some(value);
            }
            if result.is_none()
                && let Poll::Ready(value) = client_task.as_mut().poll(cx)
            {
                result = Some(value);
            }
            if end.is_some() && result.is_some() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        }),
    )
    .await?;
    let end = end.ok_or("server did not finish")?;
    let result = result.ok_or("client did not finish")?;
    let ConnectionEnd::AdmittedThenDisconnected(admitted) = end else {
        return Err("server ended before admission".into());
    };
    let (status, disposition) = result?;
    Ok((admitted, status, disposition))
}

/// One accepted command and its result, on the session the previous command left.
async fn step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    sword_ref: NonZeroU32,
    next: &mut AdmittedSession,
    command: u64,
    action: ImbuementAction,
    expected: ImbuementResult,
) -> TestResult {
    let (end, status, reply) = exchange(owner, sword_ref, *next, command, Some(action), true)
        .await
        .map_err(|error| format!("imbuement command {command}: {error}"))?;
    assert_eq!(status, CommandStatus::Accepted, "command {command}");
    assert_eq!(
        reply.map(|reply| reply.result),
        Some(expected),
        "command {command}"
    );
    *next = end;
    Ok(())
}

/// The gold value of the live coins.
async fn coin_value(harness: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity * CASE definition_production_key \
            WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100 \
            WHEN 'oteryn:item.tibia.i3043' THEN 10000 END), 0)::bigint \
         FROM game_item_instances WHERE lifecycle = 1 AND definition_production_key IN \
            ('oteryn:item.tibia.i3031', 'oteryn:item.tibia.i3035', 'oteryn:item.tibia.i3043')",
    )
    .fetch_one(&harness.pool)
    .await?)
}

async fn charms(harness: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity), 0)::bigint FROM game_item_instances \
          WHERE lifecycle = 1 AND definition_production_key = $1",
    )
    .bind(CHARM)
    .fetch_one(&harness.pool)
    .await?)
}

/// Imbuement rows, item quantities and lifecycles: no command may change any of them.
async fn snapshot(harness: &Harness) -> TestResult<(Vec<(i16, i16, i64)>, Vec<(i64, i16)>)> {
    let imbuements = sqlx::query_as(
        "SELECT slot, tier, remaining_ms FROM game_item_imbuements ORDER BY item_instance_id, slot",
    )
    .fetch_all(&harness.pool)
    .await?;
    let items = sqlx::query_as(
        "SELECT quantity, lifecycle FROM game_item_instances ORDER BY item_instance_id",
    )
    .fetch_all(&harness.pool)
    .await?;
    Ok((imbuements, items))
}

/// Only fixture construction bypasses triggers, as in `seed_main_backpack`: one stored
/// imbuement on the sword (entry id 71) in slot 0.
async fn seed_imbuement(harness: &Harness) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,10,'oteryn:imbuement.fixture','r1',1,1000,game_character_uuid_v7(),game_character_uuid_v7())")
        .bind(id(71).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    sword_ref: NonZeroU32,
    admitted: AdmittedSession,
    command_id: u64,
    action: Option<ImbuementAction>,
    well_formed: bool,
) -> TestResult<(AdmittedSession, CommandStatus, Option<ImbuementReply>)> {
    let (admitted, status, bytes) = exchange_raw(owner, sword_ref, admitted, command_id,
        COMMAND_TYPE_IMBUEMENT, |sword| {
            if !well_formed {
                return Ok(vec![8, 4, 16, 1]);
            }
            let item = match action {
                Some(_) => sword.ok_or("carried sword")?,
                None => ItemHandle::new(u64::MAX).ok_or("handle")?,
            };
            encode_imbuement_request(&ImbuementRequest {
                item,
                action: action.unwrap_or(ImbuementAction::Query),
            }).map_err(|error| format!("{error:?}").into())
        }
    ).await?;
    let reply = matches!(status, CommandStatus::Accepted | CommandStatus::DuplicateReplay)
        .then(|| decode_imbuement_reply(&bytes))
        .transpose().map_err(debug)?;
    Ok((admitted, status, reply))
}

pub(super) async fn exchange_raw(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    sword_ref: NonZeroU32,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    encode_payload: impl FnOnce(Option<ItemHandle>) -> TestResult<Vec<u8>>,
) -> TestResult<(AdmittedSession, CommandStatus, Vec<u8>)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = async {
        let mut sword = None;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::SnapshotChunk {
                let (_, domains) =
                    oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory_with_equip_drop(domain.payload, true)
                                .map_err(debug)?;
                        sword = inventory
                            .entries
                            .iter()
                            .find(|entry| entry.item_definition_ref == sword_ref)
                            .map(|entry| entry.handle);
                    }
                }
            }
            if envelope.message_type() == crate::foundation::MessageType::SnapshotCommit {
                break;
            }
        }
        let payload = encode_payload(sword)?;
        send(&mut client, command_id, command_type, &payload).await?;
        let wait_for_writer_retry = crate::gameplay_transport::imbuement::IMBUEMENT_WRITE_CHECKOUT_BARRIER
            .try_with(|_| ()).is_ok();
        if !wait_for_writer_retry {
            client.shutdown().await?;
        }
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                if result.command_id == command_id {
                    if wait_for_writer_retry {
                        client.shutdown().await?;
                    }
                    return Ok::<_, Box<dyn std::error::Error>>((result.status, result.payload.to_vec()));
                }
            }
        }
    };
    use std::future::Future;
    use std::task::Poll;
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let mut serving = std::pin::pin!(serving);
    let mut client_task = std::pin::pin!(client_task);
    let mut end = None;
    let mut result = None;
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        std::future::poll_fn(|context| {
            if end.is_none()
                && let Poll::Ready(value) = serving.as_mut().poll(context)
            {
                end = Some(value);
            }
            if result.is_none()
                && let Poll::Ready(value) = client_task.as_mut().poll(context)
            {
                result = Some(value);
            }
            if end.is_some() && result.is_some() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        }),
    )
    .await?;
    let end = end.ok_or("server did not finish")?;
    let ConnectionEnd::AdmittedThenDisconnected(admitted) = end else {
        return Err(format!("server ended before admission: {end:?}").into());
    };
    let (status, reply) = result.ok_or("client did not finish")??;
    Ok((admitted, status, reply))
}

async fn send(
    client: &mut tokio::io::DuplexStream,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let frame = oteryn_protocol_oteryn::encode_client_command(
        1,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}
