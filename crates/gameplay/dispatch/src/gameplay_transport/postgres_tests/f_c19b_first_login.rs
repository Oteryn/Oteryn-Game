use super::fixture::{Harness, debug, fence};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::tutorial_vitals_fixture::publish_native_activation;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, convert_vocation,
};
use crate::foundation::{AuthenticatedTransportRefV1, ChannelContentPin};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemEntry};

#[path = "client_e2e/c19a.rs"]
mod c19a;
#[path = "client_e2e/c19b.rs"]
mod c19b;

#[derive(Clone, Copy)]
enum ClientStarter {
    Backpack,
    VocationKit,
}

type StarterRow = (String, i64, i16);
type ExpectedKit = &'static [(u32, i64, i16)];

// Crystal 201189f8 data/scripts/creaturescripts/player/send_first_items.lua:2-101,112-126.
// Slot numbers are the Oteryn equipment ABI. Zero means a loose item in the backpack.
const KITS: &[(&str, ExpectedKit)] = &[
    ("none", &[(3003, 1, 0), (3457, 1, 0)]),
    (
        "sorcerer",
        &[
            (3059, 1, 6),
            (3074, 1, 5),
            (7991, 1, 2),
            (7992, 1, 1),
            (3362, 1, 3),
            (3552, 1, 4),
            (3572, 1, 7),
            (3003, 1, 0),
            (5710, 1, 0),
            (268, 10, 0),
        ],
    ),
    (
        "druid",
        &[
            (3059, 1, 6),
            (3066, 1, 5),
            (7991, 1, 2),
            (7992, 1, 1),
            (3362, 1, 3),
            (3552, 1, 4),
            (3572, 1, 7),
            (3003, 1, 0),
            (5710, 1, 0),
            (268, 10, 0),
        ],
    ),
    (
        "paladin",
        &[
            (3425, 1, 6),
            (3277, 1, 5),
            (3571, 1, 2),
            (8095, 1, 3),
            (3552, 1, 4),
            (3572, 1, 7),
            (3374, 1, 1),
            (3003, 1, 0),
            (5710, 1, 0),
            (266, 10, 0),
            (3350, 1, 0),
            (3447, 50, 0),
        ],
    ),
    (
        "knight",
        &[
            (3425, 1, 6),
            (7773, 1, 5),
            (3359, 1, 2),
            (3354, 1, 1),
            (3372, 1, 3),
            (3552, 1, 4),
            (3572, 1, 7),
            (7774, 1, 0),
            (3327, 1, 0),
            (3003, 1, 0),
            (5710, 1, 0),
            (266, 10, 0),
        ],
    ),
    // Current Tibia awards the Jo Staff with a Plain Monk Robe and Harmony Amulet in Blue Valley.
    // https://www.tibiawiki.com.br/wiki/The_Way_of_the_Monk_Quest#Chegando_em_Blue_Valley
    (
        "monk",
        &[
            (50171, 1, 5),
            (3359, 1, 2),
            (3354, 1, 1),
            (3372, 1, 3),
            (3552, 1, 4),
            (3572, 1, 7),
            (3425, 1, 0),
            (3003, 1, 0),
            (5710, 1, 0),
            (266, 10, 0),
        ],
    ),
];

#[test]
fn first_login_vocation_inventory_reply_matches_durable_crystal_kit() -> TestResult {
    check_inventory(None)
}

