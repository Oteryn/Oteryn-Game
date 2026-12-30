//! Earn Nibelor access through the live prerequisite commands before feeding Sinatuki.
//! Crystal 201189f8 npc/sinatuki.lua:52-75 and Fandom Sinatuki Quest/Spoiler 1003500.
use super::classic_quest_native_fixtures::{use_object, use_tool, walkable};
use super::classic_quests_fixtures::{install_positions, progress, travel};
use super::fixture::{Harness, debug, id, run};
use super::qengine_rewards_fixtures::wire_conversation;
use super::qm48_mammoth_fixtures::{AT, BARREL, BEAR, horn_start};
use super::quest_world_callbacks_fixtures::input_item;
use super::shards_research_fixtures::speak_quest_wire as speak;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
    reset,
};
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    connection::FirstEntryOutcome,
    item_ref_admission::NativeItemWeights,
    map_door::WORLD_USE_WITH_COOLDOWN,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    barbarian_mead,
    loader::load_embedded_quest_state,
    reward_callbacks,
    world_callbacks::{self, NativeSelector, Offering, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition},
    world_object::UseDisposition,
    world_spatial_entities::EntityRef,
};
use std::sync::Arc;

const DANKWART: &str = "oteryn:npc.dankwart";
const MUG: &str = "oteryn:item.tibia.i2880";
const NAME: &str = "sinatuki_full_journey";
#[test]
fn sinatuki_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(scenario)
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;

    let rules: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/reward-rule-bindings.json"
    )))?;
    let sinatuki = rules["npc"].as_str().ok_or("NPC")?;
    let keys = [
        "oteryn:npc.sven",
        DANKWART,
        "oteryn:npc.iskan",
        "oteryn:npc.a_starving_dog",
        "oteryn:npc.hjaern",
        sinatuki,
        "oteryn:npc.siflind",
    ];
    let mut positions = Vec::new();
    for key in keys {
        let row = super::npc_placement_fixtures::published(key)?
            .ok_or_else(|| format!("missing {key}"))?;
        let cell = &row["cell"];
        positions.push(Position {
            x: u16::try_from(cell["x"].as_u64().ok_or("NPC x")?)?,
            y: u16::try_from(cell["y"].as_u64().ok_or("NPC y")?)?,
            floor: -i8::try_from(cell["floor"].as_u64().ok_or("NPC floor")?)?,
        });
    }
    let positions: [Position; 7] = positions.try_into().map_err(|_| "seven NPC placements")?;
    let cracks = world_callbacks::embedded_callbacks()?
        .iter()
        .filter(|r| {
            r.key
                .starts_with("oteryn:quest-callback/ice-islands/ice-crack-")
                && !r.key.ends_with("-last")
        })
        .map(|r| r.selector.native.as_ref().ok_or("ice crack"))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(cracks.len(), 3);
    let start = horn_start(BARREL);
    // First anthill (1079) in region-z07-x127-y121.b3, ordinal 1.
    let hill = Position {
        x: 32650,
        y: 31216,
        floor: -7,
    };
    let mast = world_callbacks::embedded_callbacks()?
        .iter()
        .find(|r| r.key == "oteryn:quest-callback/ice-islands/ship-mast")
        .and_then(|r| r.selector.native.as_ref())
        .ok_or("ship mast")?;
    let mut sites = positions.to_vec();
    sites.extend([hill, mast.position]);
    for seal in super::engitem_seal_paint_fixtures::SEALS {
        sites.push(super::engitem_seal_paint_fixtures::position(seal)?);
    }
    sites.extend([BARREL, BEAR, AT]);
    sites.extend(cracks.iter().map(|c| c.position));
    use crate::map::overlay::TilePos;
    let origin = TilePos {
        x: start.x,
        y: start.y,
        floor: start.floor,
    };
    let (mut min, mut max) = (origin, origin);
    for site in &sites {
        min.x = min.x.min(site.x - 1);
        min.y = min.y.min(site.y - 1);
        min.floor = min.floor.min(site.floor);
        max.x = max.x.max(site.x + 1);
        max.y = max.y.max(site.y + 1);
        max.floor = max.floor.max(site.floor);
    }
    let world = super::source_world_crop::compile_regions(min, max, origin, native, |d| {
        sites
            .iter()
            .any(|p| (p.x, p.y, p.floor) == (d.x, d.y, d.floor))
    })?;
    let cells = world
        .movement_cells(activation_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation_pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        64,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));

    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let room = activation_pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )
        .ok_or("bundle room")?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));

    super::quest_world_callbacks_fixtures::scenario::install_rooms(&mut owner, &room, true);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(
            deps.actor,
            super::quest_world_callbacks_fixtures::local(start),
        )
        .map_err(debug)?;
    let [sven, dankwart, iskan, dog, hjaern, host, siflind] =
        install_positions(&owner, &admitted, keys, positions).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[
            CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
            oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
            oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        ],
    )?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("current character")?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let request = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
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
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;

    assert!(owner.session_premium_gate(session).await.premium_current());
    eprintln!("SINATUKI_BEGIN barbarian");
    Box::pin(barbarian(
        &mut owner,
        &mut admitted,
        &h,
        sven,
        dankwart,
        positions[1],
    ))
    .await?;
    eprintln!("SINATUKI_BEGIN nibelor");
    Box::pin(nibelor(
        &mut owner,
        &mut admitted,
        &positions[2..5],
        [iskan, dog, hjaern],
        &cracks,
    ))
    .await?;
    eprintln!("SINATUKI_BEGIN Siflind");
    // Carry both stacks and the replay stock at the fixture carrying level.
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 250).await?;
    Box::pin(owner.refresh_level_up_vitals(deps.actor, session)).await;
    Box::pin(siflind_tasks(
        &mut owner,
        &mut admitted,
        siflind,
        positions[6],
        hill,
        mast,
    ))
    .await?;
    let at = approach(&owner, &admitted, positions[5]).await?;
    eprintln!("SINATUKI_BEGIN feeding");
    Box::pin(feed(&mut owner, &mut admitted, &h, host, at, &rules)).await?;
    drop(seal);
    h.cleanup().await
}

