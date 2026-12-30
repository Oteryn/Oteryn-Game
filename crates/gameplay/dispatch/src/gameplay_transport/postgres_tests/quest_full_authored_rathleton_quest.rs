//! Premium, an empty backpack, nearby NPCs and travel between plants are arranged.
//! Every right from 1 to 500 comes from Chavis, one report at a time. The reports are shared
//! out between three characters, each beginning with the rights that the one before earned.
use super::classic_quest_native_fixtures::{self as native, walkable};
use super::classic_quests_fixtures::{install_with_offsets, talk};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::quest_collect_owed_fixtures::{receipts, track};
use super::quest_world_callbacks_fixtures::callback;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial_entities::EntityRef};
#[test]
fn earned_votes_from_nothing() -> TestResult {
    journey("rathleton-earned-first", 0, 150)
}

#[test]
fn earned_votes_continue() -> TestResult {
    journey("rathleton-earned-middle", 150, 300)
}

#[test]
fn earned_votes_to_squire() -> TestResult {
    journey("rathleton-earned", 300, 500)
}

/// Earns the rights after `prepared` up to `target`; the last journey also spends them.
fn journey(name: &'static str, prepared: i64, target: i64) -> TestResult {
    let start = std::time::Instant::now();
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, "quest_routes", true, false).await?;
            let result = scenario(&h, prepared, target).await;
            h.cleanup().await?;
            result?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED {name} duration={:?}",
                start.elapsed()
            );
            Ok(())
        })
    })
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

