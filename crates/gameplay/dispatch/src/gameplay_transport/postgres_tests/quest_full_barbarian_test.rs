//! Fresh Premium character with honeycombs and 15 gold. Only travel between
//! sites is arranged. All quest progress, the horn and the drinks are earned.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::qm48_mammoth_fixtures::horn_start;
use super::quest_world_callbacks_fixtures::{callback, local};
use super::questpc7_outfit_items_fixtures::quantity;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
use oteryn_gameplay_quests::quest::{barbarian_mead, loader, world_callbacks::Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::{sync::Arc, time::Instant};

const DANKWART: &str = "oteryn:npc.dankwart";
const MUG: &str = "oteryn:item.tibia.i2880";

#[test]
fn fresh_trials_refuse_a_second_award() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "barbarian_test", false, false).await?;
        scenario_thread::with_fixture(h, async move |h| exercise(h).await).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED barbarian_test duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native generation")?;

    let barrel = barbarian_mead::NATIVE.position;
    let bear = callback("barbarian-test/stun-bear")?
        .selector
        .position
        .ok_or("bear")?;
    let mammoth = callback("qm48/mammoth")?;
    let at = mammoth.selector.position.ok_or("mammoth")?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    drop(bytes);
    let shop = npcs
        .npcs
        .iter()
        .find(|row| row.key == DANKWART)
        .and_then(|row| row.placements.first())
        .ok_or("Dankwart")?;
    let tavern = Position {
        x: shop.x,
        y: shop.y - 1,
        floor: shop.floor,
    };
    let start = horn_start(barrel);
    let world = super::qc_pinned_world::crop(native, start, &[barrel, tavern, bear, at])?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let server_digest = generation.identity().server_artifact_digest();
    let client_digest = generation.identity().client_artifact_digest();
    let frame = world.frame_binding_digest(admitted.world_id);
    let start = local(start);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("barbarian room")?;
    let pin = ChannelContentPin::from_activation(
        admitted.world_id,
        1,
        server_digest,
        client_digest,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;

    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);

    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());

    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("quest log")?,
    );
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("barbarian fence")?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(server_digest.as_slice()).bind(client_digest.as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server_digest,
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;

    let owner = &mut owner;
    let admitted = &mut admitted;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    use super::classic_quest_native_fixtures::{use_object, use_tool};
    use super::classic_quests_fixtures::{install_published, progress, travel};
    use super::qengine_rewards_fixtures::wire_conversation;
    use super::quest_world_callbacks_fixtures::{
        input_item, native_journal_description_and_resume,
    };
    use super::shards_research_fixtures::speak_quest_wire as speak;
    use oteryn_gameplay_quests::quest::reward_callbacks;
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition};

    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[
            4,
            6,
            11,
            15,
            18,
            oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
            oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
        ],
    )?;
    let [sven, dankwart] =
        install_published(owner, admitted, ["oteryn:npc.sven", DANKWART], &npcs).await?;
    let story = barbarian_mead::TRACKS[0];
    let start = horn_start(barrel);
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 0);
    for (source, item, count) in [
        (951, "oteryn:item.tibia.i5902", 64),
        (952, "oteryn:item.tibia.i3031", 15),
    ] {
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: start,
                item: item.into(),
                count,
            },
            source,
            true,
        )
        .await?;
    }

    let rewards = reward_callbacks::offered_for(
        owner
            .quest_catalogue
            .as_ref()
            .ok_or("Sven quest catalogue")?,
    )?;
    let briefing = rewards
        .iter()
        .find(|callback| callback.key == "oteryn:quest-reward/sven-start")
        .ok_or("Sven's native briefing")?;
    assert_eq!(
        wire_conversation(
            owner,
            admitted,
            sven,
            briefing,
            false,
            vec!["hi", "barbarian", "test", "yes", "yes"],
        )
        .await?
        .0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 1);
    assert_eq!(mead_streak(h).await?, -1);
    // Spend another honeycomb only when native barrel use has exhausted the round.
    for round in 1..=64 {
        let streak = mead_streak(h).await?;
        speak(owner, admitted, sven, &["hi", "mead", "yes"]).await?;
        assert_eq!(quantity(h, 5902).await?, 64 - round);
        assert_eq!(progress(owner, admitted, owner.character, story).await?, 2);
        assert_eq!(
            mead_streak(h).await?,
            streak,
            "Sven refills the round without resetting the saved streak"
        );
        assert_eq!(
            progress(owner, admitted, owner.character, barbarian_mead::TRACKS[3]).await?,
            0
        );
        for _ in 0..21 {
            assert_eq!(
                use_object(owner, admitted, barrel, 2).await?,
                UseDisposition::Committed
            );
            if progress(owner, admitted, owner.character, story).await? != 2 {
                break;
            }
        }
        if progress(owner, admitted, owner.character, story).await? == 3 {
            break;
        }
        assert_eq!(progress(owner, admitted, owner.character, story).await?, 1);
    }
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 3);
    assert_eq!(
        progress(owner, admitted, owner.character, barbarian_mead::TRACKS[2]).await?,
        10
    );
    speak(owner, admitted, sven, &["hi", "barbarian mead"]).await?;
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 4);

    assert_eq!(quantity(h, 7140).await?, 1);
    owner.clock_origin -= WORLD_USE_WITH_COOLDOWN;
    assert_eq!(
        use_tool(owner, admitted, 7140, barrel, 2, 0).await?,
        UseDisposition::Committed
    );

    travel(owner, admitted, horn_start(bear)).await?;
    owner.clock_origin -= WORLD_USE_WITH_COOLDOWN;
    assert_eq!(
        use_tool(owner, admitted, 7141, bear, 2, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_object(owner, admitted, bear, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 5);
    assert_eq!(awards(h).await?, (0, 0, 1));
    travel(owner, admitted, start).await?;
    speak(owner, admitted, sven, &["hi", "bearhugging"]).await?;
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 6);

    travel(owner, admitted, tavern).await?;
    buy_mead(owner, admitted, dankwart).await?;
    assert_eq!(filled_mead_mugs(h).await?, 3);
    let purchases: (i64, i64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(total_gold_units), 0)::bigint FROM game_npc_trades
         WHERE npc_key = $1 AND item_definition_production_key = $2 AND fluid_subtype = 16",
    )
    .bind(DANKWART)
    .bind(MUG)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(purchases, (3, 15));
    let mug = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", MUG, "definition-r1"))
        .ok_or("native mug definition")?;
    travel(owner, admitted, Position { y: at.y - 1, ..at }).await?;
    assert_eq!(
        use_object(owner, admitted, at, 1).await?,
        UseDisposition::Rejected
    );
    let drink = oteryn_protocol_oteryn::world_object::encode_item_use_intent(
        &oteryn_protocol_oteryn::world_object::UseIntent {
            target: oteryn_protocol_oteryn::world_object::UseTarget::Item(
                std::num::NonZeroU64::MIN,
            ),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        },
    )
    .map_err(debug)?;
    for offset in 0..3 {
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let (next, result, _) = super::item_craft_fixtures::exchange_selected(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &drink,
            Some(mug),
            offset,
        )
        .await?;
        *admitted = next;
        assert_eq!(
            result,
            UseDisposition::Committed,
            "drink Dankwart's mug {}",
            offset + 1
        );
    }
    assert_eq!(filled_mead_mugs(h).await?, 0);
    assert_eq!(
        use_object(owner, admitted, at, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        progress(owner, admitted, owner.character, &mammoth.storage[1].track).await?,
        2
    );
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 7);
    travel(owner, admitted, start).await?;
    speak(owner, admitted, sven, &["hi", "mammoth"]).await?;
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 8);

    assert_eq!(quantity(h, 7141).await?, 1);
    let report = rewards
        .iter()
        .find(|r| r.key.ends_with("/sven-mammoth-report"))
        .ok_or("final report")?;
    assert_eq!(
        progress(owner, admitted, owner.character, &report.storage[0].track).await?,
        1
    );
    assert_eq!(awards(h).await?, (1, 1, 1));
    let replay =
        wire_conversation(owner, admitted, sven, report, false, vec!["hi", "mammoth"]).await?;
    assert_eq!(replay.0, NpcIntentDisposition::Rejected);
    assert_eq!(awards(h).await?, (1, 1, 1));
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 8);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "The Ice Islands Quest",
        "The Honorary Barbarian",
        true,
    )
    .await?;
    assert!(
        journal.to_lowercase().contains("honorary barbarian"),
        "{journal}"
    );
    Ok(())
}

