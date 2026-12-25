//! MAGIC-2: conjure inventory failure is terminal and failure-atomic through real dispatch.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::held_spell_lane_fixtures::HeldSpellLane;
use super::item_look_fixtures::{large_stack, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{ChannelContentPin, CharacterLease};
use crate::gameplay_transport::actor_spell::NativeCastDispatch;
use crate::gameplay_transport::connection::{AdmissionRefusal, FreshAdmissionAuthority};
use crate::gameplay_transport::spell_access_facts::{
    AccessFactsError, CurrentSpellAccessOwner, owner_registration,
};
use crate::gameplay_transport::{AdmissionRetryBudget, SeamRooms};
use crate::spell::cast::CharacterCastFacts;
use crate::spell::owned_cast_facts::{AccessProjections, CastFactsBinding};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};

use oteryn_protocol_oteryn::presentation as cooldown_wire;

#[path = "magic2_conjure/relog.rs"]
mod relog;
#[path = "magic2_conjure/wand_wire.rs"]
mod wand_wire;

const BLANK: &str = "oteryn:item.tibia.i3147";
const LIGHT_MISSILE: &str = "oteryn:item.tibia.i3174";
const MISSILE: &str = "oteryn:item.tibia.i3198";
const WAND: &str = "oteryn:item.tibia.i25760";
const SIMPLE_ARROW: &str = "oteryn:item.tibia.i21470";
// Tibia's spell library lists Amount and Mana separately for Arrow Call.
const ARROW_CALL_COUNT: u32 = 30;
const ARROW_CALL_MANA: u32 = 30;

#[test]
fn arrow_call_resolves_global_quantity_and_mana_from_production_content() -> TestResult {
    use crate::content::native_gameplay::NativeGameplayInput;
    use crate::spell::executable_catalog::compile;
    use crate::spell::{
        CasterPremium, CasterState, Cooldowns, OperationalCastFacts, ResolvedEffect, Vocation,
        chain::TilePosition, harmony::HarmonyMultiplier, resolve_cast_with_operational_facts,
    };
    use oteryn_simulation_determinism::SemanticTimeMicros;

    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let input = NativeGameplayInput::from_manifest(&manifest).map_err(debug)?;
    let catalog = compile(&input.catalog.bytes, &input.catalog.sha256).map_err(debug)?;
    let spell = catalog
        .entries
        .iter()
        .find(|entry| entry.header.name == "Arrow Call")
        .ok_or("Arrow Call")?
        .definition
        .as_ref()
        .map_err(debug)?;
    let caster = CasterState {
        vocation: Vocation::Paladin,
        level: 1,
        magic_level: 0,
        harmony_multiplier: HarmonyMultiplier::ONE,
        mana: ARROW_CALL_MANA,
        max_mana: ARROW_CALL_MANA,
        soul: 1,
        premium: CasterPremium::NotCurrent,
        learned: Default::default(),
        attack_skill: 10,
        attack_value: 7,
        attack_factor: 1.0,
        shielding_skill: 10,
        melee_weapon: false,
        shield_defense: None,
    };
    let facts = OperationalCastFacts {
        caster_position: TilePosition { x: 0, y: 0, floor: 0 },
        target_position: None,
        target: None,
        line_of_sight_clear: None,
        direction_available: false,
        wheel_unlocked: None,
        in_protection_zone: false,
        target_tile_solid: None,
        target_tile_creature: None,
    };
    let cast = resolve_cast_with_operational_facts(
        spell,
        &caster,
        &Cooldowns::default(),
        SemanticTimeMicros::from_micros(0),
        &facts,
        &mut |minimum, _| minimum,
    )
    .map_err(debug)?;
    assert_eq!(cast.mana_spent, ARROW_CALL_MANA);
    assert_eq!(
        cast.effects,
        [ResolvedEffect::Conjure {
            reagent: None,
            result: 21470,
            count: ARROW_CALL_COUNT,
        }]
    );
    Ok(())
}

