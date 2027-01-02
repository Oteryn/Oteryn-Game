//! Free character, travel between the two cauldrons, purchased ingredients and
//! event time prepared for the journey.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug, id},
    l6_paradox_native_fixtures::step,
    m39_bone_journey_fixtures::{carried, stage},
    quest_world_callbacks_fixtures::{self as world, scenario::quest_npc_scenario},
    questpc8_authored_programmes_fixtures::{object_target, use_target},
    questpc8_mystery_geometry_fixtures::arrive,
    tibia_tales_fixtures::use_tool_at,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{SeamRooms, connection::UseCommand, quest_collections};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    authored_bindings::Trigger,
    bewitched, loader,
    world_callbacks::{self, Offering, Position},
};
use oteryn_protocol_oteryn::{quest_log::CAPABILITY_QUEST_LOG_V1, world_object::UseDisposition};
use std::{sync::Arc, time::Instant};

#[test]
fn survey_collections_donations_defence_and_reward() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "bewitched",
        256 << 20,
        || {
            quest_npc_scenario(entry()?, None, false, 64, |owner, a, h| {
                Box::pin(play(owner, a, h))
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED bewitched duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn entry() -> TestResult<Position> {
    world::callback("m01b/bewitched/s1/entry")?
        .selector
        .position
        .ok_or_else(|| "survey".into())
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn install(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    origin: Position,
    sites: &[Position],
) -> TestResult {
    let start = world::local(origin);
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let map = super::qc_pinned_world::crop(native, origin, sites)?;
    let (_, activated) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        a.world_id,
        "content-1",
    )?;
    let generation = owner.active_generation.ok_or("generation")?;
    assert_eq!(
        generation.identity().server_artifact_digest(),
        activated.identity().server_artifact_digest()
    );
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("Bewitched room")?;
    let pin = ChannelContentPin::from_activation(
        a.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        a.world_id,
        a.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(a.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    assert_eq!(Some(actor), a.runtime_actor);
    runtime
        .initialize_pinned_test_position(actor, start)
        .map_err(debug)?;
    owner.rooms = SeamRooms::owned(Arc::new(room), true);
    owner.movement_cells = Arc::new(cells).into();
    *owner.runtime.lock().await = runtime;

    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let mut runtime = owner.runtime.lock().await;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    runtime
        .bind_attacker_lease(
            actor,
            a.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?.content,
        )
        .ok_or("journal")?,
    );
    let catalogue = loaded.catalogue();
    let quest = catalogue
        .authored_bindings()
        .and_then(|b| b.quests.iter().find(|q| q.quest == bewitched::QUEST))
        .ok_or("recipe")?;
    let [fangs, wood, ward, kill, restart, finish] = quest.stages.as_slice() else {
        return Err("Bewitched stages".into());
    };
    let (
        Trigger::Collect { collection: fangs },
        Trigger::Collect { collection: wood },
        Trigger::StepIn { callback: ward },
        Trigger::Kill { counter },
        Trigger::MapUse { callback: restart },
        Trigger::MapUse { callback: finish },
    ) = (
        &fangs.trigger,
        &wood.trigger,
        &ward.trigger,
        &kill.trigger,
        &restart.trigger,
        &finish.trigger,
    )
    else {
        return Err("Bewitched triggers".into());
    };
    let rewards = oteryn_gameplay_quests::quest::reward_callbacks::offered_rows(catalogue)?;
    let potion = rewards
        .iter()
        .find(|c| c.quest == quest.quest && c.keywords.iter().any(|k| k == "mana potion"))
        .ok_or("Minzy potion")?;
    let placement =
        super::npc_placement_fixtures::published(&potion.npc)?.ok_or("Minzy placement")?;
    let mut minzy: Position = serde_json::from_value(placement["cell"].clone())?;
    minzy.floor = -minzy.floor;
    let survey = entry()?;
    let gate = ward.selector.position.ok_or("ward")?;
    let approach = Position {
        y: gate.y - 1,
        ..gate
    };
    let report = finish.selector.native.as_ref().ok_or("report")?;
    let callbacks = world_callbacks::resolved_callbacks(catalogue)?;
    let donation = |item: &str| {
        callbacks
            .iter()
            .find(|c| {
                bewitched::contribution(&c.key)
                    && c.item_on_target.as_ref().is_some_and(|i| i.item == item)
            })
            .ok_or("donation")
    };
    let brew = donation(bewitched::FIREWOOD)?
        .selector
        .native
        .as_ref()
        .ok_or("brew")?;
    let site = brew.position;
    install(
        owner,
        a,
        Position {
            x: survey.x + 1,
            ..survey
        },
        &[site, gate, report.position, minzy],
    )
    .await?;
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        a,
        &[3, 4, 6, 11, 15, 18, CAPABILITY_QUEST_LOG_V1],
    )?;
    let rule = oteryn_gameplay_world_change::rounds::bewitched()?;
    let start: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM (make_date(2026,$1,$2)+time '10:00') AT TIME ZONE 'Europe/Berlin')::bigint",
    )
        .bind(rule.start_month).bind(rule.start_day).fetch_one(&h.pool).await?;
    let event_clock = h.root.scoped_test_quest_clock(start - 1)?;
    step(owner, a, -1, 0).await?;
    assert_eq!(stage(h, &fangs.storage[0].track).await?, Some(1));
    eprintln!("POSTGRES_DATABASE_READY Bewitched survey credited");
    let session = a.game_session_id;
    let actor = a.runtime_actor.ok_or("player")?;
    let ingredients = [fangs, wood];
    for (index, collection) in ingredients.iter().enumerate() {
        let item = &collection.items[0];
        let offer = Offering {
            position: survey,
            item: item.item.clone(),
            count: item.count,
        };
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?
            .item_fence();
        let seed = 7001 + u64::try_from(index)?;
        let command = UseCommand {
            game_session_id: session,
            command_id: world::input_item_transfer_ordinal(seed),
            item_fence: Some(fence),
        };
        let probe = quest_collections::collect_probe(owner, &command).ok_or("probe")?;
        crate::durability::quest_state::collect_outcome::with_collect_probe(
            Some(probe),
            world::input_item(owner, fence, &offer, seed, true),
        )
        .await?;
        assert!(quest_collections::after_move(owner, actor, command).await);
        assert_eq!(stage(h, &collection.storage[1].track).await?, Some(1));
    }
    arrive(owner, a, tile(approach)).await?;
    step(owner, a, 0, 1).await?;
    assert!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .is_empty()
    );
    assert_eq!(stage(h, &counter.gate).await?.unwrap_or_default(), 0);
    arrive(
        owner,
        a,
        tile(Position {
            x: site.x + 1,
            ..site
        }),
    )
    .await?;
    let grants = || {
        sqlx::query_scalar::<_, String>(
        "SELECT achievement_key FROM game_account_achievement_grant_requests WHERE source_kind='oteryn:quest-world-reward' ORDER BY achievement_key"
    ).fetch_all(&h.pool)
    };
    let mut favour = 0;
    for collection in ingredients {
        let item = &collection.items[0];
        let id = item
            .item
            .rsplit_once(".i")
            .ok_or("item")?
            .1
            .parse::<u32>()?;
        let callback = donation(&item.item)?;
        let oteryn_gameplay_quests::quest::reward_callbacks::StateMutation::Add { value } =
            callback.state_ops[0].effect
        else {
            return Err("favour".into());
        };
        if favour == 0 {
            assert_eq!(
                use_tool_at(owner, a, site, brew.ordinal, id).await?,
                UseDisposition::Rejected
            );
            assert_eq!(carried(h, id).await?, i64::from(item.count));
            assert!(grants().await?.is_empty());
            h.root.advance_test_quest_clock(1)?;
        }
        for remaining in (0..item.count).rev() {
            assert_eq!(
                use_tool_at(owner, a, site, brew.ordinal, id).await?,
                UseDisposition::Committed
            );
            assert_eq!(carried(h, id).await?, i64::from(remaining));
            favour += value;
            assert_eq!(stage(h, bewitched::FAVOUR).await?, Some(favour));
        }
        assert_eq!(stage(h, &callback.state_ops[1].track).await?, Some(start));
    }
    assert_eq!(
        grants().await?,
        [
            "oteryn:achievement/fire_lighter",
            "oteryn:achievement/i_did_my_part",
            "oteryn:achievement/witches_lil_helper"
        ]
    );
    // Resume just below each cumulative milestone. Actual USE commands must
    // cross it and issue the grants, including a favour jump over 750.
    let mut ordinal = 7100;
    for (ingredient, fuel) in [(49_i64, 99_i64), (499, 499)] {
        let mut prior = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *prior)
            .await?;
        for (track, total) in [
            ("oteryn:quest-progress/bewitched/ingredients", ingredient),
            ("oteryn:quest-progress/bewitched/wood", fuel),
            (bewitched::FAVOUR, 749),
        ] {
            assert_eq!(
                sqlx::query("UPDATE game_character_quest_tracks SET value=$1 WHERE track_key=$2")
                    .bind(total)
                    .bind(track)
                    .execute(&mut *prior)
                    .await?
                    .rows_affected(),
                1
            );
        }
        prior.commit().await?;
        owner.refresh_quest_session(session, false).await;
        for collection in ingredients {
            let item = collection.items[0]
                .item
                .rsplit_once(".i")
                .ok_or("offering")?
                .1
                .parse::<u16>()?;
            super::qengine_voucher_stories_fixtures::mint(owner, a, item, 1, &mut ordinal).await?;
            assert_eq!(
                use_tool_at(owner, a, site, brew.ordinal, u32::from(item)).await?,
                UseDisposition::Committed
            );
            assert_eq!(carried(h, u32::from(item)).await?, 0);
        }
    }
    favour = stage(h, bewitched::FAVOUR).await?.ok_or("earned favour")?;
    assert!(favour > 750);
    assert_eq!(
        grants().await?,
        [
            "oteryn:achievement/banebringers_bane",
            "oteryn:achievement/bewitcher",
            "oteryn:achievement/fire_devil",
            "oteryn:achievement/fire_lighter",
            "oteryn:achievement/honorary_witch",
            "oteryn:achievement/i_did_my_part",
            "oteryn:achievement/pyromaniac",
            "oteryn:achievement/witches_lil_helper"
        ]
    );
    arrive(owner, a, tile(approach)).await?;
    step(owner, a, 0, 1).await?;
    let roster = owner.runtime.lock().await.visible_entities().creatures;
    assert_eq!(roster.len(), 1);
    assert_eq!(stage(h, &counter.gate).await?, Some(1));
    super::grizzly_npc_fixtures::questpc8_campaign::lethal(
        owner,
        a,
        roster[0].actor,
        &counter.creature,
        a.continuity.next_command_id,
        1,
    )
    .await?;
    assert_eq!(stage(h, &counter.track).await?, Some(1));
    assert_eq!(stage(h, &counter.gate).await?, Some(2));
    let xp = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT total_experience::bigint FROM game_character_progression_state",
        )
        .fetch_one(&h.pool)
    };
    let earned = xp().await?;
    let award = finish.experience.ok_or("XP")?;
    arrive(owner, a, tile(survey)).await?;
    for expected in [UseDisposition::Committed, UseDisposition::Rejected] {
        let target = object_target(owner, tile(report.position), report.ordinal)?;
        let command = a.continuity.next_command_id;
        assert_eq!(use_target(owner, a, command, &target).await?, expected);
        owner.refresh_quest_session(session, false).await;
        assert_eq!(stage(h, &counter.gate).await?, Some(3));
        assert_eq!(xp().await?, earned + award);
    }
    let text = world::native_journal_description_and_resume(
        owner,
        a,
        "Bewitched",
        "Finish the contribution",
        true,
    )
    .await?;
    assert!(text.contains("defended the cauldron"), "{text}");
    assert_eq!(restart.selector.position, Some(report.position));
    h.root.advance_test_quest_clock(86400)?;
    let target = object_target(owner, tile(report.position), report.ordinal)?;
    let command = a.continuity.next_command_id;
    assert_eq!(
        use_target(owner, a, command, &target).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, &counter.gate).await?, Some(0));
    assert_eq!(stage(h, &counter.track).await?, Some(0));
    owner.refresh_quest_session(session, false).await;
    assert_eq!(xp().await?, earned + award);
    // The daily journey reset cannot reopen a failed world occurrence.
    let fuel = bewitched::FIREWOOD
        .rsplit_once(".i")
        .ok_or("wood")?
        .1
        .parse::<u16>()?;
    super::qengine_voucher_stories_fixtures::mint(owner, a, fuel, 1, &mut 7200).await?;
    arrive(
        owner,
        a,
        tile(Position {
            x: site.x + 1,
            ..site
        }),
    )
    .await?;
    for _ in 0..2 {
        assert_eq!(
            use_tool_at(owner, a, site, brew.ordinal, u32::from(fuel)).await?,
            UseDisposition::Rejected
        );
        assert_eq!(carried(h, u32::from(fuel)).await?, 1);
        assert_eq!(stage(h, bewitched::FAVOUR).await?, Some(favour));
    }
    drop(event_clock);
    // Spend the same character's earned favour at the published NPC.
    arrive(
        owner,
        a,
        tile(Position {
            x: minzy.x - 1,
            ..minzy
        }),
    )
    .await?;
    use super::classic_quests_fixtures::{install_positions, talk};
    let [npc] = install_positions(owner, a, [&potion.npc], [minzy]).await?;
    let _ = talk(owner, a, npc, 39700, "hi").await?;
    let lines = talk(owner, a, npc, 39701, "ingredients").await?;
    assert!(lines.join(" ").contains("gain our favour"), "{lines:?}");
    let cost = -match potion.state_ops[0].effect {
        oteryn_gameplay_quests::quest::reward_callbacks::StateMutation::Add { value } => value,
        _ => return Err("potion cost".into()),
    };
    let grant = potion.give.as_ref().ok_or("potion reward")?;
    let item = grant
        .item
        .rsplit_once(".i")
        .ok_or("potion item")?
        .1
        .parse()?;
    let before = carried(h, item).await?;
    assert_eq!(
        talk(owner, a, npc, 39702, "mana potion").await?,
        potion.reply
    );
    assert_eq!(stage(h, bewitched::FAVOUR).await?, Some(favour - cost));
    assert_eq!(carried(h, item).await?, before + i64::from(grant.count));
    // Unspent favour carries over. Fund both kits so only the annual limit
    // can refuse the second colour.
    let kit = |keyword: &str| {
        rewards
            .iter()
            .find(|c| c.quest == quest.quest && c.keywords.iter().any(|k| k == keyword))
            .ok_or("Minzy kit")
    };
    let black = kit("black raven kit")?;
    let grey = kit("grey raven kit")?;
    let oteryn_gameplay_quests::quest::reward_callbacks::StateMutation::Add { value } =
        black.state_ops[0].effect
    else {
        return Err("kit cost".into());
    };
    let mut prior = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *prior)
        .await?;
    sqlx::query("UPDATE game_character_quest_tracks SET value=$1 WHERE track_key=$2")
        .bind(-value * 2)
        .bind(bewitched::FAVOUR)
        .execute(&mut *prior)
        .await?;
    prior.commit().await?;
    owner.refresh_quest_session(session, false).await;
    assert_eq!(
        talk(owner, a, npc, 39703, &black.keywords[0]).await?,
        black.reply
    );
    for command in [39704, 39705] {
        assert_eq!(
            super::classic_quests_fixtures::talk_expecting(
                owner,
                a,
                npc,
                command,
                &grey.keywords[0],
                oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected
            )
            .await?,
            grey.failure_reply
        );
        assert_eq!(stage(h, bewitched::FAVOUR).await?, Some(-value));
        assert_eq!(stage(h, &grey.state_ops[1].track).await?, None);
    }
    Ok(())
}