async fn awards(h: &Harness) -> TestResult<(i64, i64, i64)> {
    let awards: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key = 'oteryn:quest-reward/sven-mammoth-report' AND completes),
                (SELECT count(*) FROM game_account_achievements WHERE achievement_key = 'oteryn:achievement/honorary_barbarian'),
                (SELECT count(*) FROM game_account_achievements WHERE achievement_key = 'oteryn:achievement/bearhugger')",
    ).fetch_one(&h.pool).await?;
    Ok(awards)
}

async fn mead_streak(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key = $1")
            .bind(barbarian_mead::TRACKS[2])
            .fetch_optional(&h.pool)
            .await?
            .unwrap_or(-1),
    )
}

async fn filled_mead_mugs(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_item_fluid_states f JOIN game_item_instances i USING (item_instance_id)
         WHERE i.lifecycle = 1 AND i.definition_production_key = $1 AND f.fluid_subtype = 16",
    )
    .bind(MUG)
    .fetch_one(&h.pool)
    .await?)
}

async fn buy_mead(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service::{self as wire, NpcIntentDisposition, NpcTradeSide};
    let book = owner
        .states
        .chat
        .npc_talk()
        .ok_or("Sven journey NPC book")?;
    let entry = book.get(DANKWART).ok_or("Dankwart's authored shop")?;
    let runtime = owner.runtime.lock().await;
    let items = crate::gameplay_transport::item_ref_admission::pinned_index(
        &runtime,
        owner.active_generation,
    )
    .ok_or("Dankwart item index")?;
    let (index, (offer, _)) = oteryn_gameplay_npc::npc_command::projected(entry.offers(), items)
        .enumerate()
        .find(|(_, (offer, source))| {
            offer.side == NpcTradeSide::Buy && source.item.key == MUG && source.sub_type == Some(16)
        })
        .ok_or("Dankwart must sell a mug of mead")?;
    drop(runtime);
    assert_eq!(offer.unit_price, 5);
    let command = admitted.continuity.next_command_id;
    let talk = |text: &str| {
        wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
            npc_actor: npc,
            text: text.into(),
        })
        .map_err(debug)
    };
    let purchase = wire::encode_npc_trade_intent(&wire::NpcTradeIntent {
        npc_actor: npc,
        catalogue_revision: book.catalogue_revision(),
        offer_index: u32::try_from(index)?,
        side: NpcTradeSide::Buy,
        quantity: 1,
        expected_unit_price: offer.unit_price,
    })
    .map_err(debug)?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    // The native fluid receipt owns one vessel. Buy each of the three distinct mugs.
    let requests = ["hi", "trade", "buy mug 1", "buy mug 2", "buy mug 3"];
    let mut commands = vec![
        (command, wire::COMMAND_TYPE_NPC_TALK_INTENT, talk("hi")?),
        (
            command + 1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            talk("trade")?,
        ),
    ];
    commands.extend(
        (command + 2..command + 5)
            .map(|id| (id, wire::COMMAND_TYPE_NPC_TRADE_INTENT, purchase.clone())),
    );
    let replies =
        super::quest_world_callbacks_fixtures::wire_commands(owner, admitted, commands).await?;
    for (response, request) in replies.iter().zip(requests) {
        assert_eq!(
            wire::decode_npc_intent_result(response).map_err(debug)?,
            NpcIntentDisposition::Ok,
            "Dankwart: {request}"
        );
    }
    Ok(())
}