async fn approach(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    object: Position,
) -> TestResult<Position> {
    for (dx, dy) in [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ] {
        let p = Position {
            x: object.x.checked_add_signed(dx).ok_or("x")?,
            y: object.y.checked_add_signed(dy).ok_or("y")?,
            ..object
        };
        if walkable(owner, p) && travel(owner, a, p).await.is_ok() {
            return Ok(p);
        }
    }
    Err(format!("no approach to {object:?}").into())
}

// Follow qm48's commands without its historical save rewrite.
async fn barbarian(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    sven: EntityRef,
    dankwart: EntityRef,
    tavern: Position,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "Sven item fence lookup")?
        .ok_or("Sven item fence")?;
    let story = barbarian_mead::TRACKS[0];
    let start = horn_start(BARREL);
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
    // Spend another honeycomb only when native barrel use has exhausted the round.
    for _ in 0..64 {
        let streak = mead_streak(h).await?;
        speak(owner, admitted, sven, &["hi", "mead", "yes"]).await?;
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
        for _ in 0..22 {
            assert_eq!(
                use_object(owner, admitted, BARREL, 2).await?,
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
    tokio::time::sleep(WORLD_USE_WITH_COOLDOWN).await;
    assert_eq!(
        use_tool(owner, admitted, 7140, BARREL, 2, 0).await?,
        UseDisposition::Committed
    );

    travel(owner, admitted, horn_start(BEAR)).await?;
    owner.clock_origin -= WORLD_USE_WITH_COOLDOWN;
    assert_eq!(
        use_tool(owner, admitted, 7141, BEAR, 2, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_object(owner, admitted, BEAR, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 5);
    travel(owner, admitted, start).await?;
    speak(owner, admitted, sven, &["hi", "bear hugging"]).await?;
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 6);

    approach(owner, admitted, tavern).await?;
    buy_mead(owner, admitted, dankwart).await?;
    let mug = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", MUG, "definition-r1"))
        .ok_or("native mug definition")?;
    travel(owner, admitted, Position { y: AT.y - 1, ..AT }).await?;
    assert_eq!(
        use_object(owner, admitted, AT, 1).await?,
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

    assert_eq!(
        use_object(owner, admitted, AT, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 7);
    travel(owner, admitted, start).await?;
    speak(owner, admitted, sven, &["hi", "mammoth"]).await?;
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 8);
    Ok(())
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

async fn nibelor(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    sites: &[Position],
    [iskan, dog, hjaern]: [EntityRef; 3],
    cracks: &[&NativeSelector],
) -> TestResult {
    let story = oteryn_gameplay_quests::quest::ice_islands_seals::QUESTLINE;
    let at = approach(owner, a, sites[0]).await?;
    let fence = a.item_fence.ok_or("items")?;
    for (n, key) in [
        (953, "oteryn:item.tibia.i3577"),
        (954, "oteryn:item.tibia.i3456"),
    ] {
        input_item(
            owner,
            fence,
            &Offering {
                position: at,
                item: key.into(),
                count: 1,
            },
            n,
            true,
        )
        .await?;
    }
    speak(owner, a, iskan, &["hi", "mission", "yes"]).await?;
    approach(owner, a, sites[1]).await?;
    speak(owner, a, dog, &["sniffler", "meat"]).await?;
    assert_eq!(progress(owner, a, owner.character, story).await?, 2);
    approach(owner, a, sites[0]).await?;
    speak(owner, a, iskan, &["hi", "mission"]).await?;
    assert_eq!(progress(owner, a, owner.character, story).await?, 3);
    approach(owner, a, sites[2]).await?;
    speak(owner, a, hjaern, &["hi", "mission"]).await?;
    for crack in cracks {
        approach(owner, a, crack.position).await?;
        owner.clock_origin -= WORLD_USE_WITH_COOLDOWN;
        assert_eq!(
            use_tool(owner, a, 3456, crack.position, crack.ordinal, 0).await?,
            UseDisposition::Committed,
            "{crack:?}"
        );
    }
    assert_eq!(progress(owner, a, owner.character, story).await?, 4);
    approach(owner, a, sites[2]).await?;
    speak(owner, a, hjaern, &["hi", "mission"]).await?;
    assert_eq!(progress(owner, a, owner.character, story).await?, 5);
    Ok(())
}

// Nilsor offers Cure the Dogs at 20, after Siflind receives the last ingredient.
async fn siflind_tasks(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    npc: EntityRef,
    site: Position,
    hill: Position,
    mast: &NativeSelector,
) -> TestResult {
    use super::engitem_seal_paint_fixtures::{SEALS, START, position};
    use oteryn_gameplay_quests::quest::ice_islands_seals::{QUESTLINE, targets};
    approach(owner, a, site).await?;
    speak(owner, a, npc, &["hi", "mission", "yes"]).await?;
    assert_eq!(progress(owner, a, owner.character, QUESTLINE).await?, 6);
    for (tool, p, ordinal) in [(7243, hill, 1), (7244, mast.position, mast.ordinal)] {
        approach(owner, a, p).await?;
        owner.clock_origin -= WORLD_USE_WITH_COOLDOWN;
        assert_eq!(
            use_tool(owner, a, tool, p, ordinal, 0).await?,
            UseDisposition::Committed
        );
    }
    assert_eq!(progress(owner, a, owner.character, QUESTLINE).await?, 7);
    approach(owner, a, site).await?;
    speak(owner, a, npc, &["hi", "mission", "yes", "yes"]).await?;
    assert_eq!(progress(owner, a, owner.character, QUESTLINE).await?, 8);
    travel(owner, a, START).await?;
    for seal in SEALS {
        let ordinal = targets::target(seal).ok_or("seal")?.ordinal;
        owner.clock_origin -= WORLD_USE_WITH_COOLDOWN;
        assert_eq!(
            use_tool(owner, a, 7253, position(seal)?, ordinal, 0).await?,
            UseDisposition::Committed
        );
    }
    assert_eq!(progress(owner, a, owner.character, QUESTLINE).await?, 9);
    let at = approach(owner, a, site).await?;
    for stage in [10, 11] {
        speak(owner, a, npc, &["hi", "mission"]).await?;
        assert_eq!(progress(owner, a, owner.character, QUESTLINE).await?, stage);
    }
    // Bring the five purchased ingredients from the authored hand-in rows.
    let rows = reward_callbacks::embedded_callbacks()?;
    for (n, id, stage) in [
        (959, 5894, 13),
        (960, 5896, 15),
        (961, 5898, 17),
        (962, 5895, 19),
        (963, 5920, 20),
    ] {
        let key = format!("oteryn:quest-reward/ice-islands/siflind-{id}");
        let cost = rows
            .iter()
            .find(|r| r.key == key)
            .and_then(|r| r.take.first())
            .ok_or("Siflind ingredient")?;
        input_item(
            owner,
            a.item_fence.ok_or("ingredient fence")?,
            &Offering {
                position: at,
                item: cost.item.clone(),
                count: cost.count,
            },
            n,
            true,
        )
        .await?;
        speak(owner, a, npc, &["hi", "mission", "yes"]).await?;
        assert_eq!(progress(owner, a, owner.character, QUESTLINE).await?, stage);
    }
    Ok(())
}

async fn feed(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    npc: EntityRef,
    at: Position,
    rules: &serde_json::Value,
) -> TestResult {
    let template = rules["template"].as_str().ok_or("template")?;
    let row = reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|r| r.key == template)
        .ok_or("template row")?;
    let total = u16::try_from(rules["first"].as_u64().ok_or("first feeding")?)?;
    let trout = rules["trout"].as_str().ok_or("trout")?;
    let perch = rules["perch"].as_str().ok_or("perch")?;
    let contribution = rules["contribution"].as_str().ok_or("contribution")?;
    let reward = row.give.as_ref().ok_or("shards")?;
    assert!(row.requires_premium);
    assert_eq!(total, 99);
    let book = owner.states.chat.npc_talk().ok_or("NPC dialogue")?;
    let entry = book.get(&row.npc).ok_or("Sinatuki dialogue")?;
    let speaker = crate::foundation::speech::ChatPosition {
        x: at.x.into(),
        y: at.y.into(),
        floor: at.floor.unsigned_abs(),
    };
    use oteryn_gameplay_npc::npc_talk::{TalkNpc, talk};
    let reply = talk(
        speaker,
        "hi",
        &[TalkNpc {
            id: npc,
            position: speaker,
            entry,
        }],
        &mut None,
    )
    .ok_or("Sinatuki greeting")?;
    assert_eq!(reply.text, "Sajoq, jinuma!");
    assert!(entry.matches_focus_or_dialogue("chuqua"));
    assert_eq!(
        (reward.item.as_str(), reward.count),
        ("oteryn:item.tibia.i7290", 5)
    );
    assert_eq!(
        row.achievement.as_deref(),
        Some("oteryn:achievement/jamjam")
    );
    let check = async |stage: Option<i64>, credited: Option<i64>, done: bool| -> TestResult {
        let state:(Option<i64>,Option<i64>,bool,i64)=sqlx::query_as(
            "SELECT (SELECT value FROM game_character_quest_tracks WHERE track_key=$1),
                    (SELECT value FROM game_character_quest_tracks WHERE track_key=$2),
                    EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$3 AND completed_character_revision IS NOT NULL),
                    (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$4)")
            .bind(&row.storage[0].track).bind(contribution).bind(&row.quest).bind(&row.achievement).fetch_one(&h.pool).await?;
        assert_eq!(state, (stage, credited, done, i64::from(done)));
        assert_eq!(carried(h, &reward.item).await?, if done { 5 } else { 0 });
        Ok(())
    };
    let words = ["hi", "chuqua", "nupi"];
    check(None, None, false).await?;
    speak(owner, a, npc, &words).await?;
    check(None, None, false).await?;
    // Bought fish, keeping the last one out of the first two stacks.
    let first = total / 2;
    // The backpack lists the newest entry first. Add trout last to offer it first.
    for (n, item, count) in [(955, perch, total - first), (956, trout, first)] {
        input_item(
            owner,
            a.item_fence.ok_or("fish fence")?,
            &Offering {
                position: at,
                item: item.into(),
                count,
            },
            n,
            true,
        )
        .await?;
    }
    speak(owner, a, npc, &words).await?;
    assert_eq!(carried(h, trout).await?, 0);
    assert_eq!(carried(h, perch).await?, i64::from(total - first));
    check(Some(0), Some(i64::from(first)), false).await?;
    speak(owner, a, npc, &words).await?;
    assert_eq!(carried(h, perch).await?, 0);
    check(Some(1), Some(99), false).await?;
    speak(owner, a, npc, &words).await?;
    check(Some(1), Some(99), false).await?;
    for (n, count) in [(957, 1), (958, total + 1)] {
        input_item(
            owner,
            a.item_fence.ok_or("fish fence")?,
            &Offering {
                position: at,
                item: perch.into(),
                count,
            },
            n,
            true,
        )
        .await?;
        speak(owner, a, npc, &words).await?;
        assert_eq!(
            carried(h, perch).await?,
            if count == 1 { 0 } else { i64::from(count) }
        );
        check(Some(2), Some(99), true).await?;
    }
    Ok(())
}
async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i
         JOIN game_item_container_entries e USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2",
    ).bind(id(41).as_slice()).bind(item).fetch_one(&h.pool).await?)
}