async fn scenario(h: &Harness, prepared: i64, target: i64) -> TestResult {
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
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let report = callbacks
        .iter()
        .find(|r| r.key.ends_with("/oramond/native-roots-report"))
        .ok_or("root report")?;
    let mut plants = Vec::new();
    for i in 1..=report.take[0].count {
        plants.push(
            callback(&format!("oramond/native-roots-{i}"))?
                .selector
                .native
                .ok_or("plant")?,
        );
    }
    let factory = callback("rathleton/factory/citizen")?;
    let gate = factory.selector.position.ok_or("factory gate")?;
    let map =
        super::source_world_crop::node_regions(tile(start), tile(gate), tile(start), content)?;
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
    // Wire capabilities from support/classic_quest_native_fixtures.rs:903-918.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
                15,
                18,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("classic quest capabilities")?;
    let o = &mut owner;
    let a = &mut admitted;
    let election = oteryn_gameplay_world_change::owner::civic::rathleton().ok_or("election")?;
    let [chavis, marvin, alaistar, flint, gulliver] = install_with_offsets(
        o,
        a,
        [
            &report.npc,
            &election.npc,
            "oteryn:npc.alaistar",
            "oteryn:npc.flint",
            "oteryn:npc.captain_gulliver",
        ],
        Some([(0, 1), (1, 1), (2, 1), (-1, 1), (-2, 1)]),
    )
    .await?;
    let products = Sale {
        actor: alaistar,
        key: "oteryn:npc.alaistar",
        item: 21204,
        price: 210,
    };
    let equipment = Sale {
        actor: flint,
        key: "oteryn:npc.flint",
        item: 21168,
        price: 11000,
    };
    let highest = election.ranks.last().ok_or("Squire")?.threshold;
    if prepared > 0 {
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            o,
            a,
            &[(election.rights.clone(), prepared)],
            199,
        )
        .await?;
        o.refresh_quest_session(a.game_session_id, false).await;
    }
    // Direct dispatch does not advance the wire session. Keep its first IDs
    // reserved for slide and factory STEPs and give each direct call a unique ID.
    let mut commands = (a.continuity.next_command_id + 10)..;
    if prepared == 0 {
        voting_board(o, a, h, &mut commands).await?;
        slides(o, a, h, false).await?;
        relocate(o, a, start).await?;
        products.check(o, a, h, &mut commands, false).await?;
        equipment.check(o, a, h, &mut commands, false).await?;
        let denied = speak(o, a, &mut commands, marvin, &["hi", "voting", "boss"]).await?;
        assert!(!denied.is_empty());
        assert_eq!(
            speak(o, a, &mut commands, marvin, &["bosses"]).await?,
            denied
        );
        speak(o, a, &mut commands, marvin, &["bye"]).await?;
    }
    for earned in prepared + 1..=target {
        // Direct dispatch has no source_item_cycle tick between gathering trips.
        o.states.world_gate.lock().map_err(debug)?.begin_turn();
        speak(o, a, &mut commands, chavis, &["hi", "food", "bye"]).await?;
        for plant in &plants {
            approach(o, a, plant.position, None).await?;
            let map = o.bundle_map().ok_or("root map")?;
            let key = placement_key(tile(plant.position), plant.ordinal).ok_or("root placement")?;
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let target = WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            };
            let current = o
                .current_quest_fence(a.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("harvest fence")?;
            let command = UseCommand {
                game_session_id: a.game_session_id,
                command_id: commands.next().ok_or("command")?,
                item_fence: Some(current.item_fence()),
            };
            o.clock_origin -= std::time::Duration::from_secs(2);
            assert_eq!(
                o.use_world_object(a.runtime_actor.ok_or("actor")?, command, target)
                    .await
                    .disposition,
                UseDisposition::Committed,
                "bundle {earned}"
            );
        }
        relocate(o, a, start).await?;
        assert_eq!(
            speak(o, a, &mut commands, chavis, &["hi", "marked bundle"]).await?,
            report.reply
        );
        assert_eq!(track(h, &election.rights).await?, earned);
        speak(o, a, &mut commands, chavis, &["bye"]).await?;
        if earned % 50 == 0 {
            eprintln!("Chavis credited {earned} rights");
        }
    }
    assert_eq!(receipts(h, &report.key, None).await?, target - prepared);
    if target < highest {
        return Ok(());
    }
    assert_eq!(target, highest);
    // https://tibia.fandom.com/index.php?curid=68051&oldid=1141625
    // Marvin tells the player how to request promotion after spending votes.
    let menu = speak(o, a, &mut commands, marvin, &["hi", "voting"]).await?;
    assert!(menu.iter().any(|line| line.contains("promotion")));
    speak(o, a, &mut commands, marvin, &["status", "yes"]).await?;
    assert_eq!(track(h, &election.journal_track).await?, 1);
    let lines: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/quests-dialogue.json"
    ))?;
    let refused = [lines["rathleton_no_promotion"]
        .as_str()
        .ok_or("promotion refusal")?];
    assert_eq!(
        speak(o, a, &mut commands, marvin, &["dungeon"]).await?,
        [lines["rathleton_rank"].as_str().ok_or("topic refusal")?]
    );
    assert_eq!(
        speak(o, a, &mut commands, marvin, &["promotion"]).await?,
        refused
    );
    assert_eq!(track(h, &election.rank_track).await?, 0);
    let mut spent = 0;
    let mut awards = Vec::new();
    // Rathleton Quest/Spoiler, the four successive promotion transcripts.
    let choices = [
        ("shortcut", "catacombs", "shortcut", "catacombs"),
        ("dungeon", "wrath", "dungeon", "wrath of evil"),
        ("boss", "glooth fairy", "bosses", "Glooth Fairy"),
        ("raid", "wild life", "raid", "wild life"),
    ];
    assert_eq!(election.ranks.len(), choices.len());
    for (i, (topic, choice, requested, option)) in choices.into_iter().enumerate() {
        let rank = &election.ranks[i];
        let amount = rank.threshold - spent;
        let promotion = callbacks
            .iter()
            .find(|r| r.key == rank.transition)
            .ok_or("promotion")?;
        speak(
            o,
            a,
            &mut commands,
            marvin,
            &["topic", requested, option, &amount.to_string(), "yes"],
        )
        .await?;
        // A repeated confirmation outside the prompt must not spend a second ballot.
        speak(o, a, &mut commands, marvin, &["yes"]).await?;
        spent = rank.threshold;
        assert_eq!(track(h, &election.rights).await?, highest - spent);
        assert_eq!(track(h, &election.spent_track).await?, spent);
        assert_eq!(track(h, &election.rank_track).await?, i64::try_from(i)?);
        let tally: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(votes),0)::bigint FROM game_world_civic_ballot_totals
             WHERE election_key=$1 AND topic=$2 AND choice=$3",
        )
        .bind(&election.key)
        .bind(topic)
        .bind(choice)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(tally, amount);
        assert_eq!(
            speak(o, a, &mut commands, marvin, &["promotion", "yes"]).await?,
            promotion.reply
        );
        assert_eq!(track(h, &election.rank_track).await?, i64::try_from(i + 1)?);
        awards.push(promotion.achievement.clone().ok_or("rank achievement")?);
        awards.sort();
        let earned: Vec<String> = sqlx::query_scalar(
            "SELECT achievement_key FROM game_account_achievements
             WHERE achievement_key LIKE 'oteryn:achievement/rathleton_%' ORDER BY achievement_key",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(earned, awards);
        eprintln!("Marvin awarded {} at {spent} votes", rank.title);
        assert_eq!(
            speak(o, a, &mut commands, marvin, &["promotion"]).await?,
            refused
        );
        assert_eq!(receipts(h, &rank.transition, None).await?, 1);
        let state = o
            .root
            .read_character_quest_state(o.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(
            state
                .states()
                .get(&election.quest)
                .is_some_and(|s| s.completed),
            spent == highest
        );
        if rank.title == "Commoner" {
            speak(o, a, &mut commands, marvin, &["bye"]).await?;
            products.check(o, a, h, &mut commands, true).await?;
            speak(o, a, &mut commands, marvin, &["hi", "voting"]).await?;
        }
        if rank.title == "Inhabitant" {
            speak(o, a, &mut commands, marvin, &["bye"]).await?;
            equipment.check(o, a, h, &mut commands, true).await?;
            let before = super::questpc8_trader::gold(h).await?;
            let denied = speak(o, a, &mut commands, gulliver, &["hi", "krailos"]).await?;
            assert_eq!(denied, ["I'm sorry but I don't sail there."]);
            speak(o, a, &mut commands, gulliver, &["yes", "bye"]).await?;
            assert_eq!(at(o, a).await?, start);
            assert_eq!(super::questpc8_trader::gold(h).await?, before);
            speak(o, a, &mut commands, marvin, &["hi", "voting"]).await?;
        }
        if rank.title == "Citizen" {
            speak(o, a, &mut commands, marvin, &["bye"]).await?;
            speak(o, a, &mut commands, gulliver, &["hi"]).await?;
            for (port, fare) in [
                ("Edron", 110),
                ("Venore", 130),
                ("Port Hope", 200),
                ("Issavi", 120),
                ("Krailos", 60),
                ("Krailos", 60),
            ] {
                let reply =
                    speak(o, a, &mut commands, gulliver, &[&port.to_ascii_lowercase()]).await?;
                assert_eq!(
                    reply,
                    [format!("Do you seek a passage to {port} for {fare} gold?")]
                );
            }
            speak(o, a, &mut commands, gulliver, &["bye"]).await?;
            slides(o, a, h, true).await?;
            slides(o, a, h, true).await?;
            assert_eq!(track(h, &election.rank_track).await?, 3);
            approach(o, a, gate, factory.teleport).await?;
            let near = at(o, a).await?;
            assert_ne!(Some(near), factory.teleport, "approach from outside");
            let direction = if near.x < gate.x {
                StepDirection::East
            } else if near.x > gate.x {
                StepDirection::West
            } else if near.y < gate.y {
                StepDirection::South
            } else {
                StepDirection::North
            };
            native::expect_step(o, a, direction, StepDisposition::Moved).await?;
            assert_eq!(at(o, a).await?, factory.teleport.ok_or("factory landing")?);
            assert!(factory.is_read_only());
            assert_eq!(receipts(h, &factory.key, None).await?, 0);
            relocate(o, a, start).await?;
            speak(o, a, &mut commands, marvin, &["hi", "voting"]).await?;
        }
    }
    Ok(())
}

