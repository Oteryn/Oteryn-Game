use super::engenc_asura_dispatch_fixtures as palace;
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use std::sync::Arc;

use super::{
    AdmittedSession, ComposedFreshAdmission,
    classic_quests_fixtures::{install_positions, progress, talk},
    creature_death_fixtures::{drain_deaths, queue_death_at},
    kill_reward_e2e_fixtures::scenario_thread,
    quest_world_callbacks_fixtures::callback,
    questpc8_mystery_geometry_fixtures::arrive,
    threatened_dreams_treasure::use_site,
};
use crate::content::npc_catalogue::quest_shops;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::map::overlay::TilePos;

use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{StepDirection, StepDisposition},
};
use std::time::Instant;

/// The ten hoards take fifty dragons each, so the journey runs in three cases.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    /// Tarun's lost brother, with the whole palace.
    LostBrother,
    /// The skeleton and the first five hoards, earned from zero.
    FirstHoards,
    /// The last five hoards and the achievement, from five saved claims.
    LastHoards,
}

/// The hoards that the first hunting case takes and the second one finds saved.
const FIRST_HOARDS: i64 = 5;

#[test]
fn adventurers_guild_journey() -> TestResult {
    part(Part::LostBrother)
}

#[test]
fn adventurers_guild_first_hoards() -> TestResult {
    part(Part::FirstHoards)
}

#[test]
fn adventurers_guild_last_hoards() -> TestResult {
    part(Part::LastHoards)
}

fn part(part: Part) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "adventurers_guild", false, false).await?;
        scenario_thread::with_fixture(h, async move |h| exercise(h, part).await).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED adventurers_guild {part:?} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// The action selectors have no coordinates. Use the native placements verified
// in great_dragon_hunt_fixtures, plus the position-selected remains square.
const EXPLORER: TilePos = TilePos {
    x: 33007,
    y: 32607,
    floor: -8,
};
const HOARD: TilePos = TilePos {
    x: 33010,
    y: 32638,
    floor: -5,
};
const LAIR: TilePos = TilePos {
    x: 32989,
    y: 32623,
    floor: -7,
};

async fn exercise(h: &Harness, part: Part) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let placement =
        super::npc_placement_fixtures::published("oteryn:npc.tarun")?.ok_or("Tarun placement")?;
    let mut tarun: Position = serde_json::from_value(placement["cell"].clone())?;
    tarun.floor = -tarun.floor;
    let start = Position {
        x: tarun.x + 1,
        ..tarun
    };
    let mut sites = vec![
        tarun,
        palace::start(palace::FULL_JOURNEY)?,
        callback("the-lost-brother-remains")?
            .selector
            .position
            .ok_or("remains")?,
    ];
    for pos in [EXPLORER, HOARD, LAIR] {
        sites.push(Position {
            x: pos.x,
            y: pos.y,
            floor: pos.floor,
        });
    }
    let bindings =
        oteryn_gameplay_quests::quest::authored_bindings::Bindings::parse(include_bytes!(
            "../../../../../../content/quests/authored-bindings/engenc-asura-palace.json"
        ))?;
    for cb in bindings.world_callbacks() {
        sites.extend(cb.selector.native.iter().map(|site| site.position));
        if let Some(room) = &cb.effects.encounter {
            sites.extend([room.room_min, room.room_max]);
            sites.extend(room.players.iter().flat_map(|p| [p.from, p.to]));
            sites.extend(room.monsters.iter().map(|m| m.position));
        }
    }
    eprintln!("POSTGRES_GUILD loading published world");
    let world = super::qc_pinned_world::crop(native, start, &sites)?;
    let origin = super::quest_world_callbacks_fixtures::local(start);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        )
        .ok_or("native Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("quest log")?,
    );
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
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
    let template = StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    assert!(
        owner
            .progression_binding(admitted.game_session_id)
            .is_some()
    );
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;

    if part == Part::LostBrother {
        lost_brother(&mut owner, &mut admitted, h, &authority, tarun).await
    } else {
        hunt(&mut owner, &mut admitted, h, &authority, part).await
    }
}