fn check_inventory(client: Option<ClientStarter>) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        let world = fence(1)?.runtime_scope.world_id();
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let formula = native.training_formula().ok_or("training formula")?;
        let index = native.item_index().ok_or("pinned item index")?;
        for &(vocation, expected) in KITS {
            let selected = match client {
                Some(ClientStarter::Backpack) => vocation == "none",
                Some(ClientStarter::VocationKit) => vocation == "paladin",
                None => true,
            };
            if !selected {
                continue;
            }
            let h = Harness::create_with_admission_seed(
                admin.clone(),
                &format!("c19b_{vocation}"),
                vocation != "none",
                false,
            )
            .await?;
            h.run_clean(async |h| {
            let request = prepare_current_session(h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            publish_native_activation(h, &pin).await?;
            if vocation != "none" {
                set_vocation(h, &authority, formula, vocation).await?;
            }

            let deps = dependencies(world, &pin)?;
            let mut owner = deps.owner(h, &authority);
            owner.active_generation = Some(active);
            let (outcome, item_fence, _) = Box::pin(owner.initialize_first_entry(
                &request,
                deps.admitted.game_session_id,
                AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
                deps.actor,
            ))
            .await;
            assert!(
                matches!(
                    outcome,
                    FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                ),
                "{vocation}: {outcome:?}"
            );
            let mut admitted = deps.admitted;
            admitted.first_entry = outcome;
            admitted.item_fence = Some(item_fence.ok_or("first-entry item fence")?);
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12])
                    .ok_or("starter inventory capabilities")?;
            owner.states.command_ingress.admit(admitted.game_session_id);

            let expected: Vec<StarterRow> = expected
                .iter()
                .map(|&(id, count, slot)| (format!("oteryn:item.tibia.i{id}"), count, slot))
                .collect();
            let grant_order: Vec<StarterRow> = sqlx::query_as(
                "SELECT entry->>'key', (entry->>'quantity')::bigint, (entry->>'slot')::smallint
                 FROM game_character_starter_grants, jsonb_array_elements(loadout)
                 WITH ORDINALITY AS items(entry, ordinal) ORDER BY ordinal",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(grant_order, expected, "{vocation} grant order");

            let mut expected_equipped: Vec<_> =
                expected.iter().filter(|row| row.2 != 0).cloned().collect();
            expected_equipped.sort_by_key(|row| row.2);
            let equipped: Vec<StarterRow> = sqlx::query_as(
                "SELECT i.definition_production_key, i.quantity, e.slot
                 FROM game_character_equipment_slots e JOIN game_item_instances i USING(item_instance_id)
                 ORDER BY e.slot",
            ).fetch_all(&h.pool).await?;
            assert_eq!(equipped, expected_equipped, "{vocation} durable equipment");
            let mut expected_backpack = vec![("oteryn:item.tibia.i2854".into(), 1, 0)];
            // Inventory shows newest placements first. The receipt above checks grant order.
            expected_backpack.extend(expected.iter().rev().filter(|row| row.2 == 0).cloned());
            let backpack: Vec<StarterRow> = sqlx::query_as(
                "SELECT i.definition_production_key, i.quantity, 0::smallint
                 FROM game_item_instances i JOIN (
                     SELECT item_instance_id, 0::bigint AS ordinal FROM game_item_container_slots
                     UNION ALL
                     SELECT item_instance_id, placement_ordinal FROM game_item_container_entries
                 ) c USING(item_instance_id) ORDER BY (c.ordinal = 0) DESC, c.ordinal DESC",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(backpack, expected_backpack, "{vocation} durable backpack");

            if let Some(client) = client {
                let reference = |key: &str| index.definition_ref("Item", key, "definition-r1").ok_or("starter definition");
                match client {
                    ClientStarter::Backpack => {
                        c19a::exercise(&owner, admitted, reference("oteryn:item.tibia.i2854")?).await?;
                    }
                    ClientStarter::VocationKit => {
                        let project = |row: &StarterRow| -> TestResult<_> {
                            Ok((reference(row.0.as_str())?, u32::try_from(row.1)?, row.2))
                        };
                        c19b::exercise(
                            &owner, admitted,
                            backpack.iter().map(project).collect::<TestResult<Vec<_>>>()?,
                            equipped.iter().map(project).collect::<TestResult<Vec<_>>>()?,
                        ).await?;
                    }
                }
                return Ok(());
            }

            Box::pin(super::source_boss_handoff_fixtures::with_step_peer(
                &owner,
                admitted,
                async |client| {
                    use oteryn_protocol_oteryn::item_view::{
                        SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1, STATE_DOMAIN_CHARACTER_INVENTORY,
                        decode_character_inventory_with_equip_drop,
                    };
                    let captured = client
                        .admission_snapshot(STATE_DOMAIN_CHARACTER_INVENTORY)
                        .ok_or("captured inventory payload")?;
                    assert_eq!(captured.snapshot_type, SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1);
                    let inventory = client.inventory().ok_or("client inventory snapshot")?;
                    assert_eq!(
                        decode_character_inventory_with_equip_drop(&captured.payload, true)
                            .map_err(debug)?,
                        *inventory,
                        "{vocation} captured inventory",
                    );
                    let mut panel = oteryn_client_ui::inventory::InventoryPanel::default();
                    panel.apply(Some(inventory.clone()));
                    let resolve = |item: ItemEntry, slot| -> TestResult<StarterRow> {
                        let (key, _) = index
                            .definition_at(item.item_definition_ref)
                            .ok_or("reply definition")?;
                        Ok((key.to_owned(), i64::from(item.count.get()), slot))
                    };
                    let backpack_reply = panel
                        .rows()
                        .into_iter()
                        .map(|item| resolve(item, 0))
                        .collect::<TestResult<Vec<_>>>()?;
                    assert_eq!(backpack_reply, backpack, "{vocation} backpack reply");
                    let mut equipment_reply = inventory
                        .equipment
                        .iter()
                        .map(|entry| {
                            let slot = match entry.slot {
                                EquipmentSlot::Head => 1,
                                EquipmentSlot::Armor => 2,
                                EquipmentSlot::Legs => 3,
                                EquipmentSlot::Feet => 4,
                                EquipmentSlot::RightHand => 5,
                                EquipmentSlot::LeftHand => 6,
                                EquipmentSlot::Necklace => 7,
                                _ => return Err("unexpected starter equipment slot".into()),
                            };
                            resolve(entry.item, slot)
                        })
                        .collect::<TestResult<Vec<_>>>()?;
                    equipment_reply.sort_by_key(|row| row.2);
                    assert_eq!(equipment_reply, equipped, "{vocation} equipment reply");
                    Ok(())
                },
            ))
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            Ok(())
            }).await?;
        }
        Ok(())
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED first_login_vocation_inventory_reply_matches_durable_crystal_kit"
    );
    Ok(())
}