async fn speak(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    commands: &mut std::ops::RangeFrom<u64>,
    npc: EntityRef,
    words: &[&str],
) -> TestResult<Vec<String>> {
    let mut reply = Vec::new();
    for word in words {
        let command = commands.next().ok_or("command")?;
        reply = talk(o, a, npc, command, word).await?;
    }
    Ok(reply)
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

async fn approach(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    pos: Position,
    exclude: Option<Position>,
) -> TestResult {
    let near = [
        Position {
            x: pos.x - 1,
            ..pos
        },
        Position {
            x: pos.x + 1,
            ..pos
        },
        Position {
            y: pos.y - 1,
            ..pos
        },
        Position {
            y: pos.y + 1,
            ..pos
        },
    ]
    .into_iter()
    .find(|&cell| Some(cell) != exclude && walkable(o, cell))
    .ok_or_else(|| format!("no approach to {pos:?}"))?;
    relocate(o, a, near).await
}

// The previous period's tally is World history, independent of this character.
async fn voting_board(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
    commands: &mut std::ops::RangeFrom<u64>,
) -> TestResult {
    use oteryn_protocol_oteryn::chat::ChatLine;
    let election = oteryn_gameplay_world_change::owner::civic::rathleton().ok_or("election")?;
    let day: i64 = sqlx::query_scalar(
        "SELECT (game_server_save_day(clock_timestamp()) - DATE '1970-01-01')::bigint",
    )
    .fetch_one(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_world_civic_ballot_totals (world_id,election_key,period,topic,choice,votes)
        SELECT encode($1,'hex')::uuid,$2,$3,topic,choice,1 FROM (VALUES ('shortcut','fungi'),('dungeon','golem'),('boss','lisa')) AS closed(topic,choice)")
        .bind(id(42).as_slice()).bind(&election.key).bind(election.period(day).ok_or("period")?-1)
        .execute(&h.pool).await?;
    let board = Position {
        x: 33670,
        y: 31882,
        floor: -5,
    };
    for expected in [
        UseDisposition::TooFar,
        UseDisposition::Committed,
        UseDisposition::Committed,
    ] {
        if expected == UseDisposition::Committed {
            approach(o, a, board, None).await?;
        }
        o.states.chat.drain(a.game_session_id);
        let fence = o
            .current_quest_fence(a.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("board fence")?;
        let command = UseCommand {
            game_session_id: a.game_session_id,
            command_id: commands.next().ok_or("command")?,
            item_fence: Some(fence.item_fence()),
        };
        o.clock_origin -= std::time::Duration::from_secs(2);
        let map = o.bundle_map().ok_or("board map")?;
        let key = placement_key(tile(board), 1).ok_or("board key")?;
        let target = WorldObjectTarget {
            placement: [map.overlay.base().digest().as_slice(), &key.to_be_bytes()].concat(),
            expected_revision: map.facts.object_revision(key),
        };
        assert_eq!(
            o.use_world_object(a.runtime_actor.ok_or("actor")?, command, target)
                .await
                .disposition,
            expected
        );
        let mut lines = Vec::new();
        while let Some(line) = o.states.chat.next_line(a.game_session_id, true, None) {
            lines.push(line);
            o.states.chat.delivered(a.game_session_id);
        }
        let messages: Vec<_> = lines
            .iter()
            .filter_map(|line| match line {
                ChatLine::System { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        if expected == UseDisposition::TooFar {
            assert!(messages.is_empty());
        } else {
            assert_eq!(
                messages,
                [
                    "The citizens of Rathleton voted for the shortcut back from the fungi.",
                    "The citizens of Rathleton voted for the golems in the dungeon.",
                    "The citizens of Rathleton voted for Lisa."
                ]
            );
        }
    }
    Ok(())
}

struct Sale {
    actor: EntityRef,
    key: &'static str,
    item: u32,
    price: i64,
}

impl Sale {
    async fn check(
        &self,
        o: &mut ComposedFreshAdmission<'_, '_, '_>,
        a: &mut AdmittedSession,
        h: &Harness,
        commands: &mut std::ops::RangeFrom<u64>,
        unlocked: bool,
    ) -> TestResult {
        use super::questpc8_trader as trader;
        use oteryn_protocol_oteryn::npc_service::NpcTradeSide;
        // The journey that spends the rights starts without the refused sale's item.
        if trader::quantity(h, self.item).await? == 0 {
            trader::prepare_item(o, a, self.item, 1, u64::from(self.item)).await?;
        }
        assert_eq!(trader::quantity(h, self.item).await?, 1);
        let before = trader::gold(h).await?;
        speak(o, a, commands, self.actor, &["hi", "trade"]).await?;
        let intent = trader::trade_intent(
            o,
            self.actor,
            self.key,
            &format!("oteryn:item.tibia.i{}", self.item),
            NpcTradeSide::Sell,
        )
        .await?;
        assert_eq!(i64::try_from(intent.expected_unit_price)?, self.price);
        let number = commands.next().ok_or("sale command")?;
        if !unlocked {
            use crate::gameplay_transport::npc_trade_command::NpcTradeStep;
            use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
            let result = o
                .npc_trade(
                    a.runtime_actor.ok_or("actor")?,
                    trader::command(o, a, number).await?,
                    intent,
                )
                .await;
            assert!(
                matches!(result,NpcTradeStep::Refused(refusal) if refusal.disposition == NpcIntentDisposition::Stale)
            );
        } else {
            trader::sell(o, a, intent, number, true).await?;
            trader::sell(o, a, intent, number, true).await?;
        }
        assert_eq!(trader::quantity(h, self.item).await?, i64::from(!unlocked));
        assert_eq!(
            trader::gold(h).await?,
            before + if unlocked { self.price } else { 0 }
        );
        speak(o, a, commands, self.actor, &["bye"]).await?;
        Ok(())
    }
}

// Each landing is one tile west of the opposite slide. Walk back without
// staging the return trip when the first leg succeeded.
async fn slides(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    citizen: bool,
) -> TestResult {
    let outbound = callback("travel/oramond-42630")?;
    let inbound = callback("travel/oramond-42631")?;
    let dock = inbound.teleport.ok_or("dock")?;
    let city = outbound.teleport.ok_or("city")?;
    relocate(o, a, dock).await?;
    for (passage, origin, landing) in [(&outbound, dock, city), (&inbound, city, dock)] {
        if !citizen && origin == city {
            relocate(o, a, city).await?;
        }
        assert_eq!(at(o, a).await?, origin);
        native::expect_step(o, a, StepDirection::East, StepDisposition::Moved).await?;
        assert_eq!(at(o, a).await?, if citizen { landing } else { origin });
        assert!(passage.is_read_only());
        assert_eq!(receipts(h, &passage.key, None).await?, 0);
    }
    Ok(())
}