async fn lost_brother(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    tarun_cell: Position,
) -> TestResult {
    let remains = callback("the-lost-brother-remains")?;
    let track = &remains.storage[0].track;
    let rules: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/dialogues/quest-rules-supplemental/lost-brother.json"
    ))?;
    assert_eq!(rules["quest"], remains.quest);
    let guild = rules["tracks"][1]["key"].as_str().ok_or("guild")?;
    let npc = rules["rules"][0]["npc"].as_str().ok_or("Tarun")?;
    let shop = quest_shops::shops()?
        .iter()
        .find(|s| s.npc == npc)
        .ok_or("shop")?;
    assert!(!shop.offers.is_empty());
    let check_trade = |value, expected| {
        for offer in &shop.offers {
            assert_eq!(
                quest_shops::eligible(offer, |r| {
                    assert_eq!(&r.track, track);
                    Some(value)
                }),
                expected
            );
        }
    };
    let [tarun] = install_positions(owner, admitted, [npc], [tarun_cell]).await?;
    assert_eq!(progress(owner, admitted, authority, guild).await?, 0);
    talk(owner, admitted, tarun, 2010, "hi").await?;
    assert!(
        !talk(owner, admitted, tarun, 2011, "mission")
            .await?
            .is_empty()
    );
    talk(owner, admitted, tarun, 2012, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, guild).await?, 1);
    assert_eq!(progress(owner, admitted, authority, track).await?, 1);
    let reward = || async {
        let result: (i64, i64) = sqlx::query_as(
            "SELECT total_experience, (SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances \
             WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i3039') \
             FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        Ok::<_, sqlx::Error>(result)
    };

    let before = reward().await?;
    assert_eq!(
        talk(owner, admitted, tarun, 2013, "mission").await?,
        ["I hope you will find my brother."]
    );
    assert_eq!(reward().await?, before);
    assert_eq!(progress(owner, admitted, authority, track).await?, 1);
    eprintln!("POSTGRES_GUILD accepted Tarun mission");
    let entrance = palace::start(palace::FULL_JOURNEY)?;
    arrive(
        owner,
        admitted,
        TilePos {
            x: entrance.x,
            y: entrance.y,
            floor: entrance.floor,
        },
    )
    .await?;
    scenario_thread::pin_future(|| palace::exercise(owner, admitted, h, palace::FULL_JOURNEY))
        .await?;
    assert_eq!(
        super::lost_brother_fixtures::palace_raider_grants(h).await?,
        0
    );
    eprintln!("POSTGRES_GUILD completed palace");
    let bones = remains.selector.position.ok_or("bones")?;
    arrive(
        owner,
        admitted,
        TilePos {
            x: bones.x - 1,
            y: bones.y,
            floor: bones.floor,
        },
    )
    .await?;
    let (step, _) = owner
        .paced_step(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            StepDirection::East,
        )
        .await;
    assert_eq!(step.disposition, StepDisposition::Moved);
    assert!(
        owner
            .observe_movement_effects(0)
            .iter()
            .any(|(_, pos, effect)| {
                (pos.x, pos.y, pos.floor, *effect) == (bones.x, bones.y, bones.floor, 15)
            }),
        "the warning needs the green magic cue at the remains"
    );
    let found = progress(owner, admitted, authority, track).await?;
    assert_eq!(found, 2);
    check_trade(found, false);
    arrive(
        owner,
        admitted,
        TilePos {
            x: tarun_cell.x + 1,
            y: tarun_cell.y,
            floor: tarun_cell.floor,
        },
    )
    .await?;
    talk(owner, admitted, tarun, 2014, "hi").await?;
    let before = reward().await?;
    assert!(
        !talk(owner, admitted, tarun, 2015, "mission")
            .await?
            .is_empty()
    );
    let reported = progress(owner, admitted, authority, track).await?;
    assert_eq!(reported, 3);
    check_trade(reported, true);
    assert_eq!(reward().await?, (before.0 + 3000, before.1 + 1));
    talk(owner, admitted, tarun, 2016, "mission").await?;
    assert_eq!(reward().await?, (before.0 + 3000, before.1 + 1));
    assert_eq!(
        super::lost_brother_fixtures::palace_raider_grants(h).await?,
        1,
        "both personal palace milestones were earned"
    );
    Ok(())
}

