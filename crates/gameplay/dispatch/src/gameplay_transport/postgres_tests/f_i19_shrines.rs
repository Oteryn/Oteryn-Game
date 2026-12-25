//! I19 shrine crafting through framed USE and the PostgreSQL item owner.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::{CommandStatus, MessageType};
use tokio::io::AsyncWriteExt;

#[derive(Clone, Copy)]
struct Recipe {
    gem: u16,
    shrine: u16,
    count: u32,
}

// Global removed gem enchanting at the elemental shrines and on weapons. Only the
// Rainbow Shield and the worn Firewalker Boots still take an enchanted gem.
const AZURE: Recipe = Recipe {
    gem: 3029,
    shrine: 153,
    count: 1,
};
const GREEN: Recipe = Recipe {
    gem: 3032,
    shrine: 161,
    count: 50,
};
const RED: Recipe = Recipe {
    gem: 3030,
    shrine: 149,
    count: 100,
};
/// Live gem use on a carried Rainbow Shield. The shrine only builds the map.
const LIVE: Recipe = Recipe {
    gem: 676,
    shrine: 153,
    count: 3,
};
const RAINBOW_SHIELD: u16 = 8077;
const FIERY_RAINBOW_SHIELD: u16 = 8078;

fn key(id: u16) -> String {
    format!("oteryn:item.tibia.i{id}")
}

#[test]
fn azure_shrine_refuses_single_gem_without_spending() -> TestResult {
    check(
        AZURE,
        Case::Refused(Refusal::Retired),
        "azure_shrine_refuses_single_gem_without_spending",
    )
}

#[test]
fn green_shrine_refuses_stack_without_spending() -> TestResult {
    check(
        GREEN,
        Case::Refused(Refusal::Retired),
        "green_shrine_refuses_stack_without_spending",
    )
}

#[test]
fn red_shrine_refuses_stack_without_spending() -> TestResult {
    check(
        RED,
        Case::Refused(Refusal::Retired),
        "red_shrine_refuses_stack_without_spending",
    )
}

#[test]
fn stale_shrine_refuses_without_spending() -> TestResult {
    check(
        AZURE,
        Case::Refused(Refusal::Stale),
        "stale_shrine_refuses_without_spending",
    )
}

#[test]
fn distant_shrine_refuses_without_spending() -> TestResult {
    check(
        AZURE,
        Case::Refused(Refusal::Distant),
        "distant_shrine_refuses_without_spending",
    )
}

