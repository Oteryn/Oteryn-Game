//! Fresh Premium player, pre-collected ghoul snacks, skeletal hands and half-eaten brains.
//! Only approaches between distant sites are arranged. No quest tracks are seeded.
use super::classic_quests_fixtures::{install_positions, talk};
use super::explorer_society_journey_fixtures::{allow_next_action, relocate};
use super::fixture::{Harness, debug, id, run};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::m39_bone_journey_fixtures::carried;
use super::quest_world_callbacks_fixtures::{input_item, local, offering, wire};
use super::stealth_ring_quest_journey_fixtures::{
    position as current_position, tile, use_placement,
};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, SessionContinuity,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    reward_callbacks,
    world_callbacks::{self, Offering, Position},
};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{
        StepDirection, StepDisposition, decode_step_result_profile, encode_step_intent,
    },
};
use std::{sync::Arc, time::Instant};

const NAME: &str = "drefia_journey";

#[test]
fn omrabas_to_brain_heater() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = scenario_thread::run_with_stack(NAME, 256 << 20, || {
        run(async |admin| {
            super::reset();
            let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
            scenario_thread::with_fixture(h, play).await
        })
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let callbacks = reward_callbacks::load()?;
    let mission = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(&format!("/gravedigger-of-drefia/{suffix}")))
            .ok_or("mission")
    };
    let first = mission("mission01")?;
    assert_eq!(first.minimum_level, Some(50));
    assert!(first.requires_premium);
    // Catalogue checks only for rewards beyond this slice (Fandom page 64410).
    for (suffix, key, count) in [
        ("mission51", "oteryn:item.tibia.i3030", 1),
        ("mission58", "oteryn:item.tibia.i3027", 3),
        ("mission76", "oteryn:item.tibia.i19136", 1),
    ] {
        let reward = mission(suffix)?.give.as_ref().ok_or("missing reward")?;
        assert_eq!((reward.item.as_str(), reward.count), (key, count));
    }
    assert_eq!(mission("mission26")?.experience, Some(1500));
    assert!(mission("mission76")?.completes);
    let placements: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00500-00999.json"
    ))?;
    let cell = &placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == first.npc)
        .ok_or("Omrabas")?["cell"];
    let npc_at = Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    };
    let start = Position {
        y: npc_at.y - 1,
        ..npc_at
    };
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

    let at = super::gravedigger_amphora_fixtures::AT;
    let world = super::source_world_crop::compiled_region(
        tile(at.x, at.y, -10),
        tile(start.x, start.y, start.floor),
        tile(start.x, start.y, start.floor),
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )
        .ok_or("Drefia combat room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
        8,
    )?;
    deps.combat_room = Some(room);
    native
        .install_companion_policies(deps.runtime.get_mut())
        .map_err(debug)?;
    let (consumer, clock, premium_pin, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &premium_pin.activation_id,
            premium_pin.switch_over_us,
            premium_pin.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(premium_pin),
        Some(h.root.clone()),
    );
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.premium_coordinator = Some(&premium);

    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[3, 4, 6, 11, 13, 15, 16, 17, 18, 25],
    )
    .ok_or("Drefia journey capabilities")?;
    let session = admitted.game_session_id;

    // Arrange a classed adventurer before first entry loads the live build and vitals.
    owner.admit_progression_session(&mut admitted).await;
    super::character_build_fixtures::initialize_build(&owner, session, "knight", 119).await?;
    super::qengine_outfit_stories_fixtures::earn_level(
        &owner,
        &admitted,
        &authority,
        first.minimum_level.ok_or("level")?,
    )
    .await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("admission transport")?;

    let actor = deps.actor;
    let (outcome, item_fence, position) =
        Box::pin(owner.initialize_first_entry(&request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    let position = position.ok_or("admission position")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "gameplay fence")?
        .ok_or("positioned session")?;
    assert!(owner.track_restored(session, actor, &position, fence));
    admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        first_entry: outcome,
        item_fence,
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            connection_generation: current.current_connection_generation().get(),
            ..SessionContinuity::FRESH
        },
        ..admitted
    };
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_premium(id(40), session);
    owner.admit_quest_session(&admitted).await;
    assert!(owner.session_premium_gate(session).await.premium_current());
    let [npc] = install_positions(&owner, &admitted, [first.npc.as_str()], [npc_at]).await?;
    let track = async |key: &str| -> TestResult<Option<i64>> {
        Ok(sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3").bind(id(41).as_slice()).bind(&first.quest).bind(key).fetch_optional(&h.pool).await?)
    };
    let stage = async |suffix: &str| -> TestResult<Option<i64>> {
        track(&mission(suffix)?.storage.last().ok_or("track")?.track).await
    };
    assert_eq!(stage("mission01").await?, None);
    talk(&mut owner, &admitted, npc, 601, "hi").await?;
    super::qengine_rewards_fixtures::talk_outcome(&mut owner, &mut admitted, npc, 602, "yes")
        .await?;
    assert_eq!(stage("mission01").await?, None);
    for (i, suffix) in ["mission02", "mission04"].into_iter().enumerate() {
        let [item] = mission(suffix)?.take.as_slice() else {
            return Err("single hand-in".into());
        };
        input_item(
            &owner,
            fence.item_fence(),
            &Offering {
                position: start,
                item: item.item.clone(),
                count: item.count,
            },
            80 + u64::try_from(i)?,
            true,
        )
        .await?;
    }
    assert_eq!(carried(h, 11467).await?, 2);
    assert_eq!(carried(h, 9647).await?, 2);
    for (i, suffix) in [
        "mission01",
        "mission02",
        "mission03",
        "mission04",
        "mission05",
    ]
    .into_iter()
    .enumerate()
    {
        let c = mission(suffix)?;
        let cmd = 603 + 2 * u64::try_from(i)?;
        let offer = talk(&mut owner, &admitted, npc, cmd, "mission").await?;
        let lines = if c.topic == 0 {
            offer
        } else {
            talk(&mut owner, &admitted, npc, cmd + 1, "yes").await?
        };
        assert_eq!(lines, c.reply, "{suffix}");
        assert_eq!(stage(suffix).await?, Some(1));
    }
    assert_eq!(carried(h, 11467).await?, 0);
    assert_eq!(carried(h, 9647).await?, 0);
    let world_rows = world_callbacks::load()?;
    let row = |name: &str| {
        world_rows
            .iter()
            .find(|c| c.quest == first.quest && c.key.ends_with(name))
            .ok_or("world callback")
    };
    assert_eq!(
        row("cast-incantation")?.achievements,
        ["oteryn:achievement/gravedigger"]
    );
    let join = mission("join-fragment")?;
    for (source, input) in [
        ("dig-torn-scroll", join.carried_item.as_ref()),
        ("crumpled-paper", join.carried_target.as_ref()),
    ] {
        let reward = row(source)?
            .effects
            .item_reward
            .as_ref()
            .ok_or("fragment input")?;
        assert_eq!(input, Some(&reward.item));
        assert!(
            join.take
                .iter()
                .any(|part| part.item == reward.item && part.count == 1)
        );
    }
    assert!(mission("mission72")?.take.is_empty());
    let fragment = join.give.as_ref().ok_or("joined fragment")?;
    assert_eq!(fragment.item, "oteryn:item.tibia.i18933");
    let [restored] = mission("mission73")?.take.as_slice() else {
        return Err("restore input".into());
    };
    assert_eq!(restored.item, fragment.item);
    assert_eq!(restored.count, 1);
    let report = mission("mission67")?;
    for shrine in ["4663", "4664", "4665", "4666"] {
        let mark = row(&format!("pyramid-{shrine}"))?
            .storage
            .last()
            .ok_or("shrine mark")?;
        assert!(
            report
                .requires
                .iter()
                .any(|r| r.track == mark.track && r.minimum == 1 && r.maximum == 1)
        );
    }
    let access = row("amphora-access")?;
    enter(&mut owner, &mut admitted, access, StepDirection::South).await?;
    relocate(&owner, &admitted, Position { y: at.y + 1, ..at }).await?;
    let found = &row("gravedigger-amphora")?
        .storage
        .last()
        .ok_or("heart")?
        .track;
    assert_eq!(track(found).await?, None);
    let amphora = tile(at.x, at.y, at.floor);
    for _ in 0..768 {
        use_placement(
            &mut owner,
            &mut admitted,
            amphora,
            2,
            UseDisposition::Committed,
        )
        .await?;
        if carried(h, 19077).await? == 1 {
            break;
        }
    }
    assert_eq!(track(found).await?, Some(1));
    assert_eq!(carried(h, 19077).await?, 1);
    use_placement(
        &mut owner,
        &mut admitted,
        amphora,
        2,
        UseDisposition::Rejected,
    )
    .await?;
    assert_eq!(track(found).await?, Some(1));
    assert_eq!(carried(h, 19077).await?, 1);
    relocate(&owner, &admitted, start).await?;
    talk(&mut owner, &admitted, npc, 620, "hi").await?;
    talk(&mut owner, &admitted, npc, 621, "mission").await?;
    assert_eq!(
        talk(&mut owner, &admitted, npc, 622, "yes").await?,
        mission("mission07")?.reply
    );
    assert_eq!(stage("mission07").await?, Some(1));
    assert_eq!(carried(h, 19077).await?, 0);
    assert_eq!(
        talk(&mut owner, &admitted, npc, 623, "mission").await?,
        mission("mission08")?.reply
    );
    assert_eq!(stage("mission08").await?, Some(1));

    let access = row("brain-access")?;
    let lab = enter(&mut owner, &mut admitted, access, StepDirection::North).await?;
    // Western half of the machine in region-z10-x128-y126.b3, action 4631.
    let heater = tile(lab.x, lab.y - 5, lab.floor);
    let brain = row("brain-heater")?;
    let heated = &brain.storage.last().ok_or("heated")?.track;
    let [parts] = brain.effects.carried_inputs.as_slice() else {
        return Err("heater inputs".into());
    };
    // Crystal 201189f8 actions_brain.lua:3-11. Offer one brain on each side
    // of the central altar. The current engine does not use those offerings.
    for (n, x) in [(83, lab.x - 2), (84, lab.x + 3)] {
        offering(
            &owner,
            fence.item_fence(),
            &Offering {
                position: Position {
                    x,
                    y: lab.y - 2,
                    ..lab
                },
                item: parts.item.clone(),
                count: 1,
            },
            n,
        )
        .await?;
    }
    assert_eq!(carried(h, 9659).await?, 0);
    super::desert_earned_route_fixtures::walk_to_adjacent(
        &mut owner,
        &mut admitted,
        local(Position {
            x: heater.x,
            y: heater.y,
            floor: heater.floor,
        }),
    )
    .await?;
    assert_eq!(track(heated).await?, None);
    use_placement(
        &mut owner,
        &mut admitted,
        heater,
        4,
        UseDisposition::Rejected,
    )
    .await?;
    assert_eq!(track(heated).await?, None);
    assert_eq!(carried(h, 19078).await?, 0);
    // Separately exercise the carried-input route with a second pair.
    input_item(
        &owner,
        fence.item_fence(),
        &Offering {
            position: lab,
            item: parts.item.clone(),
            count: parts.count,
        },
        82,
        true,
    )
    .await?;
    assert_eq!(carried(h, 9659).await?, 2);
    use_placement(
        &mut owner,
        &mut admitted,
        heater,
        4,
        UseDisposition::Committed,
    )
    .await?;
    assert_eq!(track(heated).await?, Some(1));
    assert_eq!(carried(h, 9659).await?, 0);
    assert_eq!(carried(h, 19078).await?, 1);
    relocate(&owner, &admitted, start).await?;
    talk(&mut owner, &admitted, npc, 630, "hi").await?;
    talk(&mut owner, &admitted, npc, 631, "mission").await?;
    assert_eq!(
        talk(&mut owner, &admitted, npc, 632, "yes").await?,
        mission("mission10")?.reply
    );
    assert_eq!(stage("mission10").await?, Some(1));
    assert_eq!(carried(h, 19078).await?, 0);
    assert_eq!(carried(h, 3032).await?, 2);
    super::qengine_rewards_fixtures::talk_outcome(&mut owner, &mut admitted, npc, 633, "yes")
        .await?;
    assert_eq!(carried(h, 3032).await?, 2);
    assert_eq!(stage("mission11").await?, None);
    Ok(())
}

async fn enter(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    access: &world_callbacks::Callback,
    direction: StepDirection,
) -> TestResult<Position> {
    // Each portal's refusal destination is the walkable tile just outside it.
    relocate(
        owner,
        admitted,
        access.failure_teleport.ok_or("portal approach")?,
    )
    .await?;
    allow_next_action(owner)?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, command, 1, encode_step_intent(direction)).await?;
    let result = decode_step_result_profile(
        &reply,
        admitted.continuity.selected_capabilities.contains(13),
        admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1),
    )
    .map_err(debug)?;
    assert_eq!(result.disposition, StepDisposition::Moved);
    let landing = access.teleport.ok_or("portal destination")?;
    assert_eq!(current_position(owner, *admitted).await?, local(landing));
    Ok(landing)
}
