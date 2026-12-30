//! Check the account gate independently, then run the retained combat and relog journey.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread,
    lone_medusa_journey_fixtures,
    quest_callbacks_fixtures::wire_use_targets_retained,
    quest_world_callbacks_fixtures::local,
    source_quest_rewards_fixtures::{free_account, premium_claim_snapshot},
};
use crate::content::world_reward_claims::bind_embedded_reward_claims;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{CommandStatus, world_object::UseDisposition};
use std::time::Instant;

const NAME: &str = "lone_medusa_premium_journey";

#[test]
fn lone_medusa_premium_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    scenario_thread::run_async(async |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        scenario_thread::with_fixture(h, refuse_free_account).await
    })?;
    scenario_thread::run(NAME, lone_medusa_journey_fixtures::journey)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn refuse_free_account(h: &Harness) -> TestResult {
    let records: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/definitions/quests-00000-00099.json"
    ))?;
    let quest = records["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|quest| quest["display_name"] == "Lone Medusa Quest")
        .ok_or("Lone Medusa definition")?;
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0, "premium":true})
    );
    let claim = quest["claims"][0]["key"].as_str().ok_or("bones claim")?;
    let cases = super::quest_catalogue_chests_fixtures::cases_including(|key| key == claim)?;
    let mut matches = cases.iter().filter(|case| case.claim == claim);
    let bones = matches.next().ok_or("bones placement")?;
    assert!(matches.next().is_none() && bones.servable);
    assert_eq!(
        (bones.root.as_str(), bones.quantity),
        ("oteryn:item.tibia.i3027", 4)
    );
    let (x, y, floor) = bones.position;
    let at = TilePos { x, y, floor };
    // Start in the cleared room southeast of the bones.
    let start = TilePos {
        x: x + 3,
        y: y + 2,
        floor,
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
    let world = super::source_world_crop::compiled_region(at, start, start, native)?;
    let report = bind_embedded_reward_claims(world.base().as_ref(), &|_| true)?;
    let bound = report
        .served
        .iter()
        .find(|row| row.key.as_str() == claim)
        .ok_or("bound bones")?;
    assert!(bound.requires_premium);
    let target =
        super::reward_journey_fixtures::object(&world, at, bones.appearance, Some(bones.unique))?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let entry = (i32::from(start.x), i32::from(start.y), -i16::from(floor));
    let room = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bones room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        world.map_revision_digest(),
        entry,
    );
    super::e2e_mkt_rows::record_activation(h, &pin).await?;
    let mut deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
    )?;
    deps.combat_room = Some(room);
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let free = free_account(h);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&free);
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[3, 4, 6, 11, 13, 15, 16, 17, 18, 25],
    )
    .ok_or("journey capabilities")?;
    super::reward_journey_fixtures::admit(&owner, &mut admitted, &request).await?;
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        !owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    super::desert_earned_route_fixtures::walk_to_adjacent(
        &mut owner,
        &mut admitted,
        local(Position { x, y, floor }),
    )
    .await?;
    let before = premium_claim_snapshot(h).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        wire_use_targets_retained(&owner, &mut admitted, &[(command, &target)]).await?,
        [(CommandStatus::Rejected, UseDisposition::Rejected)]
    );
    assert_eq!(premium_claim_snapshot(h).await?, before);

    // Change only entitlement to rule out a bad target, stale actor or inaccessible tile.
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        wire_use_targets_retained(&owner, &mut admitted, &[(command, &target)]).await?,
        [(CommandStatus::Accepted, UseDisposition::Committed)]
    );
    Ok(())
}
