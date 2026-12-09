//! W06 portal, raid, drop and durable receipt boundaries.

use crate::bestiary_postgres_harness::{CHANNEL, TestResult, WORLD, debug, id};
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CharacterId, CharacterLease, CommandId, CommandRef, ExactActorRef,
    GameSessionId, MovementLocalPosition, NodeId, OwnerDamageCommand, WorldId,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
use oteryn_gameplay_domain::domain::echo_warden::{EchoDeathEffect, EchoRaidPlan, EchoVariant};
use oteryn_gameplay_entities::carrier::echo_warden::EchoDeathInput;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

const RAT: &str = "oteryn:creature.rat";
const AT: MovementLocalPosition = MovementLocalPosition {
    x: 2,
    y: 11,
    floor: 7,
};
const KILLED: u64 = 400_000;
// Crystal 201189f8, data-global/lib/core/echo_warden.lua:203-224.
const APPEARS: u64 = KILLED + 30_000;
const EXPIRES: u64 = APPEARS + 120_000;

struct Encounter {
    runtime: ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    death: EchoDeathInput,
}

impl Encounter {
    fn killed_rat(draw: u32, stars: Option<u8>) -> TestResult<Self> {
        let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
        let (controller, activation) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                world,
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            );
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("active native gameplay")?;
        let pin = ChannelContentPin::from_activation(
            world,
            activation.activation_sequence(),
            activation.identity().server_artifact_digest(),
            activation.identity().client_artifact_digest(),
            activation.frame_binding().digest(),
            activation.qualified_room().map_revision_digest(),
            (AT.x, AT.y, AT.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
            NodeId::decode(&id(72)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            40,
            pin,
        )
        .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let session = GameSessionId::decode(&id(73)).map_err(debug)?;
        let character = CharacterId::decode(&id(74)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(character, 1).map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let target = runtime.admit_encounter_actor(RAT, 20, AT).map_err(debug)?;
        runtime
            .install_creature_policy(target, RAT)
            .map_err(debug)?;
        runtime
            .borrow_exact_actor_commit_at(KILLED)
            .commit_damage_for_bound_attacker(
                target,
                actor,
                CommandRef::new(session, CommandId::new(1).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: RAT.as_bytes(),
                    occurrence: b"f-w06-portal-kill",
                    binding: b"f-w06-portal-kill-v1",
                    damage: 20,
                },
            )
            .map_err(debug)?;
        let (death, occurrence) = {
            let mut owner = runtime.borrow_combat_death();
            crate::combat::project_fixed_one_creature_death(&mut owner, target).map_err(debug)?;
            (
                owner.projected_death(target).map_err(debug)?.0,
                owner
                    .reward_occurrence(target, *character.as_bytes())
                    .map_err(debug)?
                    .0,
            )
        };
        Ok(Self {
            runtime,
            actor,
            session,
            death: EchoDeathInput {
                death,
                occurrence,
                bestiary_stars: stars,
                has_boss_race: false,
                draw,
                now_ms: KILLED,
            },
        })
    }

    fn enter(&mut self, session: GameSessionId, now_ms: u64) -> Result<bool, CarrierError> {
        self.runtime.activate_echo_portal_with_plan(
            self.actor,
            session,
            self.death.occurrence,
            now_ms,
            EchoRaidPlan::new(4).map_err(|_| CarrierError::InvalidDamage)?,
        )
    }
}

fn on_owner_stack(case: fn() -> TestResult) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || case().map_err(debug))?
        .join()
        .map_err(|_| "Echo portal test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn portal_roll_and_visibility_stop_at_the_donor_boundaries() -> TestResult {
    on_owner_stack(|| {
        // Crystal 201189f8, data-global/scripts/custom/echo_warden/echo_warden_trigger.lua:42-90.
        for (roll, stars, expected) in [
            (100, Some(2), EchoDeathEffect::SchedulePortal),
            (101, Some(2), EchoDeathEffect::None),
            (200_000, Some(2), EchoDeathEffect::None),
            (1, Some(3), EchoDeathEffect::None),
        ] {
            let mut encounter = Encounter::killed_rat(roll, stars)?;
            let runtime = &mut encounter.runtime;
            assert_eq!(
                runtime.record_echo_death(encounter.death).map_err(debug)?,
                expected
            );
            assert!(
                !runtime
                    .drive_echo_wardens(APPEARS - 1, |_| true)
                    .map_err(debug)?
            );
            assert_eq!(runtime.echo_portals(APPEARS - 1).count(), 0);
            let scheduled = expected == EchoDeathEffect::SchedulePortal;
            assert_eq!(
                runtime
                    .drive_echo_wardens(APPEARS, |_| true)
                    .map_err(debug)?,
                scheduled
            );
            assert_eq!(
                runtime.echo_portals(EXPIRES - 1).count(),
                usize::from(scheduled)
            );
            assert_eq!(runtime.echo_portals(EXPIRES).count(), 0);
        }
        let mut outside_roll = Encounter::killed_rat(200_001, Some(2))?;
        assert_eq!(
            outside_roll.runtime.record_echo_death(outside_roll.death),
            Err(CarrierError::InvalidDamage)
        );
        assert_eq!(outside_roll.runtime.next_echo_due_ms(), None);
        Ok(())
    })
}

#[test]
fn expired_portal_refuses_entry_and_clears_the_overlay() -> TestResult {
    on_owner_stack(|| {
        let mut encounter = Encounter::killed_rat(1, Some(1))?;
        assert_eq!(
            encounter
                .runtime
                .record_echo_death(encounter.death)
                .map_err(debug)?,
            EchoDeathEffect::SchedulePortal
        );
        assert!(
            encounter
                .runtime
                .drive_echo_wardens(APPEARS, |_| true)
                .map_err(debug)?
        );
        assert_eq!(encounter.runtime.echo_portals(EXPIRES - 1).count(), 1);
        assert!(!encounter.enter(encounter.session, EXPIRES).map_err(debug)?);
        assert!(
            encounter
                .runtime
                .drive_echo_wardens(EXPIRES, |_| true)
                .map_err(debug)?
        );
        assert!(encounter.runtime.visible_entities().creatures.is_empty());
        assert_eq!(encounter.runtime.next_echo_due_ms(), None);
        Ok(())
    })
}

#[test]
fn missing_ground_discards_the_portal_before_any_entry() -> TestResult {
    on_owner_stack(|| {
        let mut encounter = Encounter::killed_rat(1, Some(1))?;
        assert_eq!(
            encounter
                .runtime
                .record_echo_death(encounter.death)
                .map_err(debug)?,
            EchoDeathEffect::SchedulePortal
        );
        let mut checked = Vec::new();
        assert!(
            !encounter
                .runtime
                .drive_echo_wardens(APPEARS, |position| {
                    checked.push(position);
                    false
                })
                .map_err(debug)?
        );
        assert_eq!(checked, [AT]);
        assert!(!encounter.enter(encounter.session, APPEARS).map_err(debug)?);
        assert!(
            !encounter
                .runtime
                .drive_echo_wardens(APPEARS + 1, |_| true)
                .map_err(debug)?
        );
        assert!(encounter.runtime.visible_entities().creatures.is_empty());
        assert_eq!(encounter.runtime.next_echo_due_ms(), None);
        Ok(())
    })
}

#[test]
fn recovered_session_cannot_replay_its_portal_entry_or_duplicate_the_formation() -> TestResult {
    on_owner_stack(|| {
        let mut encounter = Encounter::killed_rat(1, Some(1))?;
        assert_eq!(
            encounter
                .runtime
                .record_echo_death(encounter.death)
                .map_err(debug)?,
            EchoDeathEffect::SchedulePortal
        );
        assert!(
            encounter
                .runtime
                .drive_echo_wardens(APPEARS, |_| true)
                .map_err(debug)?
        );
        let foreign = GameSessionId::decode(&id(75)).map_err(debug)?;
        assert_eq!(
            encounter.enter(foreign, APPEARS),
            Err(CarrierError::SupersededAttackerSession)
        );
        assert_eq!(encounter.runtime.echo_portals(APPEARS).count(), 1);
        assert!(encounter.enter(encounter.session, APPEARS).map_err(debug)?);
        assert!(!encounter.enter(encounter.session, APPEARS).map_err(debug)?);
        assert_eq!(encounter.runtime.echo_portals(APPEARS).count(), 0);
        encounter
            .runtime
            .record_control_loss(
                encounter.actor,
                encounter.session,
                crate::foundation::ControlLossMark {
                    epoch: 1,
                    grace_deadline: 10,
                },
            )
            .map_err(debug)?;
        encounter
            .runtime
            .fence_player_writes(
                encounter.actor,
                encounter.session,
                ChannelRuntimeV1::grace_expiry_fence(1),
            )
            .map_err(debug)?;
        assert_eq!(
            encounter.enter(encounter.session, APPEARS),
            Err(CarrierError::SupersededAttackerSession)
        );

        // TibiaWiki Echo Warden (oldid 1196691), four minions plus a Warden.
        // Crystal 201189f8, data-global/lib/core/echo_warden.lua:192-200, 400 ms spacing.
        for (offset, count) in [(0, 2), (399, 2), (400, 3), (800, 4), (1_200, 5), (1_600, 5)] {
            encounter
                .runtime
                .drive_echo_wardens(APPEARS + offset, |_| true)
                .map_err(debug)?;
            if offset == 400 {
                encounter
                    .runtime
                    .restore_control(encounter.actor, encounter.session, 1)
                    .map_err(debug)?;
                assert!(
                    !encounter
                        .enter(encounter.session, APPEARS + offset)
                        .map_err(debug)?
                );
            }
            let creatures = encounter.runtime.visible_entities().creatures;
            assert_eq!(creatures.len(), count, "formation at +{offset} ms");
            assert_eq!(
                creatures
                    .iter()
                    .filter(|creature| {
                        encounter.runtime.echo_variant(creature.actor) == Some(EchoVariant::Warden)
                    })
                    .count(),
                1
            );
        }
        Ok(())
    })
}

#[test]
fn ordinary_portal_roll_builds_the_donor_raid_families_at_their_exact_boundaries() -> TestResult {
    use oteryn_gameplay_domain::domain::forge_creature::ForgeCreature;

    on_owner_stack(|| {
        // TibiaWiki Echo Raid (oldid 1211164), Warden at 10% or 20% for completed
        // Bestiary, otherwise eight regular or four influenced creatures.
        // Crystal 201189f8, data-global/lib/core/echo_warden.lua:192-200, 400 ms spacing.
        for (roll, completed, influenced, total, wardens, influenced_total) in [
            (10, false, false, 5, 1, 0),
            (11, false, false, 8, 0, 0),
            (20, true, true, 5, 1, 0),
            (21, true, true, 4, 0, 4),
        ] {
            let mut encounter = Encounter::killed_rat(1, Some(1))?;
            let runtime = &mut encounter.runtime;
            assert_eq!(
                runtime.record_echo_death(encounter.death).map_err(debug)?,
                EchoDeathEffect::SchedulePortal
            );
            assert!(
                runtime
                    .drive_echo_wardens(APPEARS, |_| true)
                    .map_err(debug)?
            );
            let plan = EchoRaidPlan::select(roll, completed, influenced, 4).map_err(debug)?;
            assert!(
                runtime
                    .activate_echo_portal_with_plan(
                        encounter.actor,
                        encounter.session,
                        encounter.death.occurrence,
                        APPEARS,
                        plan,
                    )
                    .map_err(debug)?
            );
            assert_eq!(runtime.echo_portals(APPEARS).count(), 0);

            for turn in 0..=8 {
                let due = APPEARS + turn * 400;
                runtime.drive_echo_wardens(due, |_| true).map_err(debug)?;
                let wave = runtime.visible_entities().creatures;
                let expected = usize::try_from(turn)? + 1 + wardens;
                assert_eq!(wave.len(), total.min(expected), "roll {roll}, turn {turn}");
            }
            let children = runtime.visible_entities().creatures;
            let mut actual_influenced = 0;
            let mut actual_wardens = 0;
            for child in children {
                assert_eq!(
                    runtime
                        .read_actor_position(child.actor)
                        .map_err(debug)?
                        .position(),
                    AT
                );
                actual_wardens +=
                    usize::from(runtime.echo_variant(child.actor) == Some(EchoVariant::Warden));
                actual_influenced += usize::from(matches!(
                    runtime
                        .companion_snapshot(child.actor)
                        .map_err(debug)?
                        .forge,
                    Some(ForgeCreature::Influenced(_))
                ));
            }
            assert_eq!(actual_wardens, wardens, "roll {roll}");
            assert_eq!(actual_influenced, influenced_total, "roll {roll}");

            // TibiaWiki Echo Raid (oldid 1211164), each child survives ten minutes.
            let expiry = APPEARS + 600_000;
            runtime
                .drive_echo_wardens(expiry - 1, |_| true)
                .map_err(debug)?;
            assert_eq!(runtime.visible_entities().creatures.len(), total);
            runtime
                .drive_echo_wardens(expiry, |_| true)
                .map_err(debug)?;
            assert_eq!(
                runtime.visible_entities().creatures.len(),
                total - 1 - wardens
            );
            runtime
                .drive_echo_wardens(expiry + 2_800, |_| true)
                .map_err(debug)?;
            assert!(runtime.visible_entities().creatures.is_empty());
        }
        Ok(())
    })
}

#[test]
fn warden_corpse_draws_cover_every_basic_scroll_and_catalyst() -> TestResult {
    use crate::gameplay_transport::echo_warden::drops::{warden_catalyst, warden_scroll};
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };

    on_owner_stack(|| {
        let encounter = Encounter::killed_rat(1, Some(1))?;
        let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                world,
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            );
        let table = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("active native gameplay")?
            .reward_table();
        let root = GameplayDecisionRoot::from_bytes(
            encounter.runtime.content_pin().server_artifact_digest(),
        );
        let mut scrolls_seen = [false; 24];
        let mut catalysts_seen = [false; 3];
        for serial in 1..=256_u128 {
            let occurrence = serial.to_be_bytes();
            let entropy = |label| {
                deterministic_decision_u64(
                    &root,
                    DecisionOccurrenceId::from_bytes(occurrence),
                    label,
                    0,
                )
                .map_err(debug)
            };
            // Crystal 201189f8, data-global/scripts/custom/echo_warden/ondroploot_echo_warden.lua:14-24.
            let index = usize::try_from(entropy("ECHO_WARDEN_SCROLL")? % 24)?;
            let scroll = 53_751 + u32::try_from(index)?;
            let actual = warden_scroll(&encounter.runtime, table, occurrence)
                .ok_or("basic scroll for Warden corpse")?;
            assert_eq!(
                actual.production_key,
                format!("oteryn:item.tibia.i{scroll}")
            );
            scrolls_seen[index] = true;

            // TibiaWiki Echo Warden (oldid 1196691) lists lesser, normal and greater catalysts.
            // The wiki gives no weights. This pins the admitted equal-weight policy.
            let index = usize::try_from(entropy("ECHO_WARDEN_CATALYST")? % 3)?;
            let catalyst = [54_266, 51_588, 51_589][index];
            let actual = warden_catalyst(&encounter.runtime, table, occurrence)
                .ok_or("catalyst for Warden corpse")?;
            assert_eq!(
                actual.production_key,
                format!("oteryn:item.tibia.i{catalyst}")
            );
            catalysts_seen[index] = true;
        }
        assert_eq!(scrolls_seen, [true; 24]);
        assert_eq!(catalysts_seen, [true; 3]);
        Ok(())
    })
}

