#![allow(clippy::expect_used, clippy::unwrap_used)]

use super::fixture::{Harness, debug, id, run};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

use super::{TestResult, prepare_current_session};

use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FirstEntryOutcome, SessionContinuity,
};

use crate::gameplay_transport::kill_reward::DrainOutcome;

use oteryn_protocol_oteryn::attack::AttackIntentDisposition;

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use std::time::Duration;

use tokio::sync::Mutex;

use {
    crate::foundation::{
        ChannelId, ChannelRuntimeV1, GameSessionId, MovementLocalPosition, NodeId, WorldId,
    },
    oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
};

/// Thalom cells next to each other, neither in a protection zone.
const OPEN_PLAYER: MovementLocalPosition = MovementLocalPosition {
    x: 2,
    y: 11,
    floor: -7,
};

const OPEN_RAT: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 11,
    floor: -7,
};

/// One owner swing interval is far below this; every pass of the loop advances the owner clock
/// by it, so each `drain_auto_attacks` finds the next swing due.
const PASS: Duration = Duration::from_secs(3);

pub(super) use super::scenario_thread;

#[path = "kill_reward_e2e/melee.rs"]
mod melee;
use summer_settlement::qualify_summer_settlement;

pub(super) fn melee_scenario(lethal: bool) -> TestResult {
    scenario_with_creature_observed(
        None,
        false,
        None,
        false,
        false,
        false,
        (None, None, None),
        false,
        None,
        false,
        Some(lethal),
    )
}

pub(super) fn scenario() -> TestResult {
    scenario_with_decay(None)
}

pub(super) fn scenario_with_decay(reconcile: Option<bool>) -> TestResult {
    scenario_with_charms(reconcile, None)
}

type CharmSamples = Vec<(i64, u32)>;

type KillScenarioSettings<'a> = (
    Option<(&'a str, &'a mut CharmSamples)>,
    Option<oteryn_gameplay_content::content::BossPolicy>,
    Option<&'a str>,
);

