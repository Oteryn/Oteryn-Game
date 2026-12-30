//! Crystal 201189f8 Lazaran, Ulala and scripts/quests/unnatural_selection,
//! cross-checked against Unnatural Selection Quest/Spoiler. Only travel, NPC
//! proximity, Premium, level and purchased supplies are arranged.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    explorer_society_journey_fixtures::relocate,
    fixture::{Harness, debug},
    m39_bone_journey_fixtures::carried,
    quest_collect_owed_fixtures::{gameplay_fence, mint_bundle, reward_request, track},
    quest_world_callbacks_fixtures::{scenario::quest_npc_scenario, unnatural_selection::counts},
    questpc8_authored_programmes_fixtures::{object_target, step, use_target},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    reward_callbacks, unnatural_selection as dance,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::{
    world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial::{
        CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1, StepDirection as Dir,
    },
    world_spatial_entities::EntityRef,
};
use std::{sync::Arc, time::Instant};

#[test]
fn unnatural_selection_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let name = "unnatural_selection_full_journey";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            quest_npc_scenario(
                super::new_frontier_journey_fixtures::start(),
                Some(40),
                true,
                24,
                |o, a, h| Box::pin(play(o, a, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn say(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    npc: EntityRef,
    words: &[&str],
) -> TestResult {
    let home = super::new_frontier_journey_fixtures::start();
    relocate(o, a, home).await?;
    o.refresh_quest_session(a.game_session_id, false).await;
    let commands = std::iter::once("hi")
        .chain(words.iter().copied())
        .enumerate()
        .map(|(i, w)| Ok((a.continuity.next_command_id + u64::try_from(i)?, w)))
        .collect::<TestResult<Vec<_>>>()?;
    super::grizzly_npc_fixtures::wire::talk(o, a, npc, &commands).await
}

// Use a walkable neighbour on the actual map. The final STEP or USE always
// goes through the connection and has to change the expected durable track.
async fn approach(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: Position,
) -> TestResult<Dir> {
    for (dx, dy, d) in [
        (-1, 0, Dir::East),
        (0, 1, Dir::North),
        (1, 0, Dir::West),
        (0, -1, Dir::South),
    ] {
        let at = Position {
            x: p.x.wrapping_add_signed(dx),
            y: p.y.wrapping_add_signed(dy),
            ..p
        };
        if relocate(o, a, at).await.is_ok() {
            return Ok(d);
        }
    }
    Err(format!("no approach to {p:?}").into())
}

async fn activate(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    p: Position,
    ordinal: u8,
) -> TestResult {
    approach(o, a, p).await?;
    o.refresh_quest_session(a.game_session_id, false).await;
    let target = object_target(o, tile(p), ordinal)?;
    assert_eq!(
        use_target(o, a, a.continuity.next_command_id, &target).await?,
        UseDisposition::Committed,
        "{p:?}"
    );
    Ok(())
}

// The finished quest refuses "mission". Still send "yes" in the same conversation
// and check both the wire status and the NPC answer for every utterance.
async fn replay_firewater(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        CommandStatus,
        npc_service::{
            COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition as Answer, NpcTalkIntent,
            decode_npc_intent_result, encode_npc_talk_intent,
        },
    };
    let expected = [
        ("hi", Answer::Ok),
        ("mission", Answer::Rejected),
        ("yes", Answer::Rejected),
    ];
    let mut commands = Vec::new();
    for (i, (text, _)) in expected.iter().enumerate() {
        let payload = encode_npc_talk_intent(&NpcTalkIntent {
            npc_actor: npc,
            text: (*text).into(),
        })
        .map_err(debug)?;
        commands.push((
            a.continuity.next_command_id + u64::try_from(i)?,
            COMMAND_TYPE_NPC_TALK_INTENT,
            payload,
        ));
    }
    o.clock_origin -= std::time::Duration::from_secs(2);
    let exchange = super::quest_world_callbacks_fixtures::wire_commands_observing(
        o,
        a,
        commands,
        |_| {},
        move |i, status| {
            let want = if expected[i].1 == Answer::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            };
            assert_eq!(status, want, "{}", expected[i].0);
        },
    );
    let replies = tokio::time::timeout(std::time::Duration::from_secs(30), exchange).await??;
    assert_eq!(replies.len(), expected.len());
    for (reply, (word, want)) in replies.iter().zip(expected) {
        assert_eq!(
            decode_npc_intent_result(reply).map_err(debug)?,
            want,
            "{word}"
        );
    }
    Ok(())
}

async fn state(h: &Harness, q: i64, m: u8, value: i64) -> TestResult {
    eprintln!("Checking questline {q}, mission {m}, stage {value}");
    let mission = format!(
        "{}mission{m:02}",
        dance::QUESTLINE_TRACK.trim_end_matches("questline")
    );
    assert_eq!(
        track(h, dance::QUESTLINE_TRACK).await?,
        q,
        "mission {m} stage {value}"
    );
    assert_eq!(track(h, &mission).await?, value, "{mission}");
    Ok(())
}

async fn play(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let cat = o.quest_catalogue.clone().ok_or("catalogue")?;
    let rows = world_callbacks::load_for(&cat)?;
    let find = |suffix: &str| {
        rows.iter()
            .find(|r| r.key.ends_with(suffix))
            .ok_or_else(|| format!("missing {suffix}"))
    };
    let pos = |key: &str| {
        find(key)?
            .selector
            .position
            .ok_or_else(|| format!("no position {key}"))
    };
    let scout = pos("new-frontier-mountain-passage-31532")?;
    let skull = find("unnatural-selection-skull")?;
    let bone = skull.selector.position.ok_or("bones")?;
    let ray = find("unnatural-selection-ray-of-light")?
        .selector
        .native
        .as_ref()
        .ok_or("crystal")?;
    let chest = pos("l2-tome-knowledge-2")?;
    let peaks = (1..=11)
        .map(|i| pos(&format!("unnatural-selection-view-{i:02}-1")))
        .collect::<Result<Vec<_>, _>>()?;
    let trees = (1..=3)
        .map(|i| pos(&format!("authored-new-frontier/bait-tree-{i}")))
        .collect::<Result<Vec<_>, _>>()?;
    let doors: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
    )))?;
    let door = |mission: &str| -> TestResult<Position> {
        let key = dance::QUESTLINE_TRACK.replace("questline", mission);
        let binding = doors["bindings"]
            .as_array()
            .ok_or("doors")?
            .iter()
            .find(|r| r["track"] == key)
            .ok_or("mission door")?;
        let (x, y, z): (u16, u16, i8) = serde_json::from_value(binding["position"].clone())?;
        Ok(Position { x, y, floor: -z })
    };
    let cave = door("mission01")?;
    let stairs = door("mission05")?;
    let mut places = vec![scout, bone, ray.position, chest, cave, stairs];
    places.extend(&peaks);
    places.extend(&trees);
    places.extend(dance::TILES.map(|(x, y, floor)| Position { x, y, floor }));
    let native = o
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let map = super::qc_pinned_world::crop(
        native,
        super::new_frontier_journey_fixtures::start(),
        &places,
    )?;
    // Field ingress also reads the qualified room. Bind it, collision and
    // the actor to the same crop before the first gameplay command.
    let (_, activation) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        o.world_id,
        "content-1",
    )?;
    let entry = activation.qualified_room();
    let cells = map.movement_cells(entry.movement_cells()).map_err(debug)?;
    let start =
        super::quest_world_callbacks_fixtures::local(super::new_frontier_journey_fixtures::start());
    let frame = activation.frame_binding().digest();
    let room = entry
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
        .ok_or("source room")?;
    let generation = o.active_generation.ok_or("active generation")?.identity();
    let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
        o.world_id,
        1,
        generation.server_artifact_digest(),
        generation.client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
        o.world_id,
        o.channel_id,
        crate::foundation::NodeId::decode(&super::fixture::id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        24,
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
    *o.runtime.lock().await = runtime;
    o.rooms = crate::gameplay_transport::SeamRooms::owned(Arc::new(room), false);
    o.movement_cells = Arc::new(cells).into();
    super::qd_world_fixtures::select_talk_capabilities(
        o,
        a,
        &[
            3,
            4,
            6,
            11,
            13,
            15,
            16,
            17,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
            CAPABILITY_PACED_MOVEMENT_V1,
        ],
    )?;
    let rewards = reward_callbacks::offered_for(&cat)?;
    let row = |suffix: &str| {
        rewards
            .iter()
            .find(|r| r.quest == dance::QUEST && r.key.ends_with(suffix))
            .ok_or_else(|| format!("missing {suffix}"))
    };
    let flavour: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/npc-offers/r4_unnatural_selection.json"
    ))?;
    let offers = flavour["offers"].as_array().ok_or("Thanita offers")?;
    let [ongulf, melfar, lazaran, ulala, thanita] =
        super::classic_quests_fixtures::install_with_offsets(
            o,
            a,
            [
                "oteryn:npc.ongulf",
                "oteryn:npc.melfar",
                &row("skull-accept")?.npc,
                &row("dance-start")?.npc,
                offers[0]["npc"].as_str().ok_or("Thanita")?,
            ],
            Some([(0, 1), (1, 1), (2, 1), (3, 1), (-1, 1)]),
        )
        .await?;

    // Earn New Frontier mission 3, including all three selected-item bait uses.
    say(o, a, ongulf, &["project", "short", "mission"]).await?;
    relocate(
        o,
        a,
        Position {
            x: scout.x - 1,
            ..scout
        },
    )
    .await?;
    step(o, a, a.continuity.next_command_id, Dir::East).await?;
    for _ in 0..2 {
        say(o, a, ongulf, &["mission"]).await?;
    }
    say(o, a, melfar, &["mission", "yes"]).await?;
    for p in trees {
        relocate(o, a, Position { y: p.y + 1, ..p }).await?;
        let source = native
            .item_index()
            .and_then(|i| i.definition_ref("Item", "oteryn:item.tibia.i9843", "definition-r1"))
            .ok_or("bait")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_position: None,
            use_with_map_item: Some(MapUseTarget::Object(object_target(o, tile(p), 1)?)),
        })
        .map_err(debug)?;
        o.clock_origin -= std::time::Duration::from_secs(2);
        let (next, outcome, _) = super::rust_lottery_fixtures::exchange(
            o,
            *a,
            a.continuity.next_command_id,
            &payload,
            Some(source),
            None,
        )
        .await?;
        *a = next;
        assert_eq!(outcome, UseDisposition::Committed);
    }
    for npc in [melfar, ongulf, ongulf] {
        say(o, a, npc, &["mission"]).await?;
    }
    say(o, a, lazaran, &["mission", "peace"]).await?;
    say(o, a, ongulf, &["mission"]).await?;
    assert_eq!(
        track(
            h,
            "oteryn:quest-progress/quest/u8_54/the_new_frontier/mission03"
        )
        .await?,
        3
    );
    state(h, 0, 1, 0).await?;
    let accept = ["mission", "yes"];
    say(o, a, lazaran, &["help", "yes", "mission", "yes"]).await?;
    state(h, 1, 1, 1).await?;
    activate(o, a, cave, 1).await?;
    activate(
        o,
        a,
        bone,
        skull.selector.ordinal.ok_or("skull ordinal")?.try_into()?,
    )
    .await?;
    state(h, 1, 1, 2).await?;
    assert_eq!(carried(h, 10159).await?, 1);
    say(o, a, lazaran, &accept).await?;
    state(h, 2, 1, 3).await?;
    assert_eq!(carried(h, 10159).await?, 0);
    say(o, a, lazaran, &accept).await?;
    state(h, 3, 2, 1).await?;
    // Ab'dendriel before Edron must leave the first objective outstanding.
    for (i, p) in std::iter::once(peaks[1]).chain(peaks).enumerate() {
        let dir = approach(o, a, p).await?;
        step(o, a, a.continuity.next_command_id, dir).await?;
        if i == 3 {
            // Optional Femor Hills conversation leaves the skull and viewpoint count intact.
            relocate(o, a, super::new_frontier_journey_fixtures::start()).await?;
            o.refresh_quest_session(a.game_session_id, false).await;
            for word in ["zao", "skull"] {
                let reply = offers
                    .iter()
                    .find(|offer| offer["keywords"][0] == word)
                    .and_then(|offer| offer["reply"][0].as_str())
                    .ok_or("Thanita reply")?;
                let id = a.continuity.next_command_id;
                let greeted = [(id, "hi"), (id + 1, word)];
                super::grizzly_npc_fixtures::wire::talk_with_final_reply(
                    o,
                    a,
                    thanita,
                    // Thanita greets once; she keeps talking for the second word.
                    if word == "zao" {
                        &greeted
                    } else {
                        &[(id, word)]
                    },
                    reply,
                )
                .await?;
            }
        }
        state(h, 3, 2, i64::try_from(i)? + 1).await?;
        assert_eq!(carried(h, 10159).await?, 1);
    }
    say(o, a, lazaran, &accept).await?;
    state(h, 4, 2, 13).await?;
    assert_eq!(carried(h, 10159).await?, 0);
    say(o, a, lazaran, &accept).await?;
    state(h, 5, 3, 1).await?;
    say(o, a, ulala, &["mission", "krunus"]).await?;
    state(h, 6, 3, 2).await?;
    assert_eq!(counts(h).await?, (0, 0, 0));
    let (mut x, mut y, floor) = dance::TILES[7];
    relocate(o, a, Position { x, y, floor }).await?;
    for (i, n) in dance::SEQUENCE.into_iter().enumerate() {
        let (nx, ny, _) = dance::TILES[usize::from(n) - 1];
        let d = match (i32::from(nx) - i32::from(x), i32::from(ny) - i32::from(y)) {
            (0, -1) => Dir::North,
            (1, 0) => Dir::East,
            (0, 1) => Dir::South,
            (-1, 0) => Dir::West,
            (1, -1) => Dir::NorthEast,
            (1, 1) => Dir::SouthEast,
            (-1, 1) => Dir::SouthWest,
            (-1, -1) => Dir::NorthWest,
            _ => return Err("nonadjacent leaf".into()),
        };
        step(o, a, a.continuity.next_command_id, d).await?;
        assert_eq!(
            track(h, dance::DANCE_STATUS_TRACK).await?,
            i64::try_from(i)? + 2
        );
        (x, y) = (nx, ny);
    }
    state(h, 7, 3, 3).await?;
    assert_eq!(counts(h).await?, (16, 1, 1));
    say(o, a, ulala, &["mission"]).await?;
    state(h, 8, 4, 1).await?;
    for (i, item) in [10196, 5878, 5876].into_iter().enumerate() {
        super::questpc7_friends_fixtures::mint(o, a, item, 5, 800 + u64::try_from(i)?).await?;
        assert_eq!(carried(h, item).await?, 5);
    }
    say(o, a, ulala, &accept).await?;
    state(h, 9, 4, 2).await?;
    for item in [10196, 5878, 5876] {
        assert_eq!(carried(h, item).await?, 0);
    }
    say(o, a, ulala, &["mission"]).await?;
    state(h, 10, 5, 1).await?;
    activate(o, a, stairs, 1).await?;
    activate(o, a, ray.position, ray.ordinal).await?;
    state(h, 11, 5, 2).await?;
    activate(o, a, chest, 1).await?;
    assert_eq!(carried(h, 10217).await?, 1);
    say(o, a, ulala, &["mission"]).await?;
    state(h, 12, 5, 3).await?;
    say(o, a, ulala, &["mission"]).await?;
    state(h, 13, 6, 1).await?;
    say(o, a, lazaran, &["mission"]).await?;
    state(h, 14, 6, 2).await?;
    // Buy two full pots so a replay cannot fail merely for lack of beer.
    for id in [900, 901] {
        let fence = gameplay_fence(o, a.game_session_id).await?.item_fence();
        let mut beer = reward_request(o, fence, id, "oteryn:item.tibia.i3465")?;
        beer.root_fluid_subtype = Some(3);
        mint_bundle(o, fence, beer).await?;
    }
    assert_eq!(carried(h, 3465).await?, 2);
    assert_eq!(carried(h, 10198).await?, 0);
    for replay in [false, true] {
        if replay {
            replay_firewater(o, a, lazaran).await?;
        } else {
            say(o, a, lazaran, &accept).await?;
        }
        state(h, 15, 6, 3).await?;
        assert_eq!(carried(h, 3465).await?, 1);
        assert_eq!(carried(h, 10198).await?, 1);
        let fence = gameplay_fence(o, a.game_session_id).await?;
        let saved = o
            .root
            .read_character_quest_state(o.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert!(
            saved
                .states()
                .get(dance::QUEST)
                .is_some_and(|s| s.completed)
        );
    }
    Ok(())
}