#[test]
fn lost_warden_credit_reply_replays_the_receipt_without_crediting_a_stale_session() -> TestResult {
    use super::fixture::{Harness, fence, run};
    use crate::durability::bestiary_progress::BestiaryKillOccurrence;
    use crate::durability::character_forge_dust::read_forge_dust;
    use crate::durability::character_progression::CharacterProgressionError;
    use crate::foundation::ConnectionGeneration;

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    on_owner_stack(|| {
        run(async |admin| {
            let harness = Harness::create(admin, "f_w06_lost_credit", true).await?;
            let result: TestResult = async {
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
                let current = fence(1)?;
                let occurrence = BestiaryKillOccurrence::from_bytes(id(177)).map_err(debug)?;
                let mut stale = current;
                stale.connection_generation = ConnectionGeneration::new(99).map_err(debug)?;
                // Commit the original request and discard its response.
                let _ = harness.root.credit_echo_warden_kill(
                    &authority, &harness.node, current, occurrence, RAT, 1,
                ).await.map_err(debug)?;
                let replay = harness.root.credit_echo_warden_kill(
                    &authority, &harness.node, stale, occurrence, RAT, 1,
                ).await.map_err(debug)?;
                // Crystal 201189f8, src/io/iobestiary.cpp:422-445, tier-one Charm reward.
                assert_eq!((replay.first_species, replay.points, replay.replayed), (true, 2, true));
                let uncommitted = BestiaryKillOccurrence::from_bytes(id(178)).map_err(debug)?;
                assert!(matches!(
                    harness.root.credit_echo_warden_kill(
                        &authority, &harness.node, stale, uncommitted, RAT, 1,
                    ).await,
                    Err(CharacterProgressionError::AuthorityRejected)
                ));
                let receipts: Vec<(bool, i16)> = sqlx::query_as(
                    "SELECT first_species, charm_points FROM game_character_echo_warden_kill_receipts
                     WHERE character_id=encode($1,'hex')::uuid LIMIT 2",
                ).bind(current.character_id.as_bytes().as_slice()).fetch_all(&harness.pool).await?;
                assert_eq!(receipts, [(true, 2)]);
                let credits: Vec<i16> = sqlx::query_scalar(
                    "SELECT charm_points FROM game_character_echo_warden_rewards
                     WHERE character_id=encode($1,'hex')::uuid LIMIT 2",
                ).bind(current.character_id.as_bytes().as_slice()).fetch_all(&harness.pool).await?;
                assert_eq!(credits, [2]);
                let mut connection = harness.pool.acquire().await?;
                assert_eq!(
                    read_forge_dust(&mut connection, current.character_id)
                        .await.map_err(debug)?.balance(),
                    50,
                );
                Ok(())
            }.await;
            harness.cleanup().await?;
            result?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED lost_warden_credit_reply_replays_the_receipt_without_crediting_a_stale_session"
            );
            Ok(())
        })
    })
}

