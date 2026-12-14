use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures as world;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease};
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
use crate::gameplay_transport::kill_reward::DrainOutcome;
use crate::gameplay_transport::quest_callbacks::QuestToolUse;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader, world_callbacks::Position,
};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const QUEST: &str = "oteryn:quest.cradle_of_monsters";
const MOUNT: &str = "oteryn:content.mount.mutated_abomination_mount";
// Crystal 201189f data-global/world/world.otbm, in the Global reward room.
const LEVER: Position = Position {
    x: 33782,
    y: 32584,
    floor: -12,
};
const BOSS: Position = Position {
    x: 33845,
    y: 32591,
    floor: -12,
};
const LEVER_LOOK: u16 = 8911;
const LEVER_ORDINAL: u8 = 2;

#[test]
fn train5_completed_quest_mount_use_grants_once() -> TestResult {
    scenario(false)
}

#[test]
fn train5_completed_quest_mount_use_refuses_wrong_source() -> TestResult {
    scenario(true)
}

fn scenario(check_refusals: bool) -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("train5-cradle-mount", move || {
        run(async |admin| {
            let h = Harness::create_quest_reward(admin, "train5_cradle_mount", false).await?;
            let result = exercise(&h, check_refusals).await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })
}

async fn exercise(h: &Harness, check_refusals: bool) -> TestResult {
    super::reset();
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (generation, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let active = generation.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activated).await?;
    super::tutorial_vitals_fixture::native_asset_revisions(h, active).await?;

    // Build the same map on base and with the fix. Dispatch reads its production callback set.
    let mut crop = world::callback("alawars-vault-entrance")?;
    crop.selector.appearance = None;
    crop.teleport = None;
    let decoy = Position {
        y: LEVER.y + 1,
        ..LEVER
    };
    let bundle = world::world_cells(
        &crop,
        LEVER,
        LEVER_LOOK,
        LEVER_ORDINAL,
        &[(decoy, LEVER_LOOK)],
        &[],
        None,
        &[BOSS],
    )?;
    let cells = bundle
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = world::local(Position {
        x: LEVER.x - 1,
        ..LEVER
    });
    let binding = activated.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        activated.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        binding,
        bundle.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content(
        pin,
        activated.qualified_room().clone(),
        native.spell_book().clone(),
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await?
        .ok_or("quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;

    eprintln!("POSTGRES_DATABASE_READY train5_cradle_mount");
    let map = owner.bundle_map().ok_or("lab map")?;
    let target = |position: Position, ordinal: u8| -> TestResult<WorldObjectTarget> {
        let key = oteryn_world_bundle::bundle::placement_key(
            position.floor,
            position.x,
            position.y,
            ordinal,
        )
        .ok_or("lever placement")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        Ok(WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })
    };
    let lever = target(LEVER, LEVER_ORDINAL)?;
    let wrong = target(decoy, 1)?;
    let use_lever = async |target: &WorldObjectTarget, command_id, direct| {
        owner
            .use_quest_callback_with_tool(
                deps.actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id,
                    item_fence: admitted.item_fence,
                },
                map,
                target,
                QuestToolUse {
                    direct,
                    ..QuestToolUse::default()
                },
            )
            .await
    };
    if check_refusals {
        assert_eq!(
            use_lever(&lever, 1, false).await.map(|o| o.disposition),
            Some(UseDisposition::Rejected)
        );
        assert_eq!(grant_count(h).await?, (0, 0));
        *owner.states.world_gate.lock().map_err(debug)? = Default::default();
    }
    // Use the real source death queue and its fenced completion, with only
    // the arena geometry and the lethal damage supplied by the test.
    let arena_position = Position { x: BOSS.x - 1, ..BOSS };
    {
        let mut runtime = owner.runtime.lock().await;
        runtime.use_classic_creature_deaths().map_err(debug)?;
        native.install_companion_policies(&mut runtime).map_err(debug)?;
    }
    super::classic_quests_fixtures::travel(&owner, &admitted, arena_position).await?;
    super::questpc6_native_goals_fixtures::capture_origin(
        &owner,
        &admitted,
        "oteryn:creature.the_monster",
        world::local(BOSS),
        139,
        false,
    )
    .await?;
    assert_eq!(
        owner.drain_kill_rewards(admitted.game_session_id).await,
        DrainOutcome::Drained
    );
    let completed: bool = sqlx::query_scalar(
        "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states
         WHERE quest_key=$1",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert!(completed, "defeating The Monster completes the quest");
    owner.reload_quest_copy(admitted.game_session_id).await;
    super::classic_quests_fixtures::travel(
        &owner,
        &admitted,
        Position { x: LEVER.x - 1, ..LEVER },
    )
    .await?;
    if check_refusals {
        assert!(use_lever(&wrong, 2, false).await.is_none());
        assert!(use_lever(&lever, 3, true).await.is_none());
        assert_eq!(grant_count(h).await?, (0, 0));
    }
    assert_eq!(
        use_lever(&lever, 4, false).await.map(|o| o.disposition),
        Some(UseDisposition::Committed)
    );
    assert_eq!(grant_count(h).await?, (1, 1));
    let lever = target(LEVER, LEVER_ORDINAL)?;
    *owner.states.world_gate.lock().map_err(debug)? = Default::default();
    assert_eq!(
        use_lever(&lever, 4, false).await.map(|o| o.disposition),
        Some(UseDisposition::Committed)
    );
    *owner.states.world_gate.lock().map_err(debug)? = Default::default();
    let lever = target(LEVER, LEVER_ORDINAL)?;
    assert_eq!(
        use_lever(&lever, 5, false).await.map(|o| o.disposition),
        Some(UseDisposition::Rejected)
    );
    assert_eq!(grant_count(h).await?, (1, 1));

    let sees_mount = async |admitted: &_| -> TestResult<bool> {
        Ok(
            super::item_cosmetics_fixtures::positive::appearance(&owner, admitted)
                .await?
                .catalogue
                .mounts
                .iter()
                .any(|mount| mount == MOUNT),
        )
    };
    assert!(sees_mount(&admitted).await?);
    if !check_refusals {
        assert_eq!(
            owner.logout_session(admitted).await,
            crate::gameplay_transport::connection::LogoutReply::Result(
                oteryn_protocol_oteryn::logout::LogoutResult::Accepted
            )
        );
        let session = super::full_world_support::relogin(h).await?;
        let renewed = owner
            .current_quest_fence_durable(session)
            .await?
            .ok_or("successor fence")?;
        let lease = CharacterLease::new(
            CharacterId::decode(renewed.character_id.as_bytes()).map_err(debug)?,
            renewed.character_lease_generation,
        )
        .map_err(debug)?;
        let actor = {
            let mut runtime = owner.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(actor, start)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(actor, session, lease)
                .map_err(debug)?;
            actor
        };
        deps.initialize_player(&owner, actor, session).await;
        let mut successor = admitted;
        successor.game_session_id = session;
        successor.runtime_actor = Some(actor);
        successor.item_fence = Some(renewed.item_fence());
        assert!(sees_mount(&successor).await?);
    }
    Ok(())
}

async fn grant_count(h: &Harness) -> TestResult<(i64, i64)> {
    let key = oteryn_gameplay_quests::quest::reward_callbacks::mount_grant_key(MOUNT);
    Ok(sqlx::query_as("SELECT
        (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1 AND source_kind='quest'),
        (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1)")
        .bind(key).fetch_one(&h.pool).await?)
}