async fn hunt(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    part: Part,
) -> TestResult {
    let explorer = callback("great-dragon-hunt-explorer")?;
    let hoard = callback("great-dragon-hunt-hoard")?;
    assert_eq!(explorer.quest, hoard.quest);
    let skeleton = &explorer.storage[0].track;
    let kills = &hoard.storage[0];
    let achievement = hoard
        .effects
        .achievement_at
        .as_ref()
        .ok_or("hoard milestone")?;
    let claims = &achievement.track;
    assert_eq!(kills.minimum, 50);
    assert_eq!(achievement.minimum, 10);
    assert_eq!(progress(owner, admitted, authority, skeleton).await?, 0);
    arrive(
        owner,
        admitted,
        TilePos {
            x: EXPLORER.x + 1,
            ..EXPLORER
        },
    )
    .await?;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Dragon hunter", owner.owner_now());
    // The palace journal consumes commands on its own copy of the session.
    // Dispatch USE directly with fresh command IDs and current item fences.
    let site = |p: TilePos| Position {
        x: p.x,
        y: p.y,
        floor: p.floor,
    };
    for (cmd, expected) in [
        (4000, UseDisposition::Committed),
        (4001, UseDisposition::Rejected),
    ] {
        assert_eq!(
            use_site(owner, admitted, site(EXPLORER), cmd).await?,
            expected
        );
    }
    assert_eq!(progress(owner, admitted, authority, skeleton).await?, 1);
    assert_eq!(
        progress(owner, admitted, authority, &explorer.storage[1].track).await?,
        1
    );
    let scales: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances
          WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i5882'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(scales, 1);
    let at_hoard = TilePos {
        x: HOARD.x - 1,
        ..HOARD
    };
    arrive(owner, admitted, at_hoard).await?;
    assert_eq!(
        use_site(owner, admitted, site(HOARD), 4002).await?,
        UseDisposition::Rejected
    );
    let lines = owner.states.chat.drain(admitted.game_session_id);
    assert!(lines.iter().any(|line|matches!(line,oteryn_protocol_oteryn::chat::ChatLine::Private{text,..}
        if text == "You try to pick a treasure, but you hear further dragons approaching. You should kill some more before picking out something.")));
    // Two ordinary backpacks have room even for ten consecutive gem trios.
    use super::quest_collect_owed_fixtures::{mint_bundle, move_item, reward_request};
    use crate::gameplay_transport::{
        item_move::{LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };
    let fence = admitted.item_fence.ok_or("backpack fence")?;
    let bag = mint_bundle(
        owner,
        fence,
        reward_request(owner, fence, 2900, "oteryn:item.tibia.i2854")?,
    )
    .await?;
    let mut move_command = 3000;
    // Corpses persist between rounds. Use both directions of adjacent walkable
    // tiles to give every round its own corpse stack.
    use crate::content::{CollisionClass, LogicalCell};
    #[derive(serde::Deserialize)]
    struct HuntingGrounds {
        areas: Vec<(u16, u16, u16, u16, i8)>,
    }
    let grounds: HuntingGrounds = serde_json::from_str(include_str!(
        "../../../../../../content/quests/dragon-hunt-areas.json"
    ))?;
    let (x0, y0, x1, y1, floor) = grounds
        .areas
        .into_iter()
        .find(|&(x0, y0, x1, y1, z)| {
            z == LAIR.floor && (x0..=x1).contains(&LAIR.x) && (y0..=y1).contains(&LAIR.y)
        })
        .ok_or("published lair")?;
    let cells = &owner.movement_cells;
    let walkable = |x: u16, y: u16| {
        matches!(
            cells.index().lookup(
                cells.scope(),
                LogicalCell {
                    x: i32::from(x),
                    y: i32::from(y),
                    z: -i32::from(floor)
                }
            ),
            Ok(CollisionClass::Walkable)
        )
    };
    let mut hunting_tiles = (y0..=y1)
        .flat_map(|y| (x0..x1).step_by(2).map(move |x| (x, y)))
        .filter(|&(x, y)| walkable(x, y) && walkable(x + 1, y))
        .flat_map(|(x, y)| [(x, y, x + 1), (x + 1, y, x)])
        .take(usize::try_from(achievement.minimum)?)
        .collect::<Vec<_>>()
        .into_iter();
    assert_eq!(hunting_tiles.len(), usize::try_from(achievement.minimum)?);
    assert_eq!(FIRST_HOARDS * 2, achievement.minimum);
    let rounds = if part == Part::FirstHoards {
        1..=FIRST_HOARDS
    } else {
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            owner,
            admitted,
            &[(claims.clone(), FIRST_HOARDS)],
            94,
        )
        .await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        FIRST_HOARDS + 1..=achievement.minimum
    };
    let last_round = *rounds.end();
    let mut damage = 1000;
    for round in rounds {
        assert_eq!(
            progress(owner, admitted, authority, claims).await?,
            round - 1
        );
        assert_eq!(progress(owner, admitted, authority, &kills.track).await?, 0);
        let (x, y, player_x) = hunting_tiles.next().ok_or("walkable lair pair")?;
        arrive(
            owner,
            admitted,
            TilePos {
                x: player_x,
                y,
                floor,
            },
        )
        .await?;
        let spawn = super::quest_world_callbacks_fixtures::local(Position { x, y, floor });
        for n in 1..=kills.minimum {
            let creature = if n % 2 == 0 {
                "oteryn:creature.dragon_lord"
            } else {
                "oteryn:creature.dragon"
            };
            let target =
                queue_death_at(owner, admitted, creature, damage, None, Some(spawn)).await?;
            damage += 1;
            drain_deaths(owner, admitted, &[target]).await?;
            assert_eq!(
                progress(owner, admitted, authority, &kills.track).await?,
                n,
                "round {round}, {creature}"
            );
        }
        arrive(owner, admitted, at_hoard).await?;
        let cmd = 4010 + u64::try_from(round)?;
        assert_eq!(
            use_site(owner, admitted, site(HOARD), cmd).await?,
            UseDisposition::Committed,
            "round {round}"
        );
        assert_eq!(progress(owner, admitted, authority, &kills.track).await?, 0);
        assert_eq!(progress(owner, admitted, authority, claims).await?, round);
        let minted: Vec<(String, i64, Vec<u8>)> = sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity::bigint, uuid_send(i.item_instance_id)
             FROM game_reward_claim_mint_receipts m JOIN game_item_instances i
               ON i.item_instance_id=m.item_instance_id OR i.item_instance_id IN (
                 SELECT (extra->>'item_instance_id')::uuid
                 FROM jsonb_array_elements(m.additional_plan) extra)
             WHERE m.game_session_id=encode($1,'hex')::uuid AND m.command_id=$2::text::numeric
               AND i.lifecycle=1 ORDER BY 1",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .bind(cmd.to_string())
        .fetch_all(&h.pool)
        .await?;
        let valid = hoard
            .effects
            .item_reward
            .iter()
            .chain(&hoard.effects.alternative_rewards)
            .any(|reward| {
                let mut expected = vec![(reward.item.as_str(), i64::from(reward.count))];
                expected.extend(
                    reward
                        .additional
                        .iter()
                        .map(|r| (r.item.as_str(), i64::from(r.count))),
                );
                expected.sort_unstable();
                minted
                    .iter()
                    .map(|(key, n, _)| (key.as_str(), *n))
                    .eq(expected)
            });
        assert!(valid, "round {round}: {minted:?}");
        // The Great Dragon Hunt Quest/Spoiler, Method. A gem bundle has
        // three item instances but produces one line for the entire reward.
        let description = match minted.first().map(|(key, _, _)| key.as_str()) {
            Some("oteryn:item.tibia.i3035") => "some platinum coins",
            Some("oteryn:item.tibia.i3029") => "some gems",
            Some("oteryn:item.tibia.i3089") => "a precious ring",
            Some("oteryn:item.tibia.i3039") => "a red gem",
            Some("oteryn:item.tibia.i237") => "some mana potions",
            Some("oteryn:item.tibia.i236") => "some health potions",
            _ => return Err("unknown hoard reward".into()),
        };
        let expected = format!(
            "It is impossible to take along all of the treasures here. But you pick out {description}"
        );
        let lines = owner.states.chat.drain(admitted.game_session_id);
        assert_eq!(
            lines.iter().filter(|line| matches!(line,
                oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. } if text == &expected
            )).count(),
            1,
            "hoard feedback for round {round}"
        );
        let grants: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(&hoard.achievements[0])
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(grants, i64::from(round == achievement.minimum));
        if part == Part::FirstHoards {
            for (_, _, item) in &minted {
                assert_eq!(
                    move_item(
                        owner,
                        admitted.runtime_actor.ok_or("actor")?,
                        fence,
                        move_command,
                        item.as_slice().try_into()?,
                        LoopTarget::Container(ItemKey::Instance(bag))
                    )
                    .await,
                    LoopMoveResult::Committed
                );
                move_command += 1;
            }
        }
        eprintln!("POSTGRES_HOARD round={round} items={}", minted.len());
    }
    assert_eq!(
        use_site(owner, admitted, site(HOARD), 4100).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        progress(owner, admitted, authority, claims).await?,
        last_round
    );
    Ok(())
}