#[test]
fn ineligible_dragon_kill_with_winning_roll_creates_no_portal_or_charm_receipt() -> TestResult {
    use super::Dependencies;
    use super::fixture::{Harness, fence, run};
    use super::qengine_kill_stories_fixtures::{drain_deaths, queue_death};

    const DRAGON: &str = "oteryn:creature.dragon";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    on_owner_stack(|| {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "f_w06_ineligible_death", true, false)
                    .await?;
            let result: TestResult = async {
                super::prepare_current_session(&harness).await?;
                let mut expected = fence(1)?;
                let (current, _) = crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
                    .current_session_at(expected.game_session_id).await?;
                expected.character_lease_generation = current.current_character_lease().generation();
                let world = expected.runtime_scope.world_id();
                let (controller, activated) =
                    crate::content::native_gameplay::test_support::activated_with_loot_tables(
                        world,
                        Some(include_bytes!(
                            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                        )),
                    );
                let active = controller.active().ok_or("active generation")?;
                let native = active.native_gameplay().ok_or("native gameplay")?;
                // TibiaWiki Dragon, Bestiary difficulty Medium.
                assert_eq!(
                    native.reward_table().encounter_facts(DRAGON).and_then(|facts| facts.bestiary_stars),
                    Some(3)
                );
                let room = activated.qualified_room().clone();
                let pin = ChannelContentPin::from_activation(
                    world, activated.activation_sequence(),
                    activated.identity().server_artifact_digest(),
                    activated.identity().client_artifact_digest(),
                    activated.frame_binding().digest(),
                    room.map_revision_digest(),
                    (AT.x, AT.y, AT.floor),
                );
                let deps = Dependencies::with_content(pin.clone(), room, native.spell_book().clone())?;
                sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                    .bind(world.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
                    .execute(&harness.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
                    .bind(world.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
                    .bind(pin.activation_sequence().to_string()).bind(pin.server_artifact_digest().as_slice())
                    .bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice())
                    .execute(&harness.pool).await?;
                {
                    let mut runtime = deps.runtime.lock().await;
                    native.install_companion_policies(&mut runtime).map_err(debug)?;
                    runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
                    runtime.bind_attacker_lease(
                        deps.actor,
                        expected.game_session_id,
                        CharacterLease::new(
                            CharacterId::decode(expected.character_id.as_bytes()).map_err(debug)?,
                            expected.character_lease_generation,
                        ).map_err(debug)?,
                    ).map_err(debug)?;
                }
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
                let mut owner = deps.owner(&harness, &authority);
                owner.active_generation = Some(active);
                let queue = owner.states.attack.lock().await.kills().clone();
                queue.enable_qualification_echo_portal();
                let target = queue_death(&owner, &deps.admitted, DRAGON, 1).await?;
                {
                    let mut runtime = deps.runtime.lock().await;
                    assert_eq!(runtime.next_echo_due_ms(), None, "winning roll cannot bypass eligibility");
                    assert!(!runtime.drive_echo_wardens(owner.owner_now().get() / 1_000 + 30_000, |_| true).map_err(debug)?);
                    assert_eq!(runtime.echo_portals(owner.owner_now().get() / 1_000 + 30_000).count(), 0);
                }
                assert!(queue.has_session(expected.game_session_id));
                drain_deaths(&owner, &deps.admitted, &[target]).await?;
                let credited: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_character_echo_warden_kill_receipts
                     WHERE character_id=encode($1,'hex')::uuid)"
                ).bind(expected.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
                assert!(!credited);
                Ok(())
            }.await;
            harness.cleanup().await?;
            result?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED ineligible_dragon_kill_with_winning_roll_creates_no_portal_or_charm_receipt"
            );
            Ok(())
        })
    })
}