async fn set_vocation(
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    formula: &dyn crate::durability::character_build::BuildFormula,
    vocation: &str,
) -> TestResult {
    let mut current = fence(1)?;
    current.character_lease_generation = 2;
    let before = h
        .root
        .read_character_build_state(authority, current.character_id)
        .await
        .map_err(debug)?;
    let after = convert_vocation(formula, &before, vocation).map_err(debug)?;
    h.root
        .commit_character_build(
            authority,
            &h.node,
            current,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(super::fixture::id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    Ok(())
}

fn dependencies(
    world: crate::foundation::WorldId,
    pin: &crate::content::NativeEntryContentPin,
) -> TestResult<Dependencies> {
    let room = pin.qualified_room().clone();
    let start = room.entry_start();
    Dependencies::with_content(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        ),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )
}

#[derive(Clone, Copy)]
enum AdmissionCase {
    MissingDefinition,
    RejectedGrant,
    MissingInterpretation,
    Promoted,
}

#[test]
fn first_login_refuses_missing_pinned_vocation_item() -> TestResult {
    check_admission(
        AdmissionCase::MissingDefinition,
        "first_login_refuses_missing_pinned_vocation_item",
    )
}

#[test]
fn first_login_refuses_rejected_durable_starter_grant() -> TestResult {
    check_admission(
        AdmissionCase::RejectedGrant,
        "first_login_refuses_rejected_durable_starter_grant",
    )
}

#[test]
fn first_login_refuses_stale_authority_without_root_interpretation() -> TestResult {
    check_admission(
        AdmissionCase::MissingInterpretation,
        "first_login_refuses_stale_authority_without_root_interpretation",
    )
}

#[test]
fn first_login_grants_no_legacy_kit_to_promoted_vocation() -> TestResult {
    check_admission(
        AdmissionCase::Promoted,
        "first_login_grants_no_legacy_kit_to_promoted_vocation",
    )
}

fn check_admission(case: AdmissionCase, name: &'static str) -> TestResult {
    check_admission_with_client(case, name, false)
}

fn check_admission_with_client(case: AdmissionCase, name: &'static str, client: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        use super::death_ml_loss_composed_fixtures::production_input_with_source;
        use sha2::Digest;
        let world = fence(1)?.runtime_scope.world_id();
        let mut input = production_input_with_source("content-1", None)?;
        let missing = "oteryn:item.tibia.i50171";
        if matches!(case, AdmissionCase::MissingDefinition) {
            let item_keys = input.item_keys.as_mut().ok_or("pinned item keys")?;
            let mut json: serde_json::Value = serde_json::from_slice(&item_keys.bytes)?;
            let entries = json["records"].as_array_mut().ok_or("item key records")?;
            let before = entries.len();
            entries.retain(|entry| entry[0] != missing);
            assert_eq!(entries.len(), before - 1);
            item_keys.bytes = serde_json::to_vec(&json)?;
            item_keys.sha256 = sha2::Sha256::digest(&item_keys.bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
        }
        let (controller, pin) =
            crate::content::native_gameplay::test_support::try_activate_input(world, &input)
                .map_err(debug)?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let formula = native.training_formula().ok_or("training formula")?;
        let h = Harness::create_with_admission_seed(admin, "c19b_admission", true, false).await?;
        h.run_clean(async |h| {
        let request = prepare_current_session(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        publish_native_activation(h, &pin).await?;
        set_vocation(
            h,
            &authority,
            formula,
            match case {
                AdmissionCase::MissingDefinition => "monk",
                AdmissionCase::Promoted => "elite_knight",
                _ => "knight",
            },
        )
        .await?;
        match case {
            AdmissionCase::MissingDefinition => {
                assert!(
                    native
                        .item_index()
                        .ok_or("item index")?
                        .revision(missing)
                        .is_none()
                );
            }
            AdmissionCase::RejectedGrant => {
                // The first-entry equipment setup can succeed. Only the starter receipt fails.
                sqlx::query("ALTER TABLE game_character_starter_grants ADD CHECK (false)")
                    .execute(&h.pool)
                    .await?;
            }
            AdmissionCase::MissingInterpretation => {
                sqlx::query("SELECT game_character_configure_interpretation('profile-other','ruleset-1','content-1','starter-1')")
                    .execute(&h.pool).await?;
                assert!(
                    h.root
                        .read_character_root_interpretation(&authority, fence(1)?.character_id)
                        .await
                        .map_err(debug)?
                        .is_none()
                );
            }
            AdmissionCase::Promoted => {}
        }
        let deps = dependencies(world, &pin)?;
        let mut owner = deps.owner(h, &authority);
        owner.active_generation = Some(active);
        let (outcome, item_fence, _) = Box::pin(owner.initialize_first_entry(
            &request,
            deps.admitted.game_session_id,
            AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
            deps.actor,
        ))
        .await;
        match case {
            // Crystal 201189f8 data/scripts/creaturescripts/player/send_first_items.lua:107-109.
            AdmissionCase::Promoted => {
                assert!(
                    matches!(
                        outcome,
                        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                    ),
                    "{outcome:?}"
                );
                assert!(item_fence.is_some());
            }
            AdmissionCase::MissingInterpretation => {
                assert_eq!(outcome, FirstEntryOutcome::RefusedStaleAuthority);
                assert!(item_fence.is_none());
            }
            AdmissionCase::MissingDefinition | AdmissionCase::RejectedGrant => {
                assert_eq!(outcome, FirstEntryOutcome::RefusedUnavailable);
                assert!(item_fence.is_none());
            }
        }
        if client {
            super::client_e2e_runtime::refused_join(
                &owner,
                super::AdmittedSession {
                    first_entry: outcome,
                    item_fence,
                    ..deps.admitted
                },
            ).await?;
        }
        let counts: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_character_starter_grants),
                    (SELECT count(*) FROM game_item_instances)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(counts, (0, 0), "no starter receipt or item may survive");
        drop(owner);
        drop(authority);
        drop(seal);
        Ok(())
        }).await
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

#[test]
fn reconnect_after_backpack_commit_completes_profession_kit_once() -> TestResult {
    check_newhaven_recovery(
        true,
        "reconnect_after_backpack_commit_completes_profession_kit_once",
    )
}

#[test]
fn stale_controller_cannot_replay_starter_grant_after_lost_reply_and_resume() -> TestResult {
    check_newhaven_recovery(
        false,
        "stale_controller_cannot_replay_starter_grant_after_lost_reply_and_resume",
    )
}

async fn minted_items(pool: &sqlx::PgPool) -> TestResult<Vec<(String, String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT item_instance_id::text, definition_production_key, quantity
         FROM game_item_instances ORDER BY item_instance_id LIMIT 100",
    )
    .fetch_all(pool)
    .await?)
}

fn check_newhaven_recovery(interrupt: bool, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        use super::house_transfer_fixtures::{
            RecoverySource, prepare_owned_session_request, resume_same_session,
        };
        use crate::durability::starter_grant::NewhavenStarterOutcome;
        let world = fence(1)?.runtime_scope.world_id();
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("active generation")?;
        let formula = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .ok_or("training formula")?;
        let h = Harness::create_newhaven(admin, "c19b_recovery").await?;
        h.run_clean(async |h| {
        // The full recovered entry also initializes Prey against the World save epoch.
        super::daily_reward_fixtures::epoch(h, 1).await?;
        let recovery = RecoverySource::start(h).await?;
        let request = prepare_owned_session_request(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        publish_native_activation(h, &pin).await?;
        let deps = dependencies(world, &pin)?;
        let reservation = if interrupt {
            // Keep the actual committed actor reservation for the unpublished-join record.
            let mut runtime = deps.runtime.lock().await;
            let mut entry_runtime = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
                world,
                deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&super::fixture::id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                2,
                runtime.content_pin().clone(),
            )
            .map_err(debug)?;
            let reservation = entry_runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            assert_eq!(
                entry_runtime
                    .commit_fresh_session(reservation)
                    .map_err(debug)?,
                deps.actor
            );
            *runtime = entry_runtime;
            Some(reservation)
        } else {
            None
        };
        let mut owner = deps.owner(h, &authority);
        owner.active_generation = Some(active);
        owner.evidence = &recovery.evidence;
        let mut admitted = deps.admitted;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        set_vocation(h, &authority, formula, "paladin").await?;
        let transport = AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?;
        let entry = || {
            Box::pin(owner.initialize_first_entry(
                &request,
                admitted.game_session_id,
                transport,
                deps.actor,
            ))
        };

        let partial = if interrupt {
            // This constraint rejects the profession writes only. The main backpack is
            // committed by a different transaction before the simulated interruption.
            sqlx::query("ALTER TABLE game_character_starter_grants ADD CONSTRAINT c19b_interrupt CHECK (kit_destination = 0)")
                .execute(&h.pool).await?;
            let (outcome, fence, _) = entry().await;
            assert_eq!(outcome, FirstEntryOutcome::RefusedUnavailable);
            assert!(fence.is_none());
            let partial = minted_items(&h.pool).await?;
            let mut keys: Vec<_> = partial
                .iter()
                .map(|(_, key, count)| (key.as_str(), *count))
                .collect();
            keys.sort_unstable();
            assert_eq!(
                keys,
                [
                    ("oteryn:item.tibia.i2854", 1),
                    ("oteryn:item.tibia.i3003", 1),
                    ("oteryn:item.tibia.i3457", 1),
                ]
            );
            sqlx::query("ALTER TABLE game_character_starter_grants DROP CONSTRAINT c19b_interrupt")
                .execute(&h.pool)
                .await?;
            partial
        } else {
            Vec::new()
        };

        // The returned entry result is used to model controller loss before the client
        // receives its first inventory. Only the database is used as the mint ledger.
        let (outcome, item_fence) = if let Some(reservation) = reservation {
            use crate::gameplay_transport::connection::join_recovery::{
                JoinAction, UnpublishedJoin,
            };
            let mut pending = UnpublishedJoin {
                source: super::AdmittedSession {
                    first_entry: FirstEntryOutcome::RefusedUnavailable,
                    ..admitted
                },
                action: JoinAction::Fresh {
                    request: Box::new(request.clone()),
                    reservation,
                    channel_entry_started: true,
                },
                house: None,
                committed: true,
            };
            let repaired = Box::pin(owner.settle_unpublished_join(&mut pending, admitted))
                .await
                .map_err(|()| "recover unpublished first entry")?;
            (repaired.first_entry, repaired.item_fence)
        } else {
            let (outcome, item_fence, _) = entry().await;
            (outcome, item_fence)
        };
        assert!(
            matches!(
                outcome,
                FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
            ),
            "{outcome:?}"
        );
        let old_fence = item_fence.ok_or("first-entry fence")?;
        let committed = minted_items(&h.pool).await?;
        // Crystal 9f5a72c6 data-global/lib/others/newhaven.lua:42-59,126-129.
        let expected = [
            (266, 5),
            (268, 7),
            (2854, 1),
            (3003, 1),
            (3031, 50),
            (3350, 1),
            (3355, 1),
            (3447, 100),
            (3447, 100),
            (3457, 1),
            (3552, 1),
            (3559, 1),
            (3561, 1),
            (3578, 1),
            (34017, 1),
            (35562, 1),
        ];
        let mut expected: Vec<_> = expected
            .into_iter()
            .map(|(id, count)| (format!("oteryn:item.tibia.i{id}"), count))
            .collect();
        let mut actual: Vec<_> = committed
            .iter()
            .map(|(_, key, quantity)| (key.clone(), *quantity))
            .collect();
        expected.sort_unstable();
        actual.sort_unstable();
        assert_eq!(actual, expected, "complete Newhaven Paladin kit");
        assert!(partial.iter().all(|item| committed.contains(item)));

        if interrupt {
            let (replayed, _, _) = entry().await;
            assert!(
                matches!(
                    replayed,
                    FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                ),
                "{replayed:?}"
            );
        }
        admitted.first_entry = outcome;
        admitted.item_fence = Some(old_fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6])
                .ok_or("reconnect capabilities")?;
        owner.states.command_ingress.admit(admitted.game_session_id);
        super::e2e_eqp_wire::publish_loss(&owner, admitted).await?;
        let successor = Box::pin(resume_same_session(
            &owner,
            admitted.game_session_id,
            &RecoverySource::token(89)?,
            10,
            &[4, 6],
        ))
        .await?;
        let new_fence = successor.item_fence.ok_or("replacement item fence")?;
        assert!(new_fence.connection_generation.get() > old_fence.connection_generation.get());
        assert!(matches!(
            successor.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ));
        if !interrupt {
            assert!(
                owner.grant_newhaven_starter(old_fence).await.is_err(),
                "the previous controller must fail the fence before seeing a grant receipt"
            );
            assert_eq!(
                owner
                    .grant_newhaven_starter(new_fence)
                    .await
                    .map_err(debug)?,
                NewhavenStarterOutcome::AlreadyGranted
            );
        }
        assert_eq!(
            minted_items(&h.pool).await?,
            committed,
            "the retry must preserve every original instance"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        Ok(())
        }).await
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}
