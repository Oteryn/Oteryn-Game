//! From the Dark Trails kill credit through both balance-based addon grants.
//! Premium, an empty backpack and travel are arranged. Doubleday supplies the
//! survey equipment and every vote. Rathleton ballot history is not checked.
use super::classic_quest_native_fixtures::walkable;
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::quest_collect_owed_fixtures::{move_item, receipts, track};
use super::quest_world_callbacks_fixtures::callback;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    item_move::{LoopMoveResult, LoopTarget},
    item_view::ItemKey,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    item_view::WorldTilePosition,
    world_object::{UseDisposition, UseIntent, UseTarget},
    world_spatial_entities::EntityRef,
};

#[test]
fn shargon_to_both_addons() -> TestResult {
    let start = std::time::Instant::now();
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "glooth-engineer",
        256 << 20,
        move || {
            run(async move |admin| {
                // Ezebeth's addon rows check the owned outfit, which needs a stored character sex.
                let h = Harness::create_appearance(admin, "quest_routes").await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result?;
                eprintln!(
                    "POSTGRES_CASE_COMPLETED glooth-engineer duration={:?}",
                    start.elapsed()
                );
                Ok(())
            })
        },
    )
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

async fn scenario(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;

    let content = generation.native_gameplay().ok_or("native")?;
    let root = callback("oramond/native-roots-1")?
        .selector
        .native
        .ok_or("root")?;
    let start = Position {
        y: root.position.y + 1,
        ..root.position
    };
    let end = callback("oramond/survey-detector")?
        .effects
        .survey
        .clone()
        .ok_or("detector")?
        .areas[1]
        .max;
    let map = super::source_world_crop::compile_regions(
        tile(Position {
            x: start.x.min(end.x),
            y: start.y.min(end.y),
            floor: end.floor,
        }),
        tile(Position {
            x: start.x.max(end.x),
            y: start.y.max(end.y),
            floor: start.floor,
        }),
        tile(start),
        content,
        |d| d.x == start.x && d.y == start.y && d.floor == start.floor,
    )?;
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    owner.quest_catalogue = Some(std::sync::Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    assert_eq!(at(&owner, &admitted).await?, start);
    let o = &mut owner;
    let a = &mut admitted;

    content
        .install_companion_policies(&mut *o.runtime.lock().await)
        .map_err(debug)?;
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let reward = |name: &str| {
        callbacks
            .iter()
            .find(|r| r.key.ends_with(&format!("/l3-glooth-engineer-{name}")))
            .ok_or("reward")
    };
    let base = reward("base")?;
    let first = reward("first-low")?;
    let second = reward("second-after-first")?;
    let [ezebeth, doubleday] = install(o, a, [&base.npc, "oteryn:npc.doubleday"]).await?;
    let encounter = callback("boss-fight-death-priest-shargon")?
        .effects
        .encounter
        .clone()
        .ok_or("encounter")?;
    super::creature_death_fixtures::death(o, a, &encounter.monsters[0].creature, 70_000).await?;
    assert_eq!(track(h, &base.requires[0].track).await?, 1);
    talk(o, a, ezebeth, 100, "hi").await?;
    let dialogue = oteryn_gameplay_quests::quest::dark_trails::load()?;
    assert_eq!(base.reply, dialogue.replies["source-only:ezebeth:82"].lines);
    assert_eq!(talk(o, a, ezebeth, 101, "outfit").await?, base.reply);
    assert_eq!(track(h, &base.storage[0].track).await?, 1);
    assert_eq!(
        talk(o, a, ezebeth, 102, "outfit").await?,
        dialogue.replies["source-only:ezebeth:88"].lines
    );
    assert_eq!(receipts(h, &base.key, None).await?, 1);
    talk_expecting(
        o,
        a,
        ezebeth,
        103,
        "addon",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(receipts(h, &first.key, None).await?, 0);
    let outfit = base.outfit.as_ref().ok_or("outfit")?;
    let mut expected = vec![outfit.grant_key(0)];
    assert_eq!(unlocks(h).await?, expected);
    let votes = &first.requires[1];
    let final_votes = &second.requires[1];
    assert_eq!(votes.track, final_votes.track);
    assert_eq!((votes.minimum, final_votes.minimum), (3, 6));
    for vote in 1..=u64::try_from(final_votes.minimum)? {
        let cmd = vote * 100 + 100;
        say(
            o,
            a,
            doubleday,
            cmd,
            &["hi", "experiment", "yes", "probe", "yes", "bye"],
        )
        .await?;
        survey(o, a, h, cmd + 10).await?;
        relocate(o, a, start).await?;
        say(
            o,
            a,
            doubleday,
            cmd + 20,
            &[
                "hi", "probe", "exchange", "2", "yes", "exchange", "1", "yes", "bye",
            ],
        )
        .await?;
        assert_eq!(track(h, &votes.track).await?, i64::try_from(vote)?);
        let (row, addon) = match vote {
            3 => (first, 1),
            6 => (second, 2),
            _ => continue,
        };
        talk(o, a, ezebeth, cmd + 30, "hi").await?;
        let reply = if addon == 1 {
            "source-only:ezebeth:100"
        } else {
            "source-only:ezebeth:94"
        };
        assert_eq!(row.reply, dialogue.replies[reply].lines);
        assert_eq!(talk(o, a, ezebeth, cmd + 31, "addon").await?, row.reply);
        assert_eq!(track(h, &row.storage[0].track).await?, 1);
        assert_eq!(receipts(h, &row.key, None).await?, 1);
        expected.push(outfit.grant_key(addon));
        assert_eq!(unlocks(h).await?, expected);
        assert_eq!(
            track(h, &second.storage[1].track).await?,
            i64::from(addon == 2)
        );
    }
    talk_expecting(
        o,
        a,
        ezebeth,
        900,
        "addon",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(unlocks(h).await?, expected);
    assert_eq!(receipts(h, &second.key, None).await?, 1);
    let completed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(&second.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completed, 1);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(&second.achievement)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(count, 1);
    Ok(())
}

async fn unlocks(h: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT unlock_key FROM game_account_appearance_unlocks WHERE unlock_key LIKE 'oteryn:outfit.%/quest-grant/%' ORDER BY unlock_key").fetch_all(&h.pool).await?)
}

async fn instance(h: &Harness, item: &str) -> TestResult<[u8; 16]> {
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances
         WHERE item_instance_id IN (SELECT item FROM game_quest_callback_carried(encode($2,'hex')::uuid,encode($3,'hex')::uuid)) AND lifecycle=1 AND definition_production_key=$1 LIMIT 1",
    )
    .bind(item)
    .bind(id(41).as_slice()).bind(id(42).as_slice()).fetch_one(&h.pool)
    .await?;
    bytes.try_into().map_err(|_| "item uuid".into())
}

async fn say(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    npc: EntityRef,
    first: u64,
    words: &[&str],
) -> TestResult {
    for (command, word) in (first..).zip(words) {
        talk(o, a, npc, command, word).await?;
    }
    Ok(())
}

async fn relocate(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    pos: Position,
) -> TestResult {
    super::l6_native_signs_fixtures::relocate(
        o,
        a.runtime_actor.ok_or("actor")?,
        a.game_session_id,
        pos,
    )
    .await
}

async fn drop_target(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult<LoopTarget> {
    let pos = at(o, a).await?;
    Ok(LoopTarget::Ground(WorldTilePosition {
        x: pos.x.into(),
        y: pos.y.into(),
        floor: pos.floor.into(),
    }))
}

async fn survey(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
    cmd: u64,
) -> TestResult {
    let detector = callback("oramond/survey-detector")?;
    let tool = detector.effects.survey.as_ref().ok_or("survey")?;
    let area = tool.areas[1];
    let mission = "oteryn:quest-progress/quest/u10_50/oramond_quest/probing/mission";
    assert_eq!(track(h, mission).await?, 1);
    let site = |target: Option<i64>| {
        (0..area.size())
            .map(|i| area.position(i))
            .find(|&pos| target.is_none_or(|t| tool.detects(t, pos)) && walkable(o, pos))
            .ok_or("survey floor")
    };
    relocate(o, a, site(None)?).await?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let use_item = async |source, command_id| -> TestResult<UseDisposition> {
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        };
        let command = UseCommand {
            game_session_id: a.game_session_id,
            command_id,
            item_fence: a.item_fence,
        };
        Ok(o.use_carried_quest_item(
            actor,
            command,
            &intent,
            Some(ItemKey::Instance(source)),
            None,
            None,
            false,
        )
        .await
        .map_err(debug)?
        .ok_or("survey use")?
        .disposition)
    };
    let probe = instance(
        h,
        &callback("oramond/survey-probe")?
            .effects
            .survey
            .clone()
            .ok_or("probe")?
            .item,
    )
    .await?;
    assert_eq!(use_item(probe, cmd).await?, UseDisposition::Rejected);
    assert_eq!(
        use_item(instance(h, &tool.item).await?, cmd + 1).await?,
        UseDisposition::Committed
    );
    let target = track(h, &tool.target_track).await?;
    assert!(target > 0);
    relocate(o, a, site(Some(target))?).await?;
    assert_eq!(
        move_item(
            o,
            actor,
            a.item_fence.ok_or("fence")?,
            cmd + 2,
            probe,
            drop_target(o, a).await?
        )
        .await,
        LoopMoveResult::Committed
    );
    assert_eq!(use_item(probe, cmd + 3).await?, UseDisposition::Committed);
    assert_eq!(track(h, mission).await?, 2);
    assert_eq!(track(h, &tool.target_track).await?, 0);
    Ok(())
}