async fn connection_back(owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>) {
    while owner.root.await_ready().await.is_err() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

pub(super) fn scenario_with_charms(
    reconcile: Option<bool>,
    charm: Option<(&str, &mut CharmSamples)>,
) -> TestResult {
    scenario_with_creature_charmed(
        reconcile,
        false,
        None,
        false,
        false,
        false,
        (charm, None, None),
    )
}

pub(super) fn scenario_with_capacity(reconcile: Option<bool>, capacity: bool) -> TestResult {
    scenario_with_creature(reconcile, capacity, None, false)
}

pub(super) fn scenario_with_creature(
    reconcile: Option<bool>,
    capacity: bool,
    radiant: Option<&str>,
    settle_radiant: bool,
) -> TestResult {
    scenario_with_creature_at_range(reconcile, capacity, radiant, settle_radiant, false, false)
}

pub(super) fn scenario_with_creature_at_range(
    reconcile: Option<bool>,
    capacity: bool,
    radiant: Option<&str>,
    settle_radiant: bool,
    ranged_spell: bool,
    elemental_area: bool,
) -> TestResult {
    scenario_with_creature_charmed(
        reconcile,
        capacity,
        radiant,
        settle_radiant,
        ranged_spell,
        elemental_area,
        (None, None, None),
    )
}

pub(super) fn scenario_with_creature_charmed(
    reconcile: Option<bool>,
    capacity: bool,
    radiant: Option<&str>,
    settle_radiant: bool,
    ranged_spell: bool,
    elemental_area: bool,
    settings: KillScenarioSettings<'_>,
) -> TestResult {
    scenario_with_creature_observed(
        reconcile.map(CorpseDecayCheck::Retirement),
        capacity,
        radiant,
        settle_radiant,
        ranged_spell,
        elemental_area,
        settings,
        false,
        None,
        false,
        None,
    )
}

pub(super) fn analyser_scenario() -> TestResult {
    scenario_with_creature_observed(
        None,
        false,
        None,
        false,
        false,
        false,
        (None, None, None),
        true,
        None,
        false,
        None,
    )
}

pub(super) fn dwarf_letter_scenario(creature: &str) -> TestResult {
    scenario_with_creature_observed(
        None,
        false,
        None,
        false,
        false,
        false,
        (None, None, None),
        false,
        Some(creature),
        false,
        None,
    )
}

#[path = "kill_reward_e2e_fixtures/corpse_delta.rs"]
mod corpse_delta;

pub(super) fn goblin_corpse_scenario() -> TestResult {
    scenario_with_creature_observed(
        None,
        false,
        None,
        false,
        false,
        false,
        (None, None, None),
        false,
        Some("oteryn:creature.goblin"),
        false,
        None,
    )
}

pub(super) fn scenario_with_blocked_bounty_read() -> TestResult {
    scenario_with_creature_observed(
        None,
        false,
        None,
        false,
        false,
        false,
        (None, None, None),
        false,
        None,
        true,
        None,
    )
}

type CorpseClientDriver =
    for<'a> fn(
        &'a Harness,
        &'a crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        i64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'a>>;

pub(super) fn scenario_with_client_decay(drive: CorpseClientDriver) -> TestResult {
    scenario_with_creature_observed(
        Some(CorpseDecayCheck::Client(drive)),
        false,
        None,
        false,
        false,
        false,
        (None, None, None),
        false,
        None,
        false,
        None,
    )
}

#[derive(Clone, Copy)]
enum CorpseDecayCheck {
    /// The background save is on. The experience and the corpse are in memory first.
    Listed(listed::End),
    LiveConditionTick,
    LogoutBlock {
        loot_corpse: bool,
    },
    RatTiming {
        held_at_due: bool,
    },
    RatTransform {
        drag: bool,
        successor: bool,
    },
    Retirement(bool),
    Client(CorpseClientDriver),
}

pub(super) fn scenario_with_logout_block(loot_corpse: bool) -> TestResult {
    scenario_with_creature_observed(
        Some(CorpseDecayCheck::LogoutBlock { loot_corpse }),
        false,
        None,
        false,
        false,
        false,
        (None, None, None),
        false,
        None,
        false,
        None,
    )
}

pub(super) fn scenario_with_listed_kill() -> TestResult {
    scenario_with_rat_check(CorpseDecayCheck::Listed(listed::End::Saved))
}

pub(super) fn scenario_with_lost_kill() -> TestResult {
    scenario_with_rat_check(CorpseDecayCheck::Listed(listed::End::Crashed))
}

pub(super) fn scenario_with_tool_on_unsaved_corpse() -> TestResult {
    scenario_with_rat_check(CorpseDecayCheck::Listed(listed::End::Used))
}

pub(super) fn scenario_with_kill_before_logout() -> TestResult {
    scenario_with_rat_check(CorpseDecayCheck::Listed(listed::End::Left))
}

#[path = "kill_reward_e2e/listed.rs"]
mod listed;

#[path = "kill_reward_e2e/logout_block.rs"]
mod logout_block;

pub(super) fn scenario_with_rat_transform() -> TestResult {
    scenario_with_rat_decay(false, false)
}

pub(super) fn scenario_with_rat_drag() -> TestResult {
    scenario_with_rat_decay(true, false)
}

pub(super) fn scenario_with_rat_successor() -> TestResult {
    scenario_with_rat_decay(true, true)
}

pub(super) fn scenario_with_rat_decay_timing(held_at_due: bool) -> TestResult {
    scenario_with_rat_check(CorpseDecayCheck::RatTiming { held_at_due })
}

fn scenario_with_rat_decay(drag: bool, successor: bool) -> TestResult {
    scenario_with_rat_check(CorpseDecayCheck::RatTransform { drag, successor })
}

pub(super) fn scenario_with_live_condition_tick() -> TestResult {
    scenario_with_rat_check(CorpseDecayCheck::LiveConditionTick)
}

fn scenario_with_rat_check(check: CorpseDecayCheck) -> TestResult {
    scenario_with_creature_observed(
        Some(check),
        false,
        None,
        false,
        false,
        false,
        (None, None, None),
        false,
        None,
        false,
        None,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "existing composed scenario options plus analyser observation"
)]
fn scenario_with_creature_observed(
    decay_check: Option<CorpseDecayCheck>,
    capacity: bool,
    radiant: Option<&str>,
    settle_radiant: bool,
    ranged_spell: bool,
    elemental_area: bool,
    settings: KillScenarioSettings<'_>,
    analyser: bool,
    letter_creature: Option<&str>,
    blocked_bounty_read: bool,
    melee_lethal: Option<bool>,
) -> TestResult {
    let client_loot = super::w22a_loot_fixtures::CLIENT_LOOT.get();
    let bundle = client_loot.is_some()
        || melee_lethal.is_some()
        || matches!(
            decay_check,
            Some(
                CorpseDecayCheck::RatTransform { .. }
                    | CorpseDecayCheck::RatTiming { .. }
                    | CorpseDecayCheck::LiveConditionTick
            )
        );
    let in_fixture_frame = |position: MovementLocalPosition| MovementLocalPosition {
        floor: if bundle {
            -position.floor
        } else {
            position.floor
        },
        ..position
    };
    let open_player = in_fixture_frame(OPEN_PLAYER);
    let open_rat = in_fixture_frame(OPEN_RAT);
    let (charm, boss_policy, daily_target) = settings;
    let observe_goblin = letter_creature == Some("oteryn:creature.goblin");
    let letter_creature = letter_creature.filter(|_| !observe_goblin);
    let holy_target =
        matches!(radiant, Some("paragon" | "templar")) && ranged_spell && !elemental_area;
    run(async |admin| {
        // The production generation, activated for the fixture's World on the Thalom source
        // world (its tiles carry the protection-zone flags the swing reads).
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let channel = ChannelId::decode(&id(43)).map_err(debug)?;
        let session = GameSessionId::decode(&id(50)).map_err(debug)?;
        let loot_tables = if let Some(creature) = letter_creature {
            Some(super::dwarf_letter_fixtures::force_letter_roll(creature)?)
        } else {
            super::scheduled_event_rates_fixtures::table_override()?
        };
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_custom_loot_tables(
                world,
                Some(include_bytes!(
                    "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
                loot_tables.as_deref(),
            );
        let harness =
            Harness::create_with_admission_seed(admin, "kill_reward_e2e", false, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        let active = controller.active().expect("activated generation");
        let native = active.native_gameplay().expect("native gameplay state");
        let entry_room = pin.qualified_room();
        let room = if bundle {
            // ITEM_MOVE needs the same bundle-backed coordinates as the corpse mint.
            let map = crate::map::spell_tiles::tests::movement_arena::world();
            entry_room
                .bundle_view(
                    map.movement_cells(entry_room.movement_cells())
                        .map_err(debug)?,
                    map.frame_binding_digest(world),
                    map.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: open_player.x,
                        y: open_player.y,
                        floor: open_player.floor,
                    },
                )
                .ok_or("combat bundle room")?
        } else {
            entry_room.clone()
        };
        // The Thalom entry start is a protection-zone cell, where no swing is legal: enter the
        // Channel on the open cell beside it instead (as the owner auto-attack tests do).
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (open_player.x, open_player.y, open_player.floor),
        );

        // ATTACK-2: the swing weapon is read from the equipment owner, which checks the
        // Channel's durably active Content against the pin (the activation `serve` records) and
        // needs its empty seed (as fresh admission leaves it; no item worn, so fists).
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric(20,0), NULL, $4, $5, $6)")
            .bind(id(42).as_slice())
            .bind(id(43).as_slice())
            .bind(pin.activation_sequence().to_string())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(room.frame_binding().digest().as_slice())
            .execute(&harness.pool)
            .await?;

        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            if ranged_spell {
                66
            } else if melee_lethal.is_some() || observe_goblin {
                3
            } else {
                2
            },
            channel_pin.clone(),
        )
        .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        // A2: the admitted session's Character lease bound to its slot, as first entry does; the
        // swing's attributed damage commit reads it.
        runtime
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    // The fresh session's current Character lease generation.
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let creature_key = radiant.map_or_else(
            || {
                if charm.is_some() {
                    "oteryn:creature.cave_rat"
                } else {
                    "oteryn:creature.rat"
                }
                .to_owned()
            },
            |name| format!("oteryn:creature.radiant_{name}"),
        );
        let creature_key = match melee_lethal {
            Some(true) => "oteryn:creature.cockroach".to_owned(),
            Some(false) => "oteryn:creature.cyclops".to_owned(),
            None if observe_goblin => "oteryn:creature.goblin".to_owned(),
            None => letter_creature.map_or(creature_key, str::to_owned),
        };
        let expected_xp = if daily_target == Some("creature") {
            10
        } else if settle_radiant || observe_goblin {
            native
                .reward_table()
                .row(&creature_key)
                .map_err(debug)?
                .xp_amount
                .get()
        } else {
            5
        };
        if settle_radiant {
            // Official balance override (tibia.com news 8935), content/creatures/official-balance.json.
            let exact = match radiant {
                Some("acolyte") => 37_245,
                Some("inquisitor") => 36_680,
                Some("paragon") => 39_301,
                Some("templar") => 39_008,
                Some("warden") => 40_160,
                Some("zealot") => 39_799,
                _ => return Err("unknown Summer Radiant".into()),
            };
            assert_eq!(expected_xp, exact, "{creature_key} exact native XP");
        }
        // The queued kill row carries the native XP; the fresh level-1 Character is then
        // awarded the Global low-level bonus of 100%.
        let queued_xp = expected_xp;
        // The event and the level-1 bonus each apply to the original share.
        let event_rates = oteryn_gameplay_foundation::scheduled_events::current_rates();
        let expected_xp = expected_xp + expected_xp * i64::from(event_rates.experience) / 100;
        if settle_radiant {
            // Select a positive real occurrence without changing a drop probability.
            // Roll back unused player reservations to advance the reusable creature
            // slot's generation (player slot 1, creature slot 2), then spawn and kill that actual native creature.
            let reward = native.reward_table().row(&creature_key).map_err(debug)?;
            let mut generation = None;
            for candidate in 1..=20_000 {
                let death = oteryn_gameplay_items::loot_plan::LootPlanDeathKey::new(
                    id(42),
                    id(43),
                    1,
                    2,
                    candidate,
                );
                let plan = oteryn_gameplay_items::loot_plan::plan_creature_loot(
                    death,
                    reward
                        .loot_table_ref
                        .as_ref()
                        .expect("physical reward table"),
                    &reward.loot_table,
                )?;
                if !plan.entries.is_empty() {
                    generation = Some(candidate);
                    break;
                }
            }
            for _ in 1..generation.ok_or("positive bounded native loot occurrence")? {
                let unused = runtime
                    .reserve_fresh_session(GameSessionId::decode(&id(245)).map_err(debug)?)
                    .map_err(debug)?;
                runtime
                    .rollback_definitely_uncommitted(unused)
                    .map_err(debug)?;
            }
        }
        if let Some(policy) = boss_policy {
            use crate::durability::boss_encounter::{BossClockClaim, BossClockKey};
            if matches!(
                policy,
                oteryn_gameplay_content::content::BossPolicy::AtReset { .. }
            ) {
                sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char(game_server_save_day(statement_timestamp()),'YYYY-MM'))")
                    .bind(id(42).as_slice()).bind([1u8;32].as_slice()).execute(&harness.pool).await?;
                sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
                    .bind(id(42).as_slice())
                    .execute(&harness.pool)
                    .await?;
            }
            sqlx::query("INSERT INTO game_boss_spawn_clocks VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'boss_spawn1_fixture:0',0,1,0,0,NULL)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
            use oteryn_world_bundle::spawn::{Creature, Direction, Period, Point, Source, Table};
            let table = Table {
                creatures: vec![Creature {
                    key: creature_key.clone(),
                    period: Period::All,
                }],
                sources: vec![Source {
                    key: "boss_spawn1_fixture".into(),
                    floor: 7,
                    x: 1,
                    y: 11,
                    points: vec![Point {
                        weight: None,
                        creature: 0,
                        x: 1,
                        y: 11,
                        direction: Direction::North,
                        respawn_ms: 0,
                        boss_policy: Some(policy),
                    }],
                }],
            };
            let boss_world = crate::map::boot::tests::door_world()?.with_spawns_for_test(table);
            let spawns = boss_world
                .boss_spawns()
                .into_iter()
                .map(
                    |(key, creature, (x, y, floor), policy)| crate::foundation::BossSpawn {
                        key,
                        creature,
                        position: MovementLocalPosition { x, y, floor },
                        policy,
                        actor: None,
                        cycle: 0,
                        pending_claim: false,
                    },
                )
                .collect();
            runtime.configure_boss_spawns(spawns).map_err(debug)?;
            let claim = harness
                .root
                .activate_boss_clock(
                    &authority,
                    &harness.node,
                    BossClockKey {
                        world,
                        channel,
                        spawn: "boss_spawn1_fixture:0".into(),
                    },
                    runtime.boss_spawns()[0].creature.clone(),
                    runtime.binding().scope_generation(),
                    policy,
                )
                .await?;
            let BossClockClaim::Claimed(clock) = claim else {
                return Err("DUE boss not claimed".into());
            };
            let before = runtime.read_actor_position(actor).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(before, open_rat)
                .map_err(debug)?;
            assert!(
                runtime
                    .realize_boss_spawn("boss_spawn1_fixture:0", clock.cycle)
                    .map_err(debug)?
                    .is_none(),
                "an occupied tile retains the committed claim"
            );
            assert!(runtime.boss_spawns()[0].pending_claim);
            let before = runtime.read_actor_position(actor).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(before, open_player)
                .map_err(debug)?;
            assert!(
                runtime
                    .realize_boss_spawn("boss_spawn1_fixture:0", clock.cycle)
                    .map_err(debug)?
                    .is_some()
            );
            assert!(
                runtime
                    .realize_boss_spawn("boss_spawn1_fixture:0", clock.cycle)
                    .is_err()
            );
        } else {
            runtime
                .realize_native_qualification_spawn(channel_pin, &creature_key, open_rat)
                .map_err(debug)?;
        }
        if ranged_spell {
            // Unrelated committed sessions must not turn the single target cast into
            // an oversized area roster. They have no spell state or attack eligibility.
            for tag in 100..164 {
                let extra_session = GameSessionId::decode(&id(tag)).map_err(debug)?;
                let reservation = runtime
                    .reserve_fresh_session(extra_session)
                    .map_err(debug)?;
                let extra = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .initialize_first_entry_position(extra)
                    .map_err(debug)?;
            }
        }
        if boss_policy.is_some() {
            let boss = runtime.boss_spawns()[0].actor.ok_or("boss actor")?;
            assert_eq!(
                runtime.creature_spawn_cell(boss),
                Some(open_rat),
                "boss AI retains its authored home without an ordinary respawn source"
            );
        }
        let rat = {
            let creature = runtime
                .visible_entities()
                .creatures
                .first()
                .copied()
                .expect("the rat is visible");
            EntityRef {
                identity: creature.actor.placement_identity(),
                generation: creature.generation,
            }
        };

        let door_content =
            crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
                .map_err(debug)?;
        let fence = super::fixture::fence(1)?;
        let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
            fence.runtime_scope,
            fence.scope_ownership_generation,
            door_content,
        );
        let door = crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            fence.runtime_scope,
            fence.scope_ownership_generation,
        )
        .map_err(debug)?;
        let descriptor = crate::native_admission_source::descriptor::ProducerDescriptor::new(
            "platform-test".into(),
            ("127.0.0.1".into(), 1),
            "source.test".into(),
            "source.test".into(),
            vec![rustls::pki_types::CertificateDer::from(
                include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec(),
            )],
            vec![rustls::pki_types::CertificateDer::from(
                include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec(),
            )],
            rustls::pki_types::PrivateKeyDer::try_from(
                include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der")
                    .to_vec(),
            )?,
        )
        .map_err(debug)?;
        let evidence =
            crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
        let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
        let achievements =
            crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
        let charms =
            crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
        let runtime = Mutex::new(runtime);
        let door = Mutex::new(door);
        let mut admitted = AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: Some(ControllerBinding {
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16])
                    .map_err(debug)?,
                account_id: id(40),
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        };
        let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
            root: &harness.root,
            character: &authority,
            holder: &harness.node,
            evidence: &evidence,
            world_id: world,
            channel_id: channel,
            // Gameplay-only fixture: it never admits through this owner, so the ADMIT0 binding
            // declares nothing and only has to be a valid Channel boot binding.
            required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                crate::foundation::RuntimeScopeRefV1::channel(world, channel),
                1,
                "policy-1",
                crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
            )
            .expect("an empty declared set binds"),
            runtime: &runtime,
            door: &door,
            spells: &spells,
            achievements: &achievements,
            imported_charms: &charms,
            room: &room,
        }.build();
        owner.active_generation = Some(active);
        if let Some(target) = daily_target {
            // Bootstrap the actual durable reset identity for this isolated source-world
            // reward scenario. Production's bundle boot already owns this row.
            let digest = room.map_revision_digest();
            sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'daily-boost-rewards',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char(game_server_save_day(statement_timestamp()),'YYYY-MM'))")
                .bind(world.as_bytes().as_slice()).bind(digest.as_slice()).execute(&harness.pool).await?;
            sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
                .bind(world.as_bytes().as_slice())
                .execute(&harness.pool)
                .await?;
            let selection = owner
                .root
                .prepare_daily_boost(
                    &authority,
                    &harness.node,
                    crate::durability::daily_boost::DailyBoostBinding {
                        scope: crate::foundation::RuntimeScopeRefV1::channel(world, channel),
                        generation: 1,
                        bundle: digest,
                        epoch: 0,
                    },
                    (
                        vec![if target == "creature" {
                            creature_key.clone()
                        } else {
                            "other creature".into()
                        }],
                        vec![if target == "boss" {
                            creature_key.clone()
                        } else {
                            "other boss".into()
                        }],
                    ),
                )
                .await
                .map_err(debug)?;
            owner
                .runtime
                .lock()
                .await
                .install_daily_boost(selection)
                .map_err(debug)?;
        }

        let check_logout_block = matches!(decay_check, Some(CorpseDecayCheck::LogoutBlock { .. }));
        owner.rooms = crate::gameplay_transport::SeamRooms::new(
            check_logout_block.then_some(&room),
            Some(&room),
        );
        // In the past, so the owner clock already stands well after the swing clock's origin.
        owner.clock_origin = std::time::Instant::now()
            .checked_sub(Duration::from_secs(60))
            .expect("a monotonic clock older than a minute");
        {
            let runtime = owner.runtime.lock().await;
            assert!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            vocation: crate::spell::Vocation::Monk,
                            // Level 50 overcomes the rat's defence and armor. A high-level
                            // attacker kills the real Radiant in bounded swings;
                            // its native HP, defence, loot and corpse facts stay unchanged.
                            level: if settle_radiant
                                || letter_creature.is_some()
                                || check_logout_block
                            {
                                1_000_000
                            } else if melee_lethal.is_some() {
                                200
                            } else if charm.is_some() {
                                30
                            } else if radiant == Some("templar") {
                                51 // Above the Wheel threshold for life-drain resistance below.
                            } else {
                                50
                            },
                            max_health: if ranged_spell {
                                // The first unblocked source cast is lethal, so this same
                                // real dispatch case also qualifies the death-owner handoff.
                                500
                            } else if radiant.is_some() {
                                1_000_000
                            } else {
                                185
                            },
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (3, 7_000_000),
                        owner.owner_now(),
                    )
                    .is_some()
            );
        }

        if elemental_area || holy_target {
            let mut runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            for (tag, position) in [
                (
                    100,
                    MovementLocalPosition {
                        x: if holy_target { 3 } else { 1 },
                        ..open_player
                    },
                ),
                (
                    101,
                    MovementLocalPosition {
                        x: 5,
                        ..open_player
                    },
                ),
            ] {
                let extra_session = GameSessionId::decode(&id(tag)).map_err(debug)?;
                let extra = runtime
                    .positioned_melee_census()
                    .map_err(debug)?
                    .into_iter()
                    .find(|(_, _, session)| *session == Some(extra_session))
                    .ok_or("extra player")?
                    .0;
                loop {
                    let before = runtime.read_actor_position(extra).map_err(debug)?;
                    let at = before.position();
                    if at == position {
                        break;
                    }
                    let next = MovementLocalPosition {
                        x: at.x + (position.x - at.x).signum(),
                        ..at
                    };
                    runtime
                        .borrow_movement_position()
                        .commit_cardinal(before, next)
                        .map_err(debug)?;
                }
                states
                    .initialize(
                        &runtime,
                        extra,
                        extra_session,
                        crate::spell::cast::CharacterCastFacts {
                            vocation: crate::spell::Vocation::Monk,
                            level: if radiant == Some("templar") {
                                51
                            } else {
                                crate::gameplay_transport::actor_spell::tests::FACTS.level
                            },
                            max_health: 500,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (3, 7_000_000),
                        owner.owner_now(),
                    )
                    .ok_or("extra spell state")?;
            }
            // A physical spell cannot qualify this test. Direct elemental protection is read
            // independently for both victims, while armor remains equipped throughout.
            for tag in [50, 100, 101] {
                let session = GameSessionId::decode(&id(tag)).map_err(debug)?;
                let target = runtime
                    .positioned_melee_census()
                    .map_err(debug)?
                    .into_iter()
                    .find(|(_, _, current)| *current == Some(session))
                    .ok_or("area player")?
                    .0;
                let state = states
                    .get_mut(&runtime, target, session)
                    .ok_or("area state")?;
                state.install_equipped_armor(5_000);
                state.install_equipped_physical_protection(Some(
                    crate::content::ReferenceRationalPercent {
                        numerator: 100,
                        denominator: 1,
                    },
                ));
                state.install_equipped_ice_protection(Some(
                    crate::content::ReferenceRationalPercent {
                        numerator: 100,
                        denominator: 1,
                    },
                ));
                if matches!(radiant, Some("paragon" | "templar")) {
                    if radiant == Some("templar") {
                        // The general monster owner now also executes its independent
                        // life-drain source. Isolate the holy/energy proof from that hit.
                        // Gem resistance caps at 30%; direct equipment protection
                        // isolates this source without changing the production cap.
                        state.install_equipped_element_protection(
                            crate::content::ReferenceResistanceKind::LifeDrain,
                            Some(crate::content::ReferenceRationalPercent {
                                numerator: 100,
                                denominator: 1,
                            }),
                        );
                    }
                    // Qualify the circle and holy independently despite both being scheduled.
                    state.install_equipped_energy_protection(Some(
                        crate::content::ReferenceRationalPercent {
                            numerator: 100,
                            denominator: 1,
                        },
                    ));
                    state.install_equipped_holy_protection(Some(
                        crate::content::ReferenceRationalPercent {
                            numerator: 100,
                            denominator: 1,
                        },
                    ));
                    state.install_equipped_fire_protection(Some(
                        crate::content::ReferenceRationalPercent {
                            numerator: 100,
                            denominator: 1,
                        },
                    ));
                }
            }
        }

        if elemental_area {
            let mut protected_cast = false;
            let mut damaged = false;
            for _ in 0..128 {
                {
                    let mut runtime = owner.runtime.lock().await;
                    let caster = runtime.visible_entities().creatures[0].actor;
                    let before = runtime.read_actor_position(caster).map_err(debug)?;
                    runtime
                        .borrow_movement_position()
                        .commit_creature_relocation(
                            caster,
                            before,
                            MovementLocalPosition { x: 0, ..open_rat },
                        )
                        .map_err(debug)?;
                }
                owner.drain_monster_melee().await;
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let census = runtime.positioned_melee_census().map_err(debug)?;
                let mut health = Vec::new();
                for tag in [50, 100, 101] {
                    let session = GameSessionId::decode(&id(tag)).map_err(debug)?;
                    let target = census
                        .iter()
                        .find(|(_, _, current)| *current == Some(session))
                        .ok_or("area player")?
                        .0;
                    health.push(
                        states
                            .get(&runtime, target, session)
                            .ok_or("area state")?
                            .vitals()
                            .health,
                    );
                }
                assert_eq!(health[2], 500, "outside the source circle");
                if !protected_cast
                    && states
                        .monster_spells
                        .casts
                        .iter()
                        .any(|cast| cast.entry == 1)
                {
                    assert_eq!(
                        health,
                        [500, 500, 500],
                        "current elemental protection blocks the first source cast"
                    );
                    // Keep all physical protection and armor; remove only the source element protection.
                    for tag in [50, 100] {
                        let session = GameSessionId::decode(&id(tag)).map_err(debug)?;
                        let target = census
                            .iter()
                            .find(|(_, _, current)| *current == Some(session))
                            .ok_or("area player")?
                            .0;
                        let state = states
                            .get_mut(&runtime, target, session)
                            .ok_or("area state")?;
                        if radiant == Some("paragon") {
                            // Ice protection stays installed and cannot block a fire hit.
                            state.install_equipped_fire_protection(None);
                        } else if radiant == Some("templar") {
                            state.install_equipped_energy_protection(None);
                        } else {
                            state.install_equipped_ice_protection(None);
                        }
                    }
                    protected_cast = true;
                } else if health[0] < 500 || health[1] < 500 {
                    assert!(protected_cast);
                    assert_eq!(
                        health,
                        [0, 0, 500],
                        "one elemental circle lethally hits both players through their physical armor"
                    );
                    for tag in [50, 100] {
                        let session = GameSessionId::decode(&id(tag)).map_err(debug)?;
                        let target = census
                            .iter()
                            .find(|(_, _, current)| *current == Some(session))
                            .ok_or("area player")?
                            .0;
                        assert!(states.player_death(&runtime, target, session).is_some());
                    }
                    damaged = true;
                    break;
                }
                drop(states);
                drop(runtime);
                owner.clock_origin = owner.clock_origin.checked_sub(PASS).ok_or("area clock")?;
            }
            assert!(
                damaged,
                "automatic source elemental circle must execute (protected cast {protected_cast})"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }

        if radiant.is_some() && !settle_radiant {
            let initial = {
                let runtime = owner.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .get(&runtime, actor, session)
                    .ok_or("player spell state")?
                    .vitals()
                    .health
            };
            let mut damaged = false;
            let mut gated_casts = 0;
            let mut last_sequence = None;
            if ranged_spell {
                let runtime = owner.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .get_mut(&runtime, actor, session)
                    .ok_or("player spell state")?
                    .install_equipped_armor(5_000);
            }
            for _ in 0..if ranged_spell { 128 } else { 32 } {
                if ranged_spell {
                    // A current position input to the real owner. Reposition before each
                    // pass so that native chase cannot turn this into a melee proof.
                    let mut runtime = owner.runtime.lock().await;
                    let target = runtime.visible_entities().creatures[0].actor;
                    let before = runtime.read_actor_position(target).map_err(debug)?;
                    runtime
                        .borrow_movement_position()
                        .commit_creature_relocation(
                            target,
                            before,
                            MovementLocalPosition { x: -2, ..open_rat },
                        )
                        .map_err(debug)?;
                }
                owner.drain_monster_melee().await;
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                // Source target changes are deterministic in the full content digest. Protect
                // every candidate for the two gate casts, then observe whichever is selected.
                let mut holy_players = Vec::new();
                if holy_target {
                    let census = runtime.positioned_melee_census().map_err(debug)?;
                    for tag in [50, 100, 101] {
                        let session = GameSessionId::decode(&id(tag)).map_err(debug)?;
                        let target = census
                            .iter()
                            .find(|(_, _, current)| *current == Some(session))
                            .ok_or("holy player")?
                            .0;
                        let vitals = states
                            .get(&runtime, target, session)
                            .ok_or("holy player state")?
                            .vitals();
                        holy_players.push((target, session, vitals));
                    }
                }
                let (actor, session) = holy_players
                    .iter()
                    .find(|(_, _, vitals)| vitals.health < initial)
                    .map_or((actor, session), |(actor, session, _)| (*actor, *session));
                let state = states
                    .get(&runtime, actor, session)
                    .ok_or("player spell state")?;
                let spell_sequence = states
                    .monster_spells
                    .casts
                    .iter()
                    .find(|cast| cast.entry == 2)
                    .map(|cast| cast.sequence);
                if ranged_spell
                    && gated_casts < 2
                    && spell_sequence.is_some()
                    && spell_sequence != last_sequence
                {
                    assert_eq!(
                        state.vitals().health,
                        initial,
                        "the real spell must meet its current equipment mitigation"
                    );
                    last_sequence = spell_sequence;
                    drop(states);
                    drop(runtime);
                    let runtime = owner.runtime.lock().await;
                    let mut states = owner.states.spell_states.lock().await;
                    let state = states
                        .get_mut(&runtime, actor, session)
                        .ok_or("player spell state")?;
                    if holy_target {
                        // Keep armor and all other protection. Only holy changes, for every
                        // current candidate, so retargeting cannot bypass a protected cast.
                        for (target, session, vitals) in &holy_players {
                            assert_eq!(vitals.health, initial, "protected holy candidate");
                            states
                                .get_mut(&runtime, *target, *session)
                                .ok_or("holy player state")?
                                .install_equipped_holy_protection((gated_casts == 0).then_some(
                                    crate::content::ReferenceRationalPercent {
                                        numerator: 100,
                                        denominator: 1,
                                    },
                                ));
                        }
                    } else {
                        state.install_equipped_armor(0);
                        state.install_equipped_physical_protection((gated_casts == 0).then_some(
                            crate::content::ReferenceRationalPercent {
                                numerator: 100,
                                denominator: 1,
                            },
                        ));
                    }
                    gated_casts += 1;
                    drop(states);
                    drop(runtime);
                    owner.clock_origin =
                        owner.clock_origin.checked_sub(PASS).ok_or("attack clock")?;
                    continue;
                }
                if state.vitals().health < initial {
                    damaged = true;
                    if ranged_spell {
                        assert_eq!(
                            gated_casts, 2,
                            "both equipment gates precede the positive cast"
                        );
                        assert_eq!(state.vitals().health, 0, "the source cast is lethal");
                        if holy_target {
                            assert_eq!(state.equipped_armor(), 5_000);
                            assert!(state.equipped_physical_protection().is_some());
                            assert!(state.equipped_ice_protection().is_some());
                            assert!(state.equipped_fire_protection().is_some());
                            assert!(state.equipped_energy_protection().is_some());
                            for (bystander, _, vitals) in &holy_players {
                                if *bystander != actor {
                                    assert_eq!(
                                        vitals.health, 500,
                                        "holy target spell leaves other current players unchanged"
                                    );
                                }
                            }
                        }
                        assert!(
                            states.player_death(&runtime, actor, session).is_some(),
                            "the real player death owner retains its occurrence"
                        );
                        let target = runtime.visible_entities().creatures[0].actor;
                        let from = runtime
                            .read_actor_position(target)
                            .map_err(debug)?
                            .position();
                        let to = runtime
                            .read_actor_position(actor)
                            .map_err(debug)?
                            .position();
                        assert!(
                            from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) > 1,
                            "the damaging automatic cast must land outside melee range"
                        );
                        assert!(
                            !states.monster_spells.casts.is_empty(),
                            "the existing damage-spell owner consumed an actual scheduled proposal"
                        );
                    }
                    // A repeated owner call inside the same think window cannot apply the
                    // source attack twice. All content and attack schedules are unmodified.
                    let after = state.vitals();
                    drop(states);
                    drop(runtime);
                    owner.drain_monster_melee().await;
                    let runtime = owner.runtime.lock().await;
                    let states = owner.states.spell_states.lock().await;
                    assert_eq!(
                        states
                            .get(&runtime, actor, session)
                            .ok_or("player spell state")?
                            .vitals(),
                        after
                    );
                    for (target, session, before) in &holy_players {
                        assert_eq!(
                            states
                                .get(&runtime, *target, *session)
                                .ok_or("holy player state")?
                                .vitals(),
                            *before,
                            "repeated dispatch preserves every holy candidate's vitals"
                        );
                    }
                    break;
                }
                drop(states);
                drop(runtime);
                owner.clock_origin = owner.clock_origin.checked_sub(PASS).ok_or("attack clock")?;
            }
            assert!(
                damaged,
                "{creature_key} must execute a real damaging attack"
            );
            assert_eq!(xp_receipts(&harness).await?, 0);
            assert_eq!(corpse_receipts(&harness).await?, 0);
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }

        // ARCH-PROGRESSION-SOURCE-0 §1.5: the session's progression binding, formed by the
        // production admission step from the Character root's stored revisions.
        owner.admit_progression_session(&mut admitted).await;
        if letter_creature.is_some()
            || matches!(
                decay_check,
                Some(
                    CorpseDecayCheck::Client(_)
                        | CorpseDecayCheck::RatTransform {
                            successor: true,
                            ..
                        }
                        | CorpseDecayCheck::LogoutBlock { loot_corpse: true }
                )
            )
        {
            super::item_look_fixtures::seed_main_backpack(&harness, &[]).await?;
        }
        if analyser {
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
                    &[10],
                )
                .ok_or("analyser negotiation")?;
            assert!(admitted.continuity.selected_capabilities.contains(10));
            assert_eq!(owner.analyser_snapshot(admitted).await, Some(false));
        }
        assert!(
            owner.progression_binding(session).is_some(),
            "the fresh Character's session binds the generation's progression"
        );
        assert_eq!(xp_receipts(&harness).await?, 0);

        if boss_policy.is_some() {
            owner
                .boss_spawn_pass(&mut std::collections::BTreeMap::new())
                .await
                .map_err(debug)?;
        }
        if let Some(lethal) = melee_lethal {
            let result = melee::qualify(&owner, &harness, admitted, rat, lethal).await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }
        if blocked_bounty_read {
            use crate::gameplay_transport::connection::FreshAdmissionAuthority;

            let (target_actor, initial_health) = {
                let runtime = owner.runtime.lock().await;
                let creature = runtime
                    .visible_entities()
                    .creatures
                    .first()
                    .ok_or("rat actor missing")?
                    .actor;
                (creature, runtime.live_creature_health(creature))
            };
            assert!(initial_health.is_some());
            assert_eq!(corpse_receipts(&harness).await?, 0);
            assert_eq!(
                owner.attack_target(actor, session, 1, Some(rat)).await,
                AttackIntentDisposition::Ok
            );

            // Keep the independent bonus reader blocked while physical swings are due.
            let mut blocker = harness.pool.begin().await?;
            sqlx::query("LOCK TABLE game_character_task_boards IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *blocker)
                .await?;
            assert!(owner.bounty_talisman_for_session(session).await.is_err());
            let mut damaged = false;
            let mut dead = false;
            for _ in 0..30 {
                assert!(owner.tick_combat(actor, session).await.is_some());
                let health = owner
                    .runtime
                    .lock()
                    .await
                    .live_creature_health(target_actor);
                // The swing draws follow the content digest: one hit can take the whole health.
                damaged |= health.is_none_or(|hp| Some(hp) < initial_health);
                dead = health.is_none();
                if dead {
                    break;
                }
                owner.clock_origin = owner.clock_origin.checked_sub(PASS).ok_or("clock origin")?;
            }
            blocker.rollback().await?;
            assert!(
                damaged,
                "accepted attack dealt no damage during 90 seconds of owner time"
            );
            assert!(dead, "target remained alive after 90 seconds of owner time");
            // Settlement also uses this table. Recover any holder retired by its
            // own timeout before testing that the queued death mints a corpse.
            let mut drains = 0;
            while corpse_receipts(&harness).await? == 0 {
                drains += 1;
                assert!(drains < 8, "the queued death mints a corpse");
                owner.root.maintain_ready_once().await.map_err(debug)?;
                assert!(owner.tick_combat(actor, session).await.is_some());
            }
            assert_eq!(corpse_receipts(&harness).await?, 1);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        // The target is held (attacking state), then the real owner pass swings until the rat
        // dies; each pass is one swing interval later on the owner clock.
        {
            let runtime = owner.runtime.lock().await;
            let now = if charm.is_some() {
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(60_000_000)
            } else {
                owner.owner_now()
            };
            assert_eq!(
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&room),
                    actor,
                    session,
                    now,
                    Some(rat),
                    1
                ),
                AttackIntentDisposition::Ok
            );
        }
        if let Some((charm, samples)) = charm {
            eprintln!("POSTGRES_STARTED CHARM-WIRE-1 combat assignment={charm}");
            use crate::domain::charm::{BestiaryRaceKey, CharmKey, CharmStage};
            use crate::durability::charm_state::{CharacterCharmState, CombatCharmState};
            let (rat_actor, maximum) = {
                let mut runtime = owner.runtime.lock().await;
                // The Forge population may choose the rat on its first tick, which raises its
                // health. That tick runs here, so the first turn starts from the final health.
                runtime
                    .drive_spawn_respawns(59_000_000, |_, _| false)
                    .map_err(debug)?;
                let rat_actor = runtime.visible_entities().creatures[0].actor;
                (
                    rat_actor,
                    runtime
                        .companion_snapshot(rat_actor)
                        .map_err(debug)?
                        .maximum_health,
                )
            };
            if charm.is_empty() {
                let runtime = owner.runtime.lock().await;
                assert!(
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .charm_state(&runtime, actor, session)
                        .is_none(),
                    "regression requires a missing snapshot"
                );
            }
            if !charm.is_empty() {
                let key = CharmKey::new(format!("oteryn:charm.{charm}")).map_err(debug)?;
                let state = CharacterCharmState {
                    unlocks: [(key.clone(), CharmStage::new(3).map_err(debug)?)].into(),
                    assignments: [(
                        key,
                        BestiaryRaceKey::new("oteryn:creature.cave_rat").map_err(debug)?,
                    )]
                    .into(),
                };
                let runtime = owner.runtime.lock().await;
                assert!(owner.states.spell_states.lock().await.install_charm_state(
                    &runtime,
                    actor,
                    session,
                    CombatCharmState::new(
                        crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
                        state
                    )
                ));
            }
            // Compare identical semantic turns across all four assignments. Real
            // database latency must not change attack scheduling or draw ordinals.
            for turn in 0..256 {
                let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                    60_000_000 + turn * 3_000_000,
                );
                {
                    let mut runtime = owner.runtime.lock().await;
                    // Keep the real rat alive so the same attack lineage exercises many draws.
                    runtime
                        .set_test_creature_health(rat_actor, maximum)
                        .map_err(debug)?;
                    let mut states = owner.states.spell_states.lock().await;
                    let state = states
                        .get_mut(&runtime, actor, session)
                        .ok_or("player state")?;
                    state.restore_saved_vitals(state.facts.max_health, state.facts.max_mana);
                    // A stronger hit may drop the rat to its flee health. Hold it in every
                    // arm, so that each arm attacks the same adjacent target on each turn.
                    if states.monster_melee.creature_ai.state(rat_actor).is_none() {
                        let policy = runtime
                            .companion_snapshot(rat_actor)
                            .map_err(debug)?
                            .state
                            .policy;
                        let creature = crate::content::ProjectV2DefinitionRef {
                            family: crate::content::ProjectV2Family::Creature,
                            key: policy.definition_key.clone(),
                            revision: policy.definition_revision.clone(),
                        };
                        states
                            .monster_melee
                            .creature_ai
                            .admit_native_creature(
                                &runtime,
                                native,
                                rat_actor,
                                &creature,
                                now.get(),
                            )
                            .map_err(debug)?;
                    }
                    assert!(
                        states
                            .monster_melee
                            .creature_ai
                            .apply_fatal_hold(rat_actor, now.get() + 3_000_000)
                    );
                }
                // A swing gives way while the last pass still hands its connection back, which
                // would shift every later draw of this arm.
                connection_back(&owner).await;
                owner.refresh_attack_weapon_at(actor, session, now).await;
                connection_back(&owner).await;
                owner.drain_auto_attacks_at(now).await;
                connection_back(&owner).await;
                owner.drain_monster_melee_at(now).await;
                let runtime = owner.runtime.lock().await;
                let outgoing =
                    maximum - i64::try_from(runtime.live_creature_health(rat_actor).unwrap_or(0))?;
                let states = owner.states.spell_states.lock().await;
                let player = states.get(&runtime, actor, session).ok_or("player state")?;
                samples.push((outgoing, player.facts.max_health - player.vitals().health));
                drop(states);
                drop(runtime);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        super::w22a_loot_fixtures::before_kill(&owner, &harness, actor, session).await?;
        let mut corpse_observer = if observe_goblin {
            let observer = {
                let mut runtime = owner.runtime.lock().await;
                let observer_session = GameSessionId::decode(&id(100)).map_err(debug)?;
                let reservation = runtime
                    .reserve_fresh_session(observer_session)
                    .map_err(debug)?;
                let observer = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .initialize_first_entry_position(observer)
                    .map_err(debug)?;
                observer
            };
            Some(corpse_delta::Observer::new(&owner, observer).await?)
        } else {
            None
        };
        let mut swings = 0;
        let lethal_swing_at = loop {
            // ATTACK-2: the swing weapon (here fists) is read from the equipment owner first.
            owner.refresh_attack_weapon(actor, session).await;
            let now = owner.owner_now();
            if check_logout_block {
                owner.drain_auto_attacks_at(now).await;
            } else {
                owner.drain_auto_attacks().await;
            }
            let queued = owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session);
            if queued {
                if check_logout_block {
                    assert_eq!(swings, 0, "the logout block case uses one aggression");
                }
                break now;
            }
            if let Some(creature) = letter_creature {
                let runtime = owner.runtime.lock().await;
                if runtime.visible_entities().creatures.is_empty() {
                    return Err(
                        format!("{creature}: lethal auto-attack queued no Letter reward").into(),
                    );
                }
            }
            swings += 1;
            assert!(swings < 64, "{creature_key} dies to auto-attack swings");
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(PASS)
                .expect("a monotonic clock older than the passes");
        };
        let mut daily_expected_loot = None;
        if let Some(target) = daily_target {
            let attack = owner.states.attack.lock().await;
            let crate::gameplay_transport::kill_reward::TakeOutcome::Taken(taken) =
                attack.kills().take(session, 2)
            else {
                return Err("daily boosted kill".into());
            };
            let entry = taken.entry().ok_or("daily entry")?;
            assert_eq!(
                entry.row.as_ref().expect("reward row").xp_amount.get(),
                queued_xp
            );
            let death = entry.facts.death;
            let plan = oteryn_gameplay_items::loot_plan::plan_creature_loot(
                oteryn_gameplay_items::loot_plan::LootPlanDeathKey::new(
                    *death.world_id().as_bytes(),
                    *death.channel_id().expect("Channel fixture").as_bytes(),
                    death.scope_ownership_generation().get(),
                    death.actor_local_id(),
                    death.actor_local_generation(),
                ),
                entry
                    .row
                    .as_ref()
                    .expect("reward row")
                    .loot_table_ref
                    .as_ref()
                    .expect("physical reward table"),
                &entry.row.as_ref().expect("reward row").loot_table,
            )
            .map_err(debug)?;
            daily_expected_loot = Some(
                plan.entries
                    .into_iter()
                    .map(|e| (e.item.production_key, i64::from(e.quantity)))
                    .collect::<Vec<_>>(),
            );

            match (
                target,
                entry.row.as_ref().expect("reward row").loot_table.algorithm,
            ) {
                (
                    "creature",
                    crate::combat::LootSelectionAlgorithm::DailyBoosted { extra_rolls: 1, .. },
                ) => {}
                (
                    "boss",
                    crate::combat::LootSelectionAlgorithm::DailyBoosted {
                        extra_rolls: 2 | 3, ..
                    },
                ) => {}
                ("other", crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm) => {}
                _ => return Err("daily boost affected wrong race".into()),
            }
            drop(taken);
        }
        if event_rates.loot != oteryn_gameplay_foundation::scheduled_events::NEUTRAL_RATE {
            // W05d: the settle rolls the queued table with each drop chance scaled by the event
            // loot rate, so the corpse is the plan of that scaled table.
            let attack = owner.states.attack.lock().await;
            let crate::gameplay_transport::kill_reward::TakeOutcome::Taken(taken) =
                attack.kills().take(session, 2)
            else {
                return Err("event-rated kill".into());
            };
            let entry = taken.entry().ok_or("event entry")?;
            let row = entry.row.as_ref().ok_or("reward row")?;
            let mut table = row.loot_table.clone();
            // Crystal 201189f8 `data/libs/functions/functions.lua:68-70`: the configured loot
            // multiplier changes the effective chance used by the real death-reward drain.
            oteryn_gameplay_items::loot_plan::apply_configured_loot_rate(
                &mut table,
                event_rates.loot,
            );
            super::scheduled_event_rates_fixtures::expected(
                &mut table,
                &row.loot_table,
                event_rates.loot,
            );
            let raised = table != row.loot_table;
            assert!(
                raised,
                "the event loot rate changes a drop chance of {creature_key}"
            );
            let death = entry.facts.death;
            let plan = |table| {
                oteryn_gameplay_items::loot_plan::plan_creature_loot(
                    oteryn_gameplay_items::loot_plan::LootPlanDeathKey::new(
                        *death.world_id().as_bytes(),
                        *death.channel_id().expect("Channel fixture").as_bytes(),
                        death.scope_ownership_generation().get(),
                        death.actor_local_id(),
                        death.actor_local_generation(),
                    ),
                    row.loot_table_ref.as_ref().expect("physical reward table"),
                    table,
                )
                .map(|plan| {
                    plan.entries
                        .into_iter()
                        .map(|e| (e.item.production_key, i64::from(e.quantity)))
                        .collect::<Vec<_>>()
                })
                .map_err(debug)
            };
            let scaled = plan(&table)?;
            assert_ne!(
                scaled,
                plan(&row.loot_table)?,
                "the event loot rate changes this kill's corpse"
            );
            daily_expected_loot = Some(scaled);
            drop(taken);
        }
        if let Some(observer) = &mut corpse_observer {
            observer.assert_pending(&owner).await?;
        }
        // No durable rewards exist before the reward drain.
        assert_eq!(xp_receipts(&harness).await?, 0);
        assert_eq!(corpse_receipts(&harness).await?, 0);

        let replay =
            if analyser || settle_radiant || boss_policy.is_some() || daily_target.is_some() {
                let attack = owner.states.attack.lock().await;
                let crate::gameplay_transport::kill_reward::TakeOutcome::Taken(taken) =
                    attack.kills().take(session, 2)
                else {
                    return Err("queued real kill".into());
                };
                let entry = taken.entry().ok_or("captured kill")?;
                let replay = (entry.facts, entry.target, entry.activity_observed_at);
                taken.requeue();
                Some(replay)
            } else {
                None
            };
        if boss_policy.is_some() {
            let held =
                crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())
                    .map_err(debug)?;
            assert!(
                !owner
                    .boss_spawn_pass(&mut std::collections::BTreeMap::new())
                    .await
                    .map_err(debug)?,
                "holder contention defers the pass before transaction start"
            );
            owner.runtime.lock().await.owner_fence().map_err(debug)?;
            // Drop returns the sole holder in a spawned task. Await its observed return
            // so immediate Deferred retries cannot starve that task on this runtime.
            held.run(|_, _| Box::pin(async { Ok(()) }))
                .await
                .map_err(debug)?;
        }
        let boss_death_lower = if boss_policy.is_some() {
            Some(
                sqlx::query_scalar::<_, i64>(
                    "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
                )
                .fetch_one(&harness.pool)
                .await?,
            )
        } else {
            None
        };
        let listed = match decay_check {
            Some(CorpseDecayCheck::Listed(end)) => Some(end),
            _ => None,
        };
        let mut bodies = Vec::new();
        if listed.is_some() {
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                harness.root.clone(),
            )
            .current_session_at(session)
            .await?
            .0;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
            owner
                .open_list(true)
                .await
                .ok_or("one list for one Channel")?;
            bodies = listed::bodies(&owner, actor).await?;
        }
        let statistics = match listed {
            Some(_) => Some(listed::count_statistics(&mut owner)?),
            None => None,
        };
        super::w22a_loot_fixtures::prepare_first_reward_drain(&owner, &harness, session, rat)
            .await?;
        let mut drains = 0;
        while owner.drain_kill_rewards(session).await != DrainOutcome::Drained {
            drains += 1;
            assert!(drains < 8, "the queued kill settles");
            // A deferral for want of an idle root connection (the pass `held` above went back
            // to the pool) only records ready demand; run the window before the next drain.
            owner.root.maintain_ready_once().await.map_err(debug)?;
        }
        assert!(
            !owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session),
            "the settled kill leaves the queue"
        );

        if let Some(creature) = letter_creature {
            super::dwarf_letter_fixtures::loot_letter(&owner, &admitted, &harness, creature)
                .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }

        if let Some(end) = listed {
            let statistics = statistics.ok_or("the statistics")?;
            listed::assert_counted(&owner, &statistics, &creature_key)?;
            let body = (actor, bodies);
            listed::qualify(&owner, &harness, body, expected_xp, admitted, end).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        // XP: exactly one committed receipt for the native amount on the fenced Character.
        assert_eq!(xp_receipts(&harness).await?, 1);
        let experience: i64 =
            sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(experience, expected_xp);
        if matches!(
            super::w22a_loot_fixtures::CASE.get(),
            Some(super::w22a_loot_fixtures::Case::FlatExhausted)
        ) {
            assert_eq!(corpse_receipts(&harness).await?, 0);
            super::w22a_loot_fixtures::qualify(&mut owner, &harness).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        // Corpse: one materialized corpse minted for this Character's kill, and its loot rows
        // are children of that very corpse.
        assert_eq!(corpse_receipts(&harness).await?, 1);
        if let Some(observer) = &mut corpse_observer {
            let reward = native.reward_table().row(&creature_key).map_err(debug)?;
            let body = reward
                .corpse_item
                .as_ref()
                .ok_or("native Goblin corpse definition")?;
            observer.assert_committed(&owner, &harness, body).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let children: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_corpse_container_entries e \
             JOIN game_item_mint_receipts r ON r.item_instance_id = e.parent_item_instance_id",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert!(
            children >= 1,
            "{creature_key} commits a positive native loot plan"
        );
        super::w22a_loot_fixtures::open_with_busy_holder(&owner, actor).await?;

        let mut analyser_facts = Vec::new();
        if analyser {
            use oteryn_protocol_oteryn::analyser::{
                AnalyserFact, AnalyserImpact, decode_analyser_facts,
            };
            let facts = &mut analyser_facts;
            while let Some(payload) = owner.analyser_next(admitted).await {
                facts.extend(decode_analyser_facts(&payload).map_err(debug)?);
            }
            assert_eq!(
                facts
                    .iter()
                    .filter(|fact| matches!(fact, AnalyserFact::Kill { .. }))
                    .count(),
                1
            );
            let xp: u64 = facts
                .iter()
                .filter_map(|fact| match fact {
                    AnalyserFact::Experience { gained, .. } => Some(*gained),
                    _ => None,
                })
                .sum();
            assert_eq!(xp, u64::try_from(experience)?);
            let raw: i64 =
                sqlx::query_scalar("SELECT base_xp FROM game_party_kill_xp_receipts LIMIT 1")
                    .fetch_one(&harness.pool)
                    .await?;
            assert!(facts.iter().any(|fact| matches!(fact, AnalyserFact::Experience { raw: reported, .. } if *reported == u64::try_from(raw).unwrap_or(0))));
            assert!(
                facts
                    .iter()
                    .any(|fact| matches!(fact, AnalyserFact::Experience { raw, .. } if *raw > 0))
            );
            assert!(
                facts.iter().any(|fact| matches!(
                    fact,
                    AnalyserFact::Impact(AnalyserImpact::Damage { .. })
                ))
            );
            let loot_count: usize = facts
                .iter()
                .filter_map(|fact| match fact {
                    AnalyserFact::KillLoot { corpse_items, .. } => Some(corpse_items.len()),
                    _ => None,
                })
                .sum();
            assert_eq!(loot_count, usize::try_from(children)?);
            let expected_gold: i64 = sqlx::query_scalar("SELECT COALESCE(sum(i.quantity * CASE i.definition_production_key WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100 WHEN 'oteryn:item.tibia.i3043' THEN 10000 ELSE 0 END),0)::bigint FROM game_item_corpse_container_entries e JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id").fetch_one(&harness.pool).await?;
            let gold: u64 = facts
                .iter()
                .filter_map(|fact| match fact {
                    AnalyserFact::KillLoot { gold, .. } => Some(*gold),
                    _ => None,
                })
                .sum();
            assert_eq!(gold, u64::try_from(expected_gold)?);
            assert!(owner.analyser_next(admitted).await.is_none());
        }
        super::w22a_loot_fixtures::qualify(&mut owner, &harness).await?;
        if let Some(expected) = client_loot {
            if !matches!(
                super::w22a_loot_fixtures::CASE.get(),
                Some(
                    super::w22a_loot_fixtures::Case::DuplexOn
                        | super::w22a_loot_fixtures::Case::DuplexOnlineSpent
                )
            ) {
                super::item_look_fixtures::seed_main_backpack(&harness, &[]).await?;
            }
            super::w22a_loot_fixtures::client_corpse(&owner, &harness, admitted, expected).await?;
        }
        if let Some(expected) = daily_expected_loot {
            let actual: Vec<(String,i64)> = sqlx::query_as("SELECT i.definition_production_key,i.quantity FROM game_item_corpse_container_entries e JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id JOIN game_item_mint_receipts r ON r.item_instance_id=i.item_instance_id ORDER BY r.draw_ordinal LIMIT 17").fetch_all(&harness.pool).await?;
            assert_eq!(
                actual, expected,
                "daily loot rolls reach durable Item quantities"
            );
            super::scheduled_event_rates_fixtures::verify(&actual);
        }

        assert!(
            !analyser || replay.is_some(),
            "analyser scenario must exercise the replay"
        );
        if let Some((facts, target, observed)) = replay {
            {
                let mut runtime = owner.runtime.lock().await;
                let attack = owner.states.attack.lock().await;
                let states = owner.states.spell_states.lock().await;
                crate::gameplay_transport::kill_reward::record_creature_kill(
                    &mut runtime,
                    crate::gameplay_transport::kill_reward::KillSink {
                        prey: analyser.then_some(&states),
                        activity: &[],
                        queue: attack.kills(),
                        rewards: native.reward_table(),
                        charms: None,
                    },
                    target,
                    facts.principal,
                    facts.death_at_ms,
                    observed,
                );
                assert!(
                    attack.kills().has_session(session),
                    "the same committed kill is replayed through the router"
                );
            }
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
            assert_eq!(xp_receipts(&harness).await?, 1);
            assert_eq!(corpse_receipts(&harness).await?, 1);
            let replay_children: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_corpse_container_entries")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(
                replay_children, children,
                "kill replay never duplicates loot"
            );
            if analyser {
                assert!(
                    owner.analyser_next(admitted).await.is_none(),
                    "retry emits no new facts"
                );
                assert_eq!(
                    analyser_facts
                        .iter()
                        .filter(|fact| matches!(
                            fact,
                            oteryn_protocol_oteryn::analyser::AnalyserFact::Kill { .. }
                        ))
                        .count(),
                    1,
                    "Kill count stays one after replay with the live producer enabled"
                );
                eprintln!("S_ANALYSER_LIVE_REPLAY_PASS kills=1 retry_facts=0");
            }
        }
        if settle_radiant {
            qualify_summer_settlement(
                &mut owner,
                &harness,
                &creature_key,
                expected_xp,
                children,
                matches!(decay_check, Some(CorpseDecayCheck::Retirement(true))),
                replay
                    .map(|(_, target, _)| target)
                    .ok_or("real captured kill")?,
            )
            .await?;
        }
        if let Some(policy) = boss_policy {
            let row: (String,i16,Option<i64>,Option<String>) = sqlx::query_as("SELECT cycle::text,state,due_at,owner_generation::text FROM game_boss_spawn_clocks WHERE spawn_key='boss_spawn1_fixture:0'")
                .fetch_one(&harness.pool).await?;
            assert_eq!(row.0, "1", "one committed death despite reward replay");
            assert!(row.3.is_none());
            match policy {
                oteryn_gameplay_content::content::BossPolicy::Respawn { min_s, max_s } => {
                    assert_eq!(row.1, 1);
                    let now: i64 = sqlx::query_scalar(
                        "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
                    )
                    .fetch_one(&harness.pool)
                    .await?;
                    assert!(
                        (boss_death_lower.ok_or("death lower bound")? + (min_s as i64) * 1000
                            ..=now + (max_s as i64) * 1000)
                            .contains(&row.2.ok_or("due time")?)
                    );
                }
                oteryn_gameplay_content::content::BossPolicy::AtReset { .. } => {
                    assert_eq!(row.1, 3);
                    assert!(row.2.is_none());
                }
            }
        }
        let children = if capacity {
            super::summer_corpse_capacity_fixtures::qualify(&mut owner, &harness).await?
        } else {
            children
        };
        let decay = match decay_check.filter(|_| !settle_radiant) {
            Some(CorpseDecayCheck::LiveConditionTick) => {
                super::corpse_decay_fixtures::qualify_live_condition_tick(
                    &owner, &harness, actor, session,
                )
                .await
            }
            Some(CorpseDecayCheck::RatTiming { held_at_due }) => {
                super::corpse_decay_fixtures::qualify_transform_timing(
                    &owner,
                    &harness,
                    held_at_due,
                )
                .await
            }
            Some(CorpseDecayCheck::LogoutBlock { loot_corpse }) => {
                logout_block::qualify(&owner, admitted, lethal_swing_at.get(), loot_corpse).await
            }
            Some(CorpseDecayCheck::RatTransform { drag, successor }) => {
                let (current, _) =
                    crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                        harness.root.clone(),
                    )
                    .current_session_at(session)
                    .await?;
                let item_fence = crate::gameplay_transport::item_fence_of(current)
                    .ok_or("Rat floor move item fence")?;
                super::corpse_decay_fixtures::qualify_first_transform(
                    &mut owner,
                    &harness,
                    actor,
                    crate::gameplay_transport::connection::UseCommand {
                        game_session_id: session,
                        command_id: 1000,
                        item_fence: Some(item_fence),
                    },
                    if drag { Some(open_player) } else { None },
                    successor,
                )
                .await
            }
            Some(CorpseDecayCheck::Client(drive)) => {
                use crate::gameplay_transport::capabilities::SelectedCapabilities;
                use crate::gameplay_transport::connection::FreshAdmissionAuthority;

                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    harness.root.clone(),
                )
                .current_session_at(session)
                .await?
                .0;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6])
                        .ok_or("corpse client capabilities")?;
                assert!(admitted.continuity.selected_capabilities.contains(4));
                drive(&harness, &owner, admitted, children).await
            }
            Some(CorpseDecayCheck::Retirement(reconcile)) => {
                if !reconcile && !capacity && creature_key == "oteryn:creature.rat" {
                    let (current, _) =
                        crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                            harness.root.clone(),
                        )
                        .current_session_at(session)
                        .await?;
                    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                    super::corpse_decay_fixtures::open_fresh_rat_while_holder_returns(
                        &owner, admitted, children,
                    )
                    .await?;
                }
                super::corpse_decay_fixtures::qualify(&mut owner, &harness, children, reconcile)
                    .await
                    .map_err(|error| format!("corpse decay qualification: {error}").into())
            }
            // It ended above.
            Some(CorpseDecayCheck::Listed(_)) | None => Ok(()),
        };

        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        decay
    })
}

async fn xp_receipts(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_character_xp_receipts")
            .fetch_one(&harness.pool)
            .await?,
    )
}

async fn corpse_receipts(harness: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_item_mint_receipts WHERE loot_purpose_key = $1 \
         AND materialized_at IS NOT NULL",
    )
    .bind(crate::durability::item_mint::CORPSE_MATERIALIZATION_PURPOSE_KEY)
    .fetch_one(&harness.pool)
    .await?)
}

#[path = "kill_reward_e2e/summer_settlement.rs"]
pub(super) mod summer_settlement;
