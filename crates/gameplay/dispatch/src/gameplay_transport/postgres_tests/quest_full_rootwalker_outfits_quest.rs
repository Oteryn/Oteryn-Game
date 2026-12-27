//! Earn the Podzilla prerequisite on a fresh character. Only Premium, level,
//! travel between sites, and externally traded items are prepared.
use super::classic_quest_native_fixtures as native;
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::m39_bone_journey_fixtures::carried;
use super::quest_collect_owed_fixtures::{receipts, track};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    podzilla,
    world_callbacks::{self, Callback, NativeSelector, Position},
};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::time::Instant;

#[test]
fn rootwalker_outfits_from_edron() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "rootwalker",
        256 << 20,
        || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "rootwalker", true, false).await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED rootwalker_outfits_from_edron duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn object<'a>(callbacks: &'a [Callback], key: &str) -> TestResult<&'a NativeSelector> {
    callbacks
        .iter()
        .find(|c| c.quest == podzilla::QUEST && c.key.rsplit('/').next() == Some(key))
        .and_then(|c| c.selector.native.as_ref())
        .ok_or_else(|| format!("Podzilla object {key}").into())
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
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let bindings = catalogue.authored_bindings().ok_or("authored bindings")?;
    let quest = bindings
        .quests
        .iter()
        .find(|q| q.quest == podzilla::QUEST)
        .ok_or("Podzilla")?;
    let level = quest.admission.as_ref().ok_or("admission")?.minimum_level;
    let callbacks = world_callbacks::load_for(catalogue)?;
    let landfall = object(&callbacks, "landfall")?;
    let start = landfall.position;
    let end = object(&callbacks, "cut-roots")?.position;
    let (map, diagnostics) = super::source_world_crop::compiled_regions_with_diagnostics(
        TilePos {
            x: start.x,
            y: start.y,
            floor: object(&callbacks, "final-generator")?.position.floor,
        },
        tile(Position {
            floor: start.floor,
            ..end
        }),
        tile(start),
        generation.native_gameplay().ok_or("native")?,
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
        32,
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
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.clone()));
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let pin = owner.runtime.lock().await.content_pin().clone();
    super::e2e_mkt_rows::record_activation(h, &pin).await?;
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

    let items = &[
        ("oteryn:item.tibia.i48514", 1),
        ("oteryn:item.tibia.i48515", 1),
        ("oteryn:item.tibia.i3031", 2),
    ];
    super::item_look_fixtures::seed_main_backpack(h, items).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    assert_eq!(at(&owner, &admitted).await?, start);

    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, level)
        .await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(&owner, &admitted).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    let o = &mut owner;
    let a = &mut admitted;
    // A provisional decoration can share the tile. Require the actual selector
    // (including top-level ordinal and appearance) on the compiled stack.
    for callback in callbacks.iter().filter(|c| c.quest == podzilla::QUEST) {
        let selector = callback
            .selector
            .native
            .as_ref()
            .ok_or("Podzilla selector")?;
        let p = selector.position;
        let placement =
            crate::map::view::placement_key(tile(p), selector.ordinal).ok_or("placement")?;
        let diagnostic = diagnostics
            .iter()
            .find(|d| (d.x, d.y, d.floor) == (p.x, p.y, p.floor));
        assert!(
            crate::gameplay_transport::quest_callbacks::matches(
                o.bundle_map().ok_or("map")?,
                callback,
                placement
            ),
            "{} {selector:?} {diagnostic:?}",
            callback.key
        );
    }
    let npc = |key: &str| {
        bindings
            .reward_callbacks()
            .find(|c| c.quest == podzilla::QUEST && c.key.rsplit('/').next() == Some(key))
            .map(|c| c.npc.as_str())
            .ok_or("Podzilla NPC")
    };
    let names = [
        npc("expedition")?,
        npc("passage")?,
        npc("clues")?,
        npc("leader")?,
        npc("sprout")?,
    ];
    let mut places = [start; 5];
    for (p, key) in places.iter_mut().zip(names) {
        let row = super::npc_placement_fixtures::published(key)?.ok_or("NPC placement")?;
        *p = position(&row["cell"])?;
    }
    let [gunther, captain, atui, lips, sentinel] = install_positions(o, a, names, places).await?;
    for item in [48514, 48515] {
        assert_eq!(
            use_item(o, a, item).await?,
            UseDisposition::RequirementNotMet
        );
        assert_eq!(carried(h, item).await?, 1);
    }
    assert!(grants(h).await?.is_empty());
    approach(o, a, places[0]).await?;
    talk(o, a, gunther, 601, "hi").await?;
    talk(o, a, gunther, 602, "yes").await?;
    assert_eq!(track(h, podzilla::TRACK).await?, 0);
    talk(o, a, gunther, 603, "mission").await?;
    talk(o, a, gunther, 604, "yes").await?;
    assert_eq!(track(h, podzilla::TRACK).await?, 1);
    talk(o, a, gunther, 605, "bye").await?;
    relocate(o, a, start).await?;
    talk(o, a, captain, 606, "hi").await?;
    talk(o, a, captain, 607, "gunther").await?;
    assert_eq!(track(h, podzilla::TRACK).await?, 2);
    talk(o, a, captain, 608, "bye").await?;
    assert_eq!(
        native::use_object(o, a, start, landfall.ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(track(h, podzilla::TRACK).await?, 3);
    assert_eq!(
        at(o, a).await?,
        callbacks
            .iter()
            .find(|c| c.key.ends_with("/podzilla/landfall"))
            .and_then(|c| c.teleport)
            .ok_or("arrival")?
    );

    talk(o, a, atui, 609, "hi").await?;
    talk(o, a, atui, 610, "help").await?;
    assert_eq!(track(h, podzilla::TRACK).await?, 4);
    assert_eq!(carried(h, 48510).await?, 1);
    super::qengine_rewards_fixtures::talk(o, a, atui, 611, "help").await?;
    assert_eq!(
        receipts(h, "oteryn:quest-reward/podzilla/clues", None).await?,
        1
    );
    assert_eq!(carried(h, 48510).await?, 1);
    talk(o, a, atui, 612, "bye").await?;
    assert_eq!(use_item(o, a, 48510).await?, UseDisposition::Committed);
    assert_eq!(carried(h, 48510).await?, 0);
    assert_eq!(track(h, podzilla::TRACK).await?, 5);
    approach(o, a, places[3]).await?;
    talk(o, a, lips, 613, "hi").await?;
    super::qengine_rewards_fixtures::talk(o, a, lips, 614, "leader").await?;
    assert!(grants(h).await?.is_empty());
    talk(o, a, lips, 615, "worth").await?;
    assert_eq!(track(h, podzilla::TRACK).await?, 6);
    assert_eq!(carried(h, 48413).await?, 1);
    talk(o, a, lips, 616, "bye").await?;
    eprintln!("Podzilla expedition, passage, landfall, Demon Root and sickle verified");
    let mut command = 10000;
    enter(o, a, &callbacks, "roots-entry", &mut command).await?;
    let cuts = object(&callbacks, "cut-roots")?;
    approach(o, a, cuts.position).await?;
    let quota = |suffix: &str| {
        quest
            .tracks
            .iter()
            .find(|t| t.key.ends_with(suffix))
            .ok_or("quota")
    };
    let cut_track = quota("/cuts")?;
    let rules: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/podzilla-actions.json"
    )))?;
    let interval =
        std::time::Duration::from_micros(rules["cut_interval_us"].as_u64().ok_or("cut interval")?);
    for count in 1..=cut_track.maximum {
        o.clock_origin -= interval;
        assert_eq!(
            native::use_tool(o, a, 48413, cuts.position, cuts.ordinal, 0).await?,
            UseDisposition::Committed,
            "cut {count}"
        );
        assert_eq!(track(h, &cut_track.key).await?, count);
    }
    approach(o, a, places[3]).await?;
    talk(o, a, lips, 617, "hi").await?;
    talk(o, a, lips, 618, "worth").await?;
    assert_eq!(track(h, podzilla::TRACK).await?, 7);
    talk(o, a, lips, 619, "bye").await?;
    activate(o, a, &callbacks, "bloom-entry").await?;
    assert_eq!(track(h, podzilla::TRACK).await?, 8);
    let spawns: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/spawns/spawns-crystal-201189f8.json"
    )))?;
    for stage in ["bloom-defense", "sprout-defense", "cocoons"] {
        let counter = quest
            .stages
            .iter()
            .find_map(|s| match &s.trigger {
                oteryn_gameplay_quests::quest::authored_bindings::Trigger::Kill { counter }
                    if s.key == stage =>
                {
                    Some(counter)
                }
                _ => None,
            })
            .ok_or("kill stage")?;
        let area = counter.death_area.ok_or("kill area")?;
        let cell = spawns["records"]
            .as_array()
            .ok_or("spawn records")?
            .iter()
            .flat_map(|r| r["declaration"]["points"].as_array().into_iter().flatten())
            .filter(|p| p["creature"] == counter.creature)
            .map(|p| position(&p["cell"]))
            .collect::<TestResult<Vec<_>>>()?
            .into_iter()
            .find(|p| {
                area.contains([i32::from(p.x), i32::from(p.y), -i32::from(p.floor)])
                    && native::walkable(o, *p)
            })
            .ok_or("published quest spawn")?;
        approach(o, a, cell).await?;
        for count in 1..=counter.maximum {
            command += 1;
            let target = super::creature_death_fixtures::queue_death_at(
                o,
                a,
                &counter.creature,
                command,
                None,
                Some(super::quest_world_callbacks_fixtures::local(cell)),
            )
            .await?;
            super::creature_death_fixtures::drain_deaths(o, a, &[target]).await?;
            assert_eq!(track(h, &counter.track).await?, count, "{stage}");
        }
        assert_eq!(
            Some(track(h, podzilla::TRACK).await?),
            counter.advance_gate_to
        );
        if stage == "bloom-defense" {
            let dew = quota("/dew")?;
            let heart = object(&callbacks, "soothe-heart")?;
            approach(o, a, heart.position).await?;
            for count in 1..=dew.maximum {
                assert_eq!(
                    native::use_object(o, a, heart.position, heart.ordinal).await?,
                    UseDisposition::Committed,
                    "dew {count}"
                );
                assert_eq!(track(h, &dew.key).await?, count);
            }
            approach(o, a, places[4]).await?;
            talk(o, a, sentinel, 620, "hi").await?;
            talk(o, a, sentinel, 621, "help").await?;
            assert_eq!(track(h, podzilla::TRACK).await?, 10);
            talk(o, a, sentinel, 622, "bye").await?;
        }
    }
    enter(o, a, &callbacks, "coin-toss-entry", &mut command).await?;
    activate(o, a, &callbacks, "weakened-barrier").await?;
    activate(o, a, &callbacks, "coin-toss").await?;
    assert_eq!(track(h, podzilla::TRACK).await?, 13);
    assert_eq!(carried(h, 3031).await?, 1);
    activate(o, a, &callbacks, "descent").await?;
    enter(o, a, &callbacks, "rootkraken-entry", &mut command).await?;
    for key in ["vortex", "barrier-west", "barrier-east", "final-generator"] {
        activate(o, a, &callbacks, key).await?;
    }
    assert_eq!(carried(h, 3031).await?, 0);
    assert_eq!(track(h, &quota("/generator")?.key).await?, 1);
    let bosses =
        super::engworldchg_journals_fixtures::live_creatures(o, podzilla::ROOTKRAKEN_ACTOR).await?;
    assert_eq!(bosses.len(), 1);
    super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
        o,
        a,
        bosses[0],
        command + 1,
        podzilla::ROOTKRAKEN_ACTOR,
    )
    .await?;
    assert_eq!(track(h, &quota("/rootkraken")?.key).await?, 1);
    assert_eq!(track(h, podzilla::TRACK).await?, 14);
    activate(o, a, &callbacks, "return-to-two-lips").await?;
    talk(o, a, lips, 623, "hi").await?;
    for command in [624, 625] {
        super::qengine_rewards_fixtures::talk(o, a, lips, command, "leader").await?;
        assert_eq!(track(h, podzilla::TRACK).await?, 15);
        assert_eq!(
            receipts(h, "oteryn:quest-reward/podzilla/leader", None).await?,
            1
        );
        assert_eq!(carried(h, 46628).await?, 1);
        assert_eq!(grants(h).await?, ["oteryn:outfit.rootwalker/quest-grant/0"]);
    }
    talk(o, a, lips, 626, "bye").await?;
    let mut earned = grants(h).await?;
    for (item, addon) in [(48514, 1), (48515, 2)] {
        assert_eq!(carried(h, item).await?, 1);
        assert_eq!(use_item(o, a, item).await?, UseDisposition::Committed);
        assert_eq!(carried(h, item).await?, 0);
        earned.push(format!("oteryn:item-grant.outfit.1774-1775.addon{addon}"));
        earned.sort();
        assert_eq!(grants(h).await?, earned);
    }
    Ok(())
}