#[test]
fn warden_credit_captures_live_damagers_including_one_damage_and_excludes_fenced_leases()
-> TestResult {
    use crate::gameplay_transport::echo_warden::rewards::capture_recipients;

    on_owner_stack(|| {
        let mut encounter = Encounter::killed_rat(1, Some(1))?;
        assert_eq!(
            encounter
                .runtime
                .record_echo_death(encounter.death)
                .map_err(debug)?,
            EchoDeathEffect::SchedulePortal,
        );
        encounter
            .runtime
            .drive_echo_wardens(APPEARS, |_| true)
            .map_err(debug)?;
        assert!(encounter.enter(encounter.session, APPEARS).map_err(debug)?);
        let runtime = &mut encounter.runtime;
        runtime
            .drive_echo_wardens(APPEARS, |_| true)
            .map_err(debug)?;
        let warden = runtime
            .visible_entities()
            .creatures
            .iter()
            .find(|entry| runtime.echo_variant(entry.actor) == Some(EchoVariant::Warden))
            .ok_or("spawned Warden")?
            .actor;
        let health = runtime.companion_snapshot(warden).map_err(debug)?.health;
        let mut participants = Vec::new();
        for seed in [80, 82, 84] {
            let character = CharacterId::decode(&id(seed)).map_err(debug)?;
            let session = GameSessionId::decode(&id(seed + 1)).map_err(debug)?;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(character, 1).map_err(debug)?,
                )
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            participants.push((actor, session, character));
        }
        let one_damage = participants[0];
        let fenced = participants[1];
        let killer = (encounter.actor, encounter.session);
        for ((actor, session), (command, amount)) in [
            ((one_damage.0, one_damage.1), (1, 1)),
            ((fenced.0, fenced.1), (1, 2)),
            (killer, (2, health - 3)),
        ] {
            runtime
                .borrow_exact_actor_commit_at(APPEARS)
                .commit_damage_for_bound_attacker(
                    warden,
                    actor,
                    CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                    0,
                    OwnerDamageCommand {
                        target: RAT.as_bytes(),
                        occurrence: b"f-w06-warden-damager",
                        binding: b"f-w06-warden-damager-v1",
                        damage: amount,
                    },
                )
                .map_err(debug)?;
        }
        let transition = runtime.mint_transition_fence().map_err(debug)?;
        runtime
            .fence_player_writes(
                fenced.0,
                fenced.1,
                ChannelRuntimeV1::transition_fence(transition),
            )
            .map_err(debug)?;
        let shares = runtime
            .borrow_combat_death()
            .reward_damage_shares(warden)
            .map_err(debug)?;
        assert_eq!(shares.len(), 3);

        // Crystal 201189f8, data-global/scripts/custom/echo_warden/echo_warden_trigger.lua:13-39,47-55.
        // The Warden pays each damager, including minor contributors. Oteryn also proves their
        // current exact session lease when capturing credit.
        let captured = capture_recipients(runtime, 1, &shares);
        assert_eq!(captured.stars, 1);
        let actual = captured
            .recipients
            .iter()
            .map(|p| (p.character, p.session, p.lease_generation))
            .collect::<std::collections::BTreeSet<_>>();
        let killer_lease = runtime
            .bound_attacker_lease(killer.0, killer.1)
            .map_err(debug)?;
        assert_eq!(
            actual,
            std::collections::BTreeSet::from([
                (killer_lease.character_id(), killer.1, 1),
                (one_damage.2, one_damage.1, 1),
            ])
        );
        Ok(())
    })
}