#[test]
fn shrine_without_output_slot_refuses_without_spending() -> TestResult {
    check(
        AZURE,
        Case::Refused(Refusal::NoSlot),
        "shrine_without_output_slot_refuses_without_spending",
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Retired,
    Stale,
    Distant,
    NoSlot,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Refused(Refusal),
    LostReply,
    LostCommitAck,
    Superseded,
    Weapons(usize),
}

#[test]
fn lost_gem_use_reply_replays_after_resume_and_charges_once() -> TestResult {
    check(
        LIVE,
        Case::LostReply,
        "lost_gem_use_reply_replays_after_resume_and_charges_once",
    )
}

#[test]
fn gem_use_commit_ack_loss_recovers_original_outcome_and_keeps_vitals() -> TestResult {
    check(
        LIVE,
        Case::LostCommitAck,
        "gem_use_commit_ack_loss_recovers_original_outcome_and_keeps_vitals",
    )
}

#[test]
fn resumed_shrine_rejects_command_from_superseded_generation() -> TestResult {
    check(
        AZURE,
        Case::Superseded,
        "resumed_shrine_rejects_command_from_superseded_generation",
    )
}

#[test]
fn enchanted_gems_refuse_retired_weapons_and_enchant_the_rainbow_shield() -> TestResult {
    check_cases(
        "enchanted_gems_refuse_retired_weapons_and_enchant_the_rainbow_shield",
        || {
            for element in 0..4 {
                scenario(AZURE, Case::Weapons(element))?;
            }
            Ok(())
        },
    )
}

fn check(recipe: Recipe, case: Case, name: &'static str) -> TestResult {
    check_cases(name, move || scenario(recipe, case))
}

fn check_cases(
    name: &'static str,
    test: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || test().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "I19 shrine scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "one admitted connection owns the fixture and the observations"
)]
fn scenario(recipe: Recipe, case: Case) -> TestResult {
    let refusal = match case {
        Case::Refused(refusal) => Some(refusal),
        _ => None,
    };
    let live = matches!(case, Case::LostReply | Case::LostCommitAck);
    let player_x = if refusal == Some(Refusal::Distant) {
        3
    } else {
        6
    };
    run(async |admin| {
        let harness = Harness::create_with_admission_seed(admin, "fi19", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if matches!(
            case,
            Case::LostReply | Case::LostCommitAck | Case::Superseded
        ) {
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
        let shrine = key(recipe.shrine);
        let gem = key(recipe.gem);
        let shield = key(RAINBOW_SHIELD);
        let bag = "oteryn:item.tibia.i2854";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (&shrine, reference(&shrine).ok_or("shrine")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: player_x,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: matches!(&policy.semantics.physical,crate::content::ReferenceItemField::Known(physical) if physical.pickupable == crate::content::ReferenceItemField::Known(true)),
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
            (i32::from(player_x), 0, 7),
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
                    x: i32::from(player_x),
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            *states
                .get_mut(&runtime, deps.actor, deps.admitted.game_session_id)
                .ok_or("state")? = crate::spell::cast::PlayerSpellState::new(
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Monk,
                    max_mana: 30_000,
                    max_soul: 200,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                0,
                0,
            )
            .ok_or("state")?;
        }
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        if recovery.is_some() || matches!(case, Case::Weapons(_)) {
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft offer selectable")?;
        if let Case::Weapons(element) = case {
            weapon_matrix(&harness, &owner, admitted, deps.actor, element).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let mut items = vec![(gem.as_str(), i64::from(recipe.count))];
        if refusal == Some(Refusal::NoSlot) {
            // A full bag must not change the refusal of the retired recipe.
            items.extend(std::iter::repeat_n(("oteryn:item.tibia.i3447", 1), 20));
        }
        if live {
            items.push((shield.as_str(), 1));
        }
        super::item_look_fixtures::seed_main_backpack(&harness, &items).await?;

        let mut placement = map.base().digest().to_vec();
        let station_pos = crate::map::overlay::TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        placement.extend_from_slice(
            &crate::map::view::placement_key(station_pos, 1)
                .ok_or("station placement")?
                .to_be_bytes(),
        );
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: u64::from(refusal == Some(Refusal::Stale)),
            })),
            use_with_position: None,
        };
        let mana = 300 * recipe.count;
        let soul = 2 * recipe.count;
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("spell state")?;
            state.restore_saved_vitals(185, mana);
            state
                .restore_bed_rest([soul, 0, 0, 0], owner.owner_now().get())
                .ok_or("soul")?;
        }
        let durable = async || -> TestResult<Option<(i32, i32)>> {
            Ok(
                sqlx::query_as("SELECT mana,rest[1] FROM game_character_last_positions")
                    .fetch_optional(&harness.pool)
                    .await?,
            )
        };
        let crafts = async || -> TestResult<i64> {
            Ok(
                sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?,
            )
        };
        let mut before = durable().await?;
        let definition = reference(&gem).ok_or("gem reference")?;
        let target = live
            .then(|| reference(&shield).ok_or("shield reference"))
            .transpose()?;
        if case == Case::Superseded {
            owner.states.command_ingress.admit(admitted.game_session_id);
            let resumed = resume(&owner, admitted).await?;
            before = durable().await?;
            let (_, reply, _) = exchange(
                &owner,
                resumed,
                UseWire::Resolve {
                    intent,
                    definition,
                    target,
                    discard_reply: false,
                },
                1,
                1,
                None,
            )
            .await?;
            assert_eq!(
                reply,
                Reply::Superseded,
                "the predecessor's command never entered dispatch"
            );
        } else {
            let (lost, reply, original) = exchange(
                &owner,
                admitted,
                UseWire::Resolve {
                    intent,
                    definition,
                    target,
                    discard_reply: live,
                },
                1,
                1,
                (case == Case::LostCommitAck).then_some(&harness.pool),
            )
            .await?;
            if case == Case::LostReply {
                // The original peer shuts down its write half and drops its unread result.
                // The new peer retries the same USE under the successor generation.
                assert_eq!(reply, Reply::Unread);
                assert_eq!(crafts().await?, 1);
                let resumed = resume(&owner, lost).await?;
                let generation = resumed.continuity.connection_generation;
                let (after, replay, _) = exchange(
                    &owner,
                    resumed,
                    UseWire::Replay(original),
                    generation,
                    1,
                    None,
                )
                .await?;
                assert_eq!(
                    replay,
                    Reply::Result(CommandStatus::DuplicateReplay, UseDisposition::Committed)
                );
                assert_eq!(after.continuity.next_command_id, 2);
            } else if case == Case::LostCommitAck {
                assert_eq!(reply, Reply::Unread);
                assert_eq!(crafts().await?, 1);
                let command = crate::foundation::CommandRef::new(
                    lost.game_session_id,
                    crate::foundation::CommandId::new(1).map_err(debug)?,
                );
                assert!(owner.states.command_ingress.pending_reconciliation(command));
                record_control_loss(&owner, lost).await?;
                let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                    &owner,
                    lost,
                    command,
                    oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                    &original,
                    admitted.continuity.server_sequence,
                )
                .await?;
                assert_eq!(resumed.continuity.next_command_id, 2);
                assert_eq!(
                    oteryn_protocol_oteryn::world_object::decode_use_result(&replay)
                        .map_err(debug)?,
                    UseDisposition::Committed
                );
                assert!(!owner.states.command_ingress.pending_reconciliation(command));
            } else {
                // A stale map target asks the client for a fresh map. Every current
                // shrine answers the retired recipe before range and bag space.
                assert_eq!(
                    reply,
                    if refusal == Some(Refusal::Stale) {
                        Reply::MapResync
                    } else {
                        Reply::Result(CommandStatus::Accepted, UseDisposition::NothingToUse)
                    }
                );
            }
        }
        let vitals = {
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            states
                .get(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("spell state")?
                .vitals()
        };
        let input: (i64, i16) = sqlx::query_as(
            "SELECT quantity,lifecycle FROM game_item_instances WHERE definition_production_key=$1",
        )
        .bind(&gem)
        .fetch_one(&harness.pool)
        .await?;
        let outputs: Vec<(String, i64, Option<i32>)> = sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity,t.charges FROM game_item_craft_records c
             JOIN game_item_instances i ON i.minted_transaction_id=c.transaction_id
             LEFT JOIN game_item_timed_states t USING(item_instance_id) WHERE i.lifecycle=1",
        )
        .fetch_all(&harness.pool)
        .await?;
        let proofs: Vec<serde_json::Value> =
            sqlx::query_scalar("SELECT enchanting FROM game_item_craft_records")
                .fetch_all(&harness.pool)
                .await?;
        // The live recipe has no mana or soul cost, so no case may change the vitals.
        assert_eq!((vitals.mana, vitals.soul), (mana, soul));
        if live {
            let unspent = (i32::try_from(mana)?, i32::try_from(soul)?);
            assert!(durable().await?.is_none_or(|saved| saved == unspent));
            assert_eq!(input, (i64::from(recipe.count) - 1, 1));
            assert_eq!(outputs, [(key(FIERY_RAINBOW_SHIELD), 1, None)]);
            assert_eq!(proofs.len(), 1);
            assert_gem_proof(&proofs[0], &gem, RAINBOW_SHIELD)?;
        } else {
            assert_eq!(durable().await?, before);
            assert_eq!(input, (i64::from(recipe.count), 1));
            assert!(outputs.is_empty());
            assert!(proofs.is_empty());
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[derive(serde::Deserialize)]
struct WeaponRecipes {
    enchanted: [u16; 4],
    weapons: Vec<(u16, [u16; 4])>,
}

#[derive(serde::Deserialize)]
struct Donor {
    rules: WeaponRecipes,
}

/// One enchanted gem and one whole target are debited, without a mana or soul cost.
fn assert_gem_proof(proof: &serde_json::Value, gem: &str, target: u16) -> TestResult {
    assert!(proof["cost"].is_null());
    assert_eq!(proof["shrine"], target);
    let debits = proof["debits"].as_array().ok_or("gem use debits")?;
    assert_eq!(debits.len(), 2);
    assert_eq!(debits[0]["before"]["definition_production_key"], gem);
    assert_eq!(debits[0]["count"], 1);
    assert_eq!(
        debits[1]["before"]["definition_production_key"],
        key(target)
    );
    assert_eq!(debits[1]["count"], 1);
    Ok(())
}

// Crystal 201189f8 data-global/scripts/actions/other/enchanting.lua:23-41,115-134 lists
// the donor targets. Global retired every weapon and ammunition target; the Rainbow
// Shield is the only one that still takes one enchanted gem.
async fn weapon_matrix(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    element: usize,
) -> TestResult {
    use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
    let donor: Donor = serde_json::from_slice(include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/enchanting-item-profiles.json"
    ))?;
    let recipes = donor.rules;
    assert_eq!(recipes.weapons.len(), 17);
    let gem = key(recipes.enchanted[element]);
    let targets = recipes
        .weapons
        .iter()
        .map(|(target, _)| key(*target))
        .collect::<Vec<_>>();
    let target_count = |target: u16| if target == 3447 { 73 } else { 1 };
    let gem_count = i64::try_from(recipes.weapons.len())?;
    let mut items = vec![(gem.as_str(), gem_count)];
    items.extend(
        targets
            .iter()
            .zip(&recipes.weapons)
            .map(|(target, (id, _))| (target.as_str(), target_count(*id))),
    );
    super::item_look_fixtures::seed_main_backpack(harness, &items).await?;
    // One backpack holds every donor target, so arrange the carrying capacity of a
    // level-100 character with the existing progression fixture.
    super::classic_quest_parity_fixtures::set_test_level(harness, 100, 15_694_800).await?;
    let live = async || {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states
            .get(&runtime, actor, admitted.game_session_id)
            .map(|state| state.vitals())
            .ok_or("vitals")
    };
    let before = live().await?;
    let mut enchanted = 0;
    for (index, (target, outputs)) in recipes.weapons.into_iter().enumerate() {
        let command_id = u64::try_from(index)? + 1;
        let target_item = id(72 + u8::try_from(index)?);
        let source_handle = std::num::NonZeroU64::new(2).ok_or("source handle")?;
        let target_handle = std::num::NonZeroU64::new(3).ok_or("target handle")?;
        let outcome = owner
            .use_craft(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id,
                    item_fence: admitted.item_fence,
                },
                UseIntent {
                    target: UseTarget::Item(source_handle),
                    use_with: None,
                    use_with_map_item: Some(MapUseTarget::Item(target_handle)),
                    use_with_position: None,
                },
                Some(ItemKey::Instance(id(71))),
                Some(ItemKey::Instance(target_item)),
            )
            .await
            .ok_or("weapon craft result")?;
        let enchants = target == RAINBOW_SHIELD;
        assert_eq!(
            outcome.disposition,
            if enchants {
                UseDisposition::Committed
            } else {
                UseDisposition::NothingToUse
            },
            "gem {gem}, target {target}"
        );
        let crafted: Option<(String, i64, Option<i32>, serde_json::Value)> = sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity,t.charges,c.enchanting
                FROM game_item_craft_records c
                JOIN game_item_instances i ON i.minted_transaction_id=c.transaction_id
                LEFT JOIN game_item_timed_states t USING(item_instance_id)
                WHERE c.command_id=$1::text::numeric AND i.lifecycle=1",
        )
        .bind(command_id.to_string())
        .fetch_optional(&harness.pool)
        .await?;
        if enchants {
            let (output, quantity, charges, proof) = crafted.ok_or("shield craft record")?;
            assert_eq!(
                (output, quantity, charges),
                (key(outputs[element]), 1, None)
            );
            assert_gem_proof(&proof, &gem, target)?;
        } else {
            assert!(crafted.is_none(), "gem {gem}, target {target}");
        }
        let (gem_left, target_left): (i64, i64) = sqlx::query_as(
            "SELECT g.quantity,t.quantity FROM game_item_instances g CROSS JOIN game_item_instances t
             WHERE g.item_instance_id=encode($1,'hex')::uuid AND t.item_instance_id=encode($2,'hex')::uuid",
        ).bind(id(71).as_slice()).bind(target_item.as_slice()).fetch_one(&harness.pool).await?;
        enchanted += i64::from(enchants);
        assert_eq!(
            (gem_left, target_left),
            (
                gem_count - enchanted,
                if enchants { 0 } else { target_count(target) }
            )
        );
        assert_eq!(live().await?, before);
    }
    assert_eq!(enchanted, 1);
    Ok(())
}