async fn grants(h: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlocks ORDER BY unlock_key",
    )
    .fetch_all(&h.pool)
    .await?)
}

fn position(cell: &serde_json::Value) -> TestResult<Position> {
    let mut p: Position = serde_json::from_value(cell.clone())?;
    p.floor = -p.floor;
    Ok(p)
}

async fn enter(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    callbacks: &[Callback],
    key: &str,
    command: &mut u64,
) -> TestResult {
    let entry = object(callbacks, key)?;
    let room = callbacks
        .iter()
        .find(|c| c.selector.native.as_ref() == Some(entry))
        .and_then(|c| c.effects.encounter.as_ref())
        .ok_or("encounter")?;
    let player = room.players.first().ok_or("player")?;
    relocate(o, a, player.from).await?;
    assert_eq!(
        native::use_object(o, a, entry.position, entry.ordinal).await?,
        UseDisposition::Committed,
        "{key}"
    );
    assert_eq!(at(o, a).await?, player.to);
    let guards = room
        .monsters
        .iter()
        .filter(|m| {
            !matches!(
                m.creature.as_str(),
                podzilla::ROOTKRAKEN_ACTOR | podzilla::MARROW
            )
        })
        .collect::<Vec<_>>();
    let creature = &guards.first().ok_or("guard")?.creature;
    let targets = super::engworldchg_journals_fixtures::live_creatures(o, creature).await?;
    assert_eq!(targets.len(), guards.len());
    for target in targets {
        *command += 1;
        super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
            o, a, target, *command, creature,
        )
        .await?;
    }
    Ok(())
}

async fn activate(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    callbacks: &[Callback],
    key: &str,
) -> TestResult {
    let target = object(callbacks, key)?;
    approach(o, a, target.position).await?;
    let result = if matches!(key, "coin-toss" | "final-generator") {
        native::use_tool(o, a, 3031, target.position, target.ordinal, 0).await?
    } else {
        native::use_object(o, a, target.position, target.ordinal).await?
    };
    assert_eq!(result, UseDisposition::Committed, "{key}");
    Ok(())
}
async fn use_item(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    item: u32,
) -> TestResult<UseDisposition> {
    let reference = o
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| {
            i.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
        })
        .ok_or("item")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange_selected(
        o,
        *a,
        a.continuity.next_command_id,
        &payload,
        Some(reference),
        0,
    )
    .await?;
    *a = next;
    Ok(disposition)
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
    .find(|&cell| native::walkable(o, cell))
    .ok_or_else(|| format!("no approach to {pos:?}"))?;
    relocate(o, a, near).await
}