#[test]
fn magic2_conjure_postgres_full_bag_rolls_back_then_merges_mints_and_replays() -> TestResult {
    large_stack(|| scenarios(&[ConjureCase::FullBag]))
}

#[test]
fn magic2_conjure_postgres_missing_bag_rolls_back_and_missing_reagent_is_terminal() -> TestResult {
    large_stack(|| scenarios(&[ConjureCase::MissingReagent, ConjureCase::MissingBackpack]))
}

#[test]
fn c10_conjure_cooldown_probe_crossing_expiry_does_not_debit_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    large_stack(|| scenarios(&[ConjureCase::CooldownProbe]))
}

#[test]
fn conjure_publishes_spell_and_group_cooldown_cue() -> TestResult {
    large_stack(|| scenarios(&[ConjureCase::WandWire { cooldowns: true }]))
}

#[test]
fn conjure_wand_publishes_one_inventory_delta_and_debits_mana_once() -> TestResult {
    large_stack(|| scenarios(&[ConjureCase::WandWire { cooldowns: false }]))
}

#[test]
fn w09_conjure_relog_round_trips_first_spell_and_vitals_frames() -> TestResult {
    large_stack(|| scenarios(&[
        ConjureCase::Relog { expired: false },
        ConjureCase::Relog { expired: true },
    ]))
}