async fn record_control_loss(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::connection::ControlLossResult;
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    Ok(())
}

async fn resume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
) -> TestResult<AdmittedSession> {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    record_control_loss(owner, lost).await?;
    let token = RecoverySource::token(80)?;
    let resumed =
        resume_same_session(owner, lost.game_session_id, &token, 80, &[4, 6, 11, 15, 18]).await?;
    assert_eq!(resumed.game_session_id, lost.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    Ok(resumed)
}

enum UseWire {
    Resolve {
        intent: UseIntent,
        definition: std::num::NonZeroU32,
        target: Option<std::num::NonZeroU32>,
        discard_reply: bool,
    },
    Replay(Vec<u8>),
}

#[derive(Debug, PartialEq, Eq)]
enum Reply {
    /// The client dropped its connection without reading a result.
    Unread,
    /// The connection generation is no longer current.
    Superseded,
    /// The map target is stale, so the client must ask for a fresh map.
    MapResync,
    Result(CommandStatus, UseDisposition),
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    wire: UseWire,
    generation: u64,
    command_id: u64,
    commit_fault: Option<&sqlx::PgPool>,
) -> TestResult<(AdmittedSession, Reply, Vec<u8>)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = async {
        let mut source = None;
        let mut target_handle = None;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client)
                .await
                .map_err(|error| format!("snapshot: {error}"))?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == MessageType::SnapshotChunk
                && let UseWire::Resolve {
                    definition, target, ..
                } = &wire
            {
                let (_, domains) =
                    oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id
                        == oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                    {
                        let inventory =
                            oteryn_protocol_oteryn::item_view::decode_character_inventory(
                                domain.payload,
                            )
                            .map_err(debug)?;
                        let handle = |definition: std::num::NonZeroU32| {
                            inventory
                                .entries
                                .iter()
                                .find(|entry| entry.item_definition_ref == definition)
                                .map(|entry| entry.handle)
                        };
                        source = Some(*definition).and_then(handle);
                        target_handle = target.and_then(handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let (actual, discard_reply) = match wire {
            UseWire::Resolve {
                mut intent,
                target,
                discard_reply,
                ..
            } => {
                intent.target = UseTarget::Item(source.ok_or("current gem handle")?);
                if target.is_some() {
                    intent.use_with_map_item = Some(MapUseTarget::Item(
                        target_handle.ok_or("current shield handle")?,
                    ));
                }
                (
                    encode_item_use_intent(&intent).map_err(debug)?,
                    discard_reply,
                )
            }
            UseWire::Replay(original) => (original, false),
        };
        let frame = oteryn_protocol_oteryn::encode_client_command(
            generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                payload: &actual,
            },
        )?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        client.shutdown().await?;
        if discard_reply {
            return Ok((Reply::Unread, actual));
        }
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client)
                .await
                .map_err(|error| format!("craft result: {error}"))?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == MessageType::ProtocolError {
                let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())?;
                if error.error_code
                    == oteryn_protocol_oteryn::FoundationProtocolError::StateRevisionMismatch.code()
                {
                    assert_eq!(
                        error.disposition,
                        oteryn_protocol_oteryn::ProtocolDisposition::ResyncRequired
                    );
                    assert_eq!(error.related_command_id, command_id);
                    return Ok::<_, Box<dyn std::error::Error>>((Reply::MapResync, actual));
                }
                assert_eq!(
                    error.error_code,
                    oteryn_protocol_oteryn::FoundationProtocolError::StaleConnectionGeneration
                        .code()
                );
                return Ok((Reply::Superseded, actual));
            }
            if envelope.message_type() == MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                if result.command_id == command_id {
                    let disposition =
                        oteryn_protocol_oteryn::world_object::decode_use_result(result.payload)
                            .map_err(debug)?;
                    return Ok((Reply::Result(result.status, disposition), actual));
                }
            }
        }
    };
    let serving = async {
        let connection = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = if let Some(pool) = commit_fault {
            lose_craft_commit_ack(pool, connection).await?
        } else {
            connection.await
        };
        drop(server);
        Ok::<_, Box<dyn std::error::Error>>(end)
    };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(serving, client_task)
    })
    .await?;
    let admitted = match end? {
        ConnectionEnd::AdmittedThenDisconnected(admitted)
        | ConnectionEnd::AdmittedThenClosed(
            admitted,
            oteryn_protocol_oteryn::FoundationProtocolError::StaleConnectionGeneration,
        ) => admitted,
        other => return Err(format!("{other:?}").into()),
    };
    let (reply, actual) = result?;
    Ok((admitted, reply, actual))
}

// Gate the fresh craft transaction at its deferred trigger. Snapshot and receipt
// probes finish before the COMMIT response fault is armed.
async fn lose_craft_commit_ack(
    pool: &sqlx::PgPool,
    serving: impl std::future::Future<Output = ConnectionEnd>,
) -> TestResult<ConnectionEnd> {
    sqlx::raw_sql(
        "CREATE FUNCTION fi19_wait_at_craft_commit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           PERFORM set_config('lock_timeout', '0', true);
           PERFORM pg_advisory_xact_lock(590349);
           RETURN NEW;
         END $$;
         CREATE CONSTRAINT TRIGGER fi19_craft_commit_gate
           AFTER INSERT ON game_item_craft_records DEFERRABLE INITIALLY DEFERRED
           FOR EACH ROW EXECUTE FUNCTION fi19_wait_at_craft_commit();",
    )
    .execute(pool)
    .await?;
    let mut gate = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(590349)")
        .execute(&mut *gate)
        .await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *gate)
        .await?;
    let blocked = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
                                AND $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(blocker)
            .fetch_one(pool)
            .await?;
            if waiting {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    };
    let mut serving = std::pin::pin!(serving);
    tokio::select! {
        early = &mut serving => return Err(format!("connection ended before craft COMMIT: {early:?}").into()),
        ready = blocked => ready?,
    }
    gate.rollback().await?;
    let (end, lost) = crate::durability::with_stalled_commit_response(serving).await;
    assert!(
        lost,
        "the fault withheld the response after the actual PostgreSQL COMMIT"
    );
    Ok(end)
}