// A bundle World supplies only the Channel combat room; the grant reads its tile facts.
#[test]
fn magic2_conjure_postgres_without_qualified_room() -> TestResult {
    large_stack(|| {
        scenarios_with_rooms(&[ConjureCase::FullBag, ConjureCase::MissingBackpack], true)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConjureCase {
    FullBag,
    MissingReagent,
    MissingBackpack,
    CooldownProbe,
    WandWire { cooldowns: bool },
    Relog { expired: bool },
}

struct AdvanceDuringAccess<'a> {
    clock: &'a AtomicU64,
    expiry: u64,
}

impl owner_registration::Registered for AdvanceDuringAccess<'_> {}
impl CurrentSpellAccessOwner for AdvanceDuringAccess<'_> {
    fn read_current(
        &self,
        _: &CastFactsBinding,
        _: u64,
    ) -> Result<AccessProjections, AccessFactsError> {
        self.clock.store(self.expiry + 1, Ordering::Relaxed);
        Ok(AccessProjections::default())
    }
}

fn scenarios(cases: &[ConjureCase]) -> TestResult {
    scenarios_with_rooms(cases, false)
}

fn scenarios_with_rooms(cases: &[ConjureCase], combat_room_only: bool) -> TestResult {
    run(async |admin| {
        // Compile content before opening the admission holder; cold Native setup can exceed
        // the holder's idle lifetime on a contended CI worker.
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_source(
            world,
            "content-1",
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        )?;
        for &case in cases {
            scenario(
                admin.clone(),
                world,
                &controller,
                &pin,
                case,
                combat_room_only,
            )
            .await?;
        }
        Ok(())
    })
}

// Each case has fresh database/runtime state, but the identical sealed content generation
// is immutable and can be prepared once before either admission begins.
async fn scenario(
    admin: String,
    world: crate::foundation::WorldId,
    controller: &crate::content::ContentActivationController,
    pin: &crate::content::NativeEntryContentPin,
    case: ConjureCase,
    combat_room_only: bool,
) -> TestResult {
    let full = case == ConjureCase::FullBag;
    let missing_reagent = case == ConjureCase::MissingReagent;
    let cooldown_probe = case == ConjureCase::CooldownProbe;
    let h = Harness::create_with_admission_seed(admin, "magic2_conjure", true, false).await?;
    eprintln!("POSTGRES_STARTED MAGIC-2 conjure full={full}");
    let recovery = if matches!(case, ConjureCase::Relog { .. }) {
        let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        // The relog's first entry fills the Sorcerer's Prey slot against a committed world save.
        super::daily_reward_fixtures::epoch(&h, 1).await?;
        super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        seed_main_backpack(&h, &[]).await?;
        Some(source)
    } else {
        prepare_current_session(&h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room();
    let channel_pin = || ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let deps = Dependencies::with_content(channel_pin(), room.clone(), native.spell_book().clone())?;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
    }
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(Some(room), Some(room));
    let formula = native.training_formula().ok_or("training formula")?;
    let vocation = match case {
        ConjureCase::FullBag | ConjureCase::MissingReagent => "druid",
        ConjureCase::MissingBackpack => "paladin",
        ConjureCase::CooldownProbe | ConjureCase::Relog { .. } | ConjureCase::WandWire { .. } => "sorcerer",
    };
    let build = convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                actor,
                session,
                CharacterCastFacts {
                    vocation: crate::spell::Vocation::from_key(vocation).ok_or("vocation")?,
                    level: 50,
                    max_mana: 2000,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("caster")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
    if full {
        let mut entries = vec![(BLANK, 2), (MISSILE, 95)];
        entries.extend(std::iter::repeat_n(("oteryn:item.tibia.i3607", 1), 18));
        seed_main_backpack(&h, &entries).await?;
    }
    if missing_reagent || matches!(case, ConjureCase::WandWire { .. }) {
        seed_main_backpack(&h, &[]).await?;
    }
    if cooldown_probe {
        seed_main_backpack(&h, &[(BLANK, 2)]).await?;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let find = |result| -> TestResult<SpellCastIntent> {
        let spell = (1..=u32::try_from(native.spell_book().source_len())?)
                .filter_map(NonZeroU32::new).find(|index| {
                    native.spell_book().source_indexed(*index).is_some_and(|(spell, enabled)| {
                        enabled && matches!(spell.execution, crate::spell::Execution::Conjure { result: id, .. } if id == result)
                    })
                }).ok_or("conjure source index")?;
        Ok(SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        })
    };
    // Without a bag, use a reagent-free spell so the failure reaches the destination writer.
    let intent = find(match case {
        ConjureCase::FullBag | ConjureCase::MissingReagent => 3198,
        ConjureCase::MissingBackpack => 21470,
        ConjureCase::CooldownProbe => 3174,
        ConjureCase::Relog { .. } | ConjureCase::WandWire { .. } => 25760,
    })?;
    assert!(
        AdmissionRetryBudget::for_root(&session, &h.root)
            .retry_until(async || owner.ensure_source_map_initialized().await)
            .await,
        "source-map initialization before conjure"
    );
    if combat_room_only {
        owner.rooms = SeamRooms::new(None, Some(room));
    }
    if let ConjureCase::WandWire { cooldowns } = case {
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            );
        owner.premium_coordinator = Some(&premium);
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
        let mut admitted = deps.admitted;
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
        let wand = native
            .item_index()
            .ok_or("item index")?
            .definition_ref("Item", WAND, "definition-r1")
            .ok_or("wand definition")?;
        assert_eq!(quantity(&h, WAND).await?, 0);
        assert_eq!(receipt_count(&h).await?, 0);
        wand_wire::assert_wand_on_wire(&owner, admitted, intent, wand, cooldowns).await?;
        assert_eq!(quantity(&h, WAND).await?, 1);
        assert_eq!(receipt_count(&h).await?, 1);
        eprintln!("POSTGRES_CASE_COMPLETED conjure_wand_wire cooldowns={cooldowns}");
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if let ConjureCase::Relog { expired } = case {
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            );
        owner.premium_coordinator = Some(&premium);
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session).await?.0;
        let mut admitted = deps.admitted;
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
        assert_eq!(
            owner.cast_spell_completion(actor, session, 1, intent).await.ok_or("conjure reply")?.disposition,
            SpellCastDisposition::Cast,
        );
        assert_eq!(quantity(&h, "oteryn:item.tibia.i25760").await?, 1);
        assert_eq!(
            owner.logout_session(admitted).await,
            crate::gameplay_transport::connection::LogoutReply::Result(
                oteryn_protocol_oteryn::logout::LogoutResult::Accepted,
            ),
        );
        if expired {
            relog::expire_saved_cooldowns(&h).await?;
        }
        let deps = Dependencies::with_content(channel_pin(), room.clone(), native.spell_book().clone())?;
        // Channel boot installs these in production (channel_boot.rs); the Sorcerer's familiar
        // Login needs them.
        native
            .install_companion_policies(&mut *deps.runtime.lock().await)
            .map_err(debug)?;
        let mut fresh = deps.owner(&h, &authority);
        fresh.active_generation = Some(active);
        fresh.rooms = owner.rooms.clone();
        fresh.evidence = &recovery.as_ref().ok_or("relog source")?.evidence;
        fresh.premium_coordinator = Some(&premium);
        relog::admit_and_round_trip(&fresh, admitted, intent, expired).await?;
        let expected = if expired { 2 } else { 1 };
        assert_eq!(quantity(&h, "oteryn:item.tibia.i25760").await?, expected);
        assert_eq!(receipt_count(&h).await?, expected);
        drop(fresh);
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    // A pending response keeps the original command outstanding. The direct test
    // owner must resubmit that command to obtain its terminal result.
    let cast = async |command| {
        AdmissionRetryBudget::for_root(&session, &h.root)
            .retry_unavailable(async || {
                owner
                    .cast_spell_completion(actor, session, command, intent)
                    .await
                    .ok_or(AdmissionRefusal::Unavailable)
            })
            .await
            .ok()
    };
    let before = owner.observe_vitals(actor, session).await.ok_or("vitals")?;
    if cooldown_probe {
        let _clock_guard = owner.freeze_owner_clock_for_test();
        let clock = &owner.states.test_owner_time;
        let started = owner.owner_now().get();
        assert_eq!(cast(1).await.ok_or("first conjure")?.disposition, SpellCastDisposition::Cast);
        let after = owner.observe_vitals(actor, session).await.ok_or("paid vitals")?;
        assert_eq!(after.1.mana, before.1.mana - 120);
        assert_eq!(after.1.soul, before.1.soul - 1);
        let (spell, _) = native.spell_book().source_indexed(intent.spell).ok_or("spell")?;
        let expiry = started + spell.cooldown_micros.max(
            spell.groups.iter().map(|g| g.cooldown_micros).max().unwrap_or(0),
        );
        // The test clock stores time + 1. Start the probe one microsecond before expiry.
        clock.store(expiry, Ordering::Relaxed);
        let access = AdvanceDuringAccess { clock, expiry };
        // The probe also waits for a holder that another owner returns within the window.
        h.root.await_ready().await.map_err(debug)?;
        let held = super::house_transfer_fixtures::hold_holder(
            &h.root,
            std::time::Duration::from_millis(500),
        )?;
        let NativeCastDispatch::Outcome(probe) = owner
            .cast_world_items(actor, session, 2, &intent, &access)
            .await
        else {
            return Err("cooldown probe did not settle".into());
        };
        held.await?.map_err(debug)?;
        assert_eq!(owner.owner_now().get(), expiry);
        assert_eq!(
            probe.disposition,
            SpellCastDisposition::CoolingDown,
            "the probe arrived before expiry even though its access read crossed the deadline"
        );
        assert_eq!(owner.observe_vitals(actor, session).await, Some(after));
        assert_eq!(quantity(&h, BLANK).await?, 1);
        assert_eq!(quantity(&h, LIGHT_MISSILE).await?, 10);
        assert_eq!(receipt_count(&h).await?, 1);
        assert_eq!(cast(3).await.ok_or("cast at expiry")?.disposition, SpellCastDisposition::Cast);
        assert_eq!(receipt_count(&h).await?, 2);
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if full {
        let holder = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready()).map_err(debug)?;
        let busy = owner
            .cast_spell_completion(actor, session, 1, intent)
            .await
            .ok_or("a busy holder must refuse the fresh full-bag cast")?;
        assert_eq!(busy.disposition, SpellCastDisposition::Rejected);
        drop(holder);
        let lane = HeldSpellLane::take(&owner).await?;
        let busy = lane
            .past_deadline(owner.cast_spell_completion(actor, session, 1, intent))
            .await?
            .ok_or("a busy lane must refuse the fresh full-bag cast")?;
        assert_eq!(busy.disposition, SpellCastDisposition::Rejected);
        lane.release().await?;
        assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
        assert_eq!(receipt_count(&h).await?, 0);
    }
    let outcome = cast(1).await.ok_or("terminal no-room result")?;
    assert_eq!(outcome.disposition, SpellCastDisposition::Rejected);
    if full {
        assert_eq!(outcome.vitals, Some(before), "full-bag rollback result");
    }
    assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
    assert_eq!(receipt_count(&h).await?, 0);
    assert_eq!(quantity(&h, BLANK).await?, if full { 2 } else { 0 });
    assert_eq!(quantity(&h, MISSILE).await?, if full { 95 } else { 0 });
    let ground: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations g JOIN game_spell_item_lines l USING(item_instance_id) WHERE l.transaction_id IN (SELECT transaction_id FROM game_spell_item_receipts)")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(ground, 0, "a conjure never spills output onto the ground");
    if missing_reagent {
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if full {
        // Remove one filler through fixture setup only, freeing a real direct bag slot.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(73).as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    } else {
        seed_main_backpack(&h, &[]).await?;
    }
    let outcome = cast(3).await.ok_or("cast result after room repair")?;
    assert_eq!(outcome.disposition, SpellCastDisposition::Cast);
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid vitals")?;
    // T-SOULCAP: this Premium caster has never purchased promotion.
    {
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or("caster")?;
        assert_eq!(state.character_facts().max_soul, 100);
    }
    assert_eq!(
        after.1.mana,
        before.1.mana - if full { 350 } else { ARROW_CALL_MANA }
    );
    assert_eq!(after.1.soul, before.1.soul - if full { 2 } else { 1 });
    assert_eq!(quantity(&h, BLANK).await?, i64::from(full));
    if !full {
        assert_eq!(quantity(&h, SIMPLE_ARROW).await?, i64::from(ARROW_CALL_COUNT));
    }
    assert_eq!(quantity(&h, MISSILE).await?, if full { 105 } else { 0 });
    assert_eq!(receipt_count(&h).await?, 1);
    if full {
        let stacks: Vec<i64> = sqlx::query_scalar("SELECT i.quantity FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1 AND e.character_id=encode($2,'hex')::uuid ORDER BY i.quantity LIMIT 21")
                .bind(MISSILE).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(stacks, vec![5, 100]);
    }
    assert_eq!(
        cast(3).await.ok_or("replay")?.disposition,
        SpellCastDisposition::Cast
    );
    assert_eq!(owner.observe_vitals(actor, session).await, Some(after));
    assert_eq!(receipt_count(&h).await?, 1);
    assert_eq!(
        cast(4).await.ok_or("cooldown result")?.disposition,
        SpellCastDisposition::CoolingDown
    );
    assert_eq!(owner.observe_vitals(actor, session).await, Some(after));
    if full {
        // The refused, the paid, the repeated and the cooling cast wrote the reagent item once.
        let reagent: Vec<(i64, String)> = sqlx::query_as("SELECT quantity,state_revision::text FROM game_item_instances WHERE definition_production_key=$1 ORDER BY item_instance_id")
            .bind(BLANK)
            .fetch_all(&h.pool)
            .await?;
        assert_eq!(reagent, vec![(1, "2".to_owned())]);
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn receipt_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1 AND e.character_id=encode($2,'hex')::uuid")
        .bind(key).bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}
