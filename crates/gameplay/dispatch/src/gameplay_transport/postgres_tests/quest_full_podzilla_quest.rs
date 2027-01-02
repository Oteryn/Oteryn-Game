//! Edron to Two Lips using the authored Podzilla objectives.
//! Prepare a Premium druid, the admission level, the generator coins and travel between distant sites.
use super::classic_quest_native_fixtures as native;
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::qengine_outfit_stories_fixtures::quantity;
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

use oteryn_gameplay_quests::quest::log::{
    JournalText, QuestJournal, loader::load_embedded_quest_log,
};
use oteryn_gameplay_quests::quest::reward_callbacks;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected;

#[test]
fn expedition_to_voyage_gate() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "podzilla_landfall",
        256 << 20,
        || {
            run(async |admin| {
                let h = Harness::create_quest_reward(admin, "podzilla_landfall", false).await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED expedition_to_voyage_gate duration={:?} success={}",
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

async fn journey(h: &Harness) -> TestResult {
    let fresh = prepare_current_session(h).await?;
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
    let action = |name: &str| {
        callbacks
            .iter()
            .find(|c| c.quest == podzilla::QUEST && c.key.rsplit('/').next() == Some(name))
            .ok_or_else(|| format!("Podzilla action {name}"))
    };
    let (map, diagnostics) = super::source_world_crop::compiled_regions_with_diagnostics(
        TilePos {
            x: start.x,
            y: start.y,
            floor: object(&callbacks, "rootkraken-entry")?.position.floor,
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

    let coins = action("coin-toss")?
        .item_on_target
        .as_ref()
        .ok_or("generator coin")?;
    let final_coins = action("final-generator")?
        .item_on_target
        .as_ref()
        .ok_or("final coin")?;
    assert_eq!(coins.item, final_coins.item);
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[(&coins.item, i64::from(coins.count + final_coins.count))],
    )
    .await?;
    // The encounter reads the live actor. Admit the durable build after earning
    // the level, since the default fixture Monk cannot refresh another vocation.
    deps.bind_lease(fence.item_fence()).await?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);
    admitted.item_fence = Some(fence.item_fence());
    owner.admit_progression_session(&mut admitted).await;
    super::character_build_fixtures::initialize_build(
        &owner,
        admitted.game_session_id,
        "druid",
        90,
    )
    .await
    .map_err(|e| format!("admit druid: {e}"))?;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, level)
        .await?;
    let facts = crate::gameplay_transport::load_character_cast_facts(
        &h.root,
        &authority,
        fence.character_id,
    )
    .await;
    let crate::gameplay_transport::CastFactsLoad::Ready { facts, .. } = facts else {
        return Err("earned character facts".into());
    };
    assert_eq!(facts.level, level);
    super::ADMIT_DURABLE_CAST_FACTS.set(true);
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    assert_eq!(at(&owner, &admitted).await?, start);
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    // Like the shared callback harness, this crop has no native onDeath room.
    owner
        .runtime
        .lock()
        .await
        .use_classic_creature_deaths()
        .map_err(debug)?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(&owner, &admitted).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    let o = &mut owner;
    let a = &mut admitted;
    let log = load_embedded_quest_log(&loaded)?.content;
    let mission = log
        .active()
        .quests()
        .iter()
        .find(|row| row.key == podzilla::QUEST && row.shown_in_quest_log)
        .and_then(|quest| {
            quest
                .missions
                .iter()
                .find(|mission| mission.track == podzilla::TRACK)
        })
        .ok_or("Podzilla journal")?;
    let QuestJournal::PerStage(entries) = &mission.journal else {
        return Err("expected a Podzilla objective for each stage".into());
    };
    let rewards = reward_callbacks::offered_for(catalogue)?;
    let stage = |suffix: &str| {
        rewards
            .iter()
            .find(|row| row.quest == podzilla::QUEST && row.key.ends_with(suffix))
            .ok_or("Podzilla callback")
    };
    let accept = stage("/accept")?;
    let passage = stage("/passage")?;
    let blossom = stage("/blossom")?;
    assert!(blossom.keywords.iter().any(|word| word == "help"));
    let leader = stage("/leader")?;
    let crusher = &leader.give.as_ref().ok_or("Amber Crusher")?.item;
    assert!(
        matches!(entries.get(&passage.storage[0].set), Some(JournalText::Text(text)) if text.contains("deck planks"))
    );
    assert!(
        matches!(entries.get(&leader.storage[0].set), Some(JournalText::Text(text)) if text.contains("Rootwalker") && text.contains("Amber Crusher"))
    );
    let clues = stage("/clues")?;
    let root = clues.give.as_ref().ok_or("Demon Root")?;
    let sickle = blossom.give.as_ref().ok_or("Amber Sickle")?;
    let names = [
        accept.npc.as_str(),
        passage.npc.as_str(),
        clues.npc.as_str(),
        leader.npc.as_str(),
        stage("/sprout")?.npc.as_str(),
    ];
    let mut places = [start; 5];
    for (p, key) in places.iter_mut().zip(names) {
        let row = super::npc_placement_fixtures::published(key)?.ok_or("NPC placement")?;
        *p = position(&row["cell"])?;
    }
    let [gunther, captain, atui, two_lips, sentinel] =
        install_positions(o, a, names, places).await?;
    let talk_expecting = super::classic_quests_fixtures::talk_expecting;
    talk(o, a, captain, 601, "hi").await?;
    let early = talk_expecting(o, a, captain, 602, "gunther", Rejected).await?;
    assert_ne!(early, passage.reply);
    assert_eq!(progress(h).await?, None);
    talk(o, a, captain, 603, "bye").await?;

    approach(o, a, places[0]).await?;
    talk(o, a, gunther, 604, "hi").await?;
    let offer = talk(o, a, gunther, 605, "mission").await?;
    assert!(offer.iter().any(|line| line.contains("giant plant")));
    assert_eq!(talk(o, a, gunther, 606, "no").await?, ["Very well."]);
    talk(o, a, gunther, 607, "yes").await?;
    assert_eq!(progress(h).await?, None);
    assert_eq!(talk(o, a, gunther, 608, "adventurer").await?, offer);
    assert_eq!(talk(o, a, gunther, 609, "yes").await?, accept.reply);
    assert_eq!(progress(h).await?, Some(accept.storage[0].set));
    talk(o, a, gunther, 610, "bye").await?;

    relocate(o, a, start).await?;
    talk(o, a, captain, 611, "hi").await?;
    assert_eq!(talk(o, a, captain, 612, "gunther").await?, passage.reply);
    assert_eq!(progress(h).await?, Some(passage.storage[0].set));
    assert_ne!(
        talk_expecting(o, a, captain, 613, "gunther", Rejected).await?,
        passage.reply
    );
    talk(o, a, captain, 614, "bye").await?;

    // Probe the final claim before boarding, then resume at the planks.
    approach(o, a, places[3]).await?;
    talk(o, a, two_lips, 701, "hi").await?;
    for command in [702, 703] {
        let refusal = talk_expecting(o, a, two_lips, command, "leader", Rejected).await?;
        assert_ne!(refusal, leader.reply);
        assert_eq!(progress(h).await?, Some(passage.storage[0].set));
    }
    assert_eq!(quantity(h, crusher).await?, 0);
    assert!(grants(h).await?.is_empty());
    talk(o, a, two_lips, 704, "bye").await?;
    relocate(o, a, start).await?;
    assert_eq!(receipts(h, &accept.key, None).await?, 1);
    assert_eq!(receipts(h, &passage.key, None).await?, 1);
    let landing = callbacks
        .iter()
        .find(|c| c.quest == podzilla::QUEST && c.key.ends_with("/landfall"))
        .ok_or("landfall")?;
    assert_eq!(
        native::use_object(o, a, start, landfall.ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(o, a).await?, landing.teleport.ok_or("arrival")?);
    assert_eq!(progress(h).await?, Some(landing.storage[0].set));
    assert_eq!(receipts(h, &landing.key, None).await?, 1);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1"
        )
        .bind(podzilla::QUEST)
        .fetch_one(&h.pool)
        .await?,
        3
    );

    talk(o, a, atui, 615, "hi").await?;
    assert_eq!(talk(o, a, atui, 616, "help").await?, clues.reply);
    assert_eq!(progress(h).await?, Some(clues.storage[0].set));
    assert_eq!(quantity(h, &root.item).await?, i64::from(root.count));
    talk_expecting(o, a, atui, 617, "help", Rejected).await?;
    assert_eq!(receipts(h, &clues.key, None).await?, 1);
    assert_eq!(quantity(h, &root.item).await?, i64::from(root.count));
    talk(o, a, atui, 618, "bye").await?;
    assert_eq!(use_item(o, a, &root.item).await?, UseDisposition::Committed);
    assert_eq!(quantity(h, &root.item).await?, 0);
    let understood = bindings
        .reward_callbacks()
        .find(|row| row.quest == podzilla::QUEST && row.key.ends_with("/demon-root"))
        .ok_or("Demon Root consumption")?
        .storage[0]
        .set;
    assert_eq!(progress(h).await?, Some(understood));

    approach(o, a, places[3]).await?;
    talk(o, a, two_lips, 619, "hi").await?;
    assert_eq!(talk(o, a, two_lips, 622, "help").await?, blossom.reply);
    assert_eq!(progress(h).await?, Some(blossom.storage[0].set));
    assert_eq!(quantity(h, &sickle.item).await?, i64::from(sickle.count));
    talk(o, a, two_lips, 623, "bye").await?;
    let tool = sickle
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("sickle id")?
        .parse::<u16>()?;
    o.refresh_quest_session(a.game_session_id, false).await;
    clear_guards(o, a, action("roots-entry")?, 10000).await?;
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
    assert_eq!(rules["cuts"].as_i64(), Some(cut_track.maximum));
    let interval =
        std::time::Duration::from_micros(rules["cut_interval_us"].as_u64().ok_or("cut interval")?);
    for count in 1..=cut_track.maximum {
        o.clock_origin -= interval;
        assert_eq!(
            native::use_tool(o, a, tool, cuts.position, cuts.ordinal, 0).await?,
            UseDisposition::Committed,
            "cut {count}"
        );
        assert_eq!(track(h, &cut_track.key).await?, count);
    }
    approach(o, a, places[3]).await?;
    talk(o, a, two_lips, 624, "hi").await?;
    talk(o, a, two_lips, 625, "worth").await?;
    assert_eq!(progress(h).await?, Some(stage("/bloom")?.storage[0].set));
    talk(o, a, two_lips, 626, "bye").await?;
    // Compilation omits one provisional item below the portal. Click the visible object.
    let bloom = object(&callbacks, "bloom-entry")?;
    let callback = callbacks
        .iter()
        .find(|c| c.selector.native.as_ref() == Some(bloom) && c.quest == podzilla::QUEST)
        .ok_or("Bloom callback")?;
    let p = bloom.position;
    approach(o, a, p).await?;
    let actual = super::qc_pinned_world::ordinal(
        map.base().tile(p.x, p.y, p.floor).ok_or("Bloom tile")?,
        bloom.appearance,
        None,
    )?;
    let diagnostic = diagnostics
        .iter()
        .find(|d| (d.x, d.y, d.floor) == (p.x, p.y, p.floor))
        .ok_or("missing provisional entry diagnostic")?;
    assert_eq!(actual.checked_add(1), Some(bloom.ordinal));
    let placement = crate::map::view::placement_key(tile(p), actual).ok_or("Bloom placement")?;
    assert!(crate::gameplay_transport::quest_callbacks::matches(
        o.bundle_map().ok_or("map")?,
        callback,
        placement
    ));
    eprintln!("Bloom portal {bloom:?} compiled ordinal {actual}, omitted {diagnostic:?}");
    assert_eq!(
        native::use_object(o, a, p, actual).await?,
        UseDisposition::Committed,
        "Bloom entrance"
    );
    assert_eq!(at(o, a).await?, callback.teleport.ok_or("garden")?);
    assert_eq!(progress(h).await?, Some(callback.storage[0].set));
    assert_eq!(receipts(h, &callback.key, None).await?, 1);
    assert!(grants(h).await?.is_empty());
    assert_eq!(quantity(h, crusher).await?, 0);
    assert_eq!(receipts(h, &leader.key, None).await?, 0);

    let counter = |name: &str| {
        quest
            .stages
            .iter()
            .find_map(|s| match &s.trigger {
                oteryn_gameplay_quests::quest::authored_bindings::Trigger::Kill { counter }
                    if s.key == name =>
                {
                    Some(counter.as_ref())
                }
                _ => None,
            })
            .ok_or_else(|| format!("kill counter {name}"))
    };
    hunt(o, a, h, counter("bloom-defense")?, 20000).await?;
    approach(o, a, places[3]).await?;
    let report = stage("/report-bloom")?;
    talk(o, a, two_lips, 780, "hi").await?;
    assert_eq!(talk(o, a, two_lips, 781, "report").await?, report.reply);
    assert_eq!(progress(h).await?, Some(report.storage[0].set));
    assert_eq!(receipts(h, &report.key, None).await?, 1);
    talk(o, a, two_lips, 782, "bye").await?;
    let heart = object(&callbacks, "soothe-heart")?;
    approach(o, a, heart.position).await?;
    let dew = quota("/dew")?;
    for count in 1..=dew.maximum {
        assert_eq!(
            native::use_object(o, a, heart.position, heart.ordinal).await?,
            UseDisposition::Committed,
            "dew {count}"
        );
        assert_eq!(track(h, &dew.key).await?, count);
    }
    approach(o, a, places[3]).await?;
    let report = stage("/report-heart")?;
    talk(o, a, two_lips, 790, "hi").await?;
    assert_eq!(talk(o, a, two_lips, 791, "report").await?, report.reply);
    assert_eq!(progress(h).await?, Some(report.storage[0].set));
    assert_eq!(receipts(h, &report.key, None).await?, 1);
    assert_eq!(track(h, &quota("/heart-reported")?.key).await?, 1);
    talk(o, a, two_lips, 792, "bye").await?;
    approach(o, a, places[4]).await?;
    talk(o, a, sentinel, 800, "hi").await?;
    assert_eq!(
        talk(o, a, sentinel, 801, "help").await?,
        stage("/sprout")?.reply
    );
    assert_eq!(progress(h).await?, Some(stage("/sprout")?.storage[0].set));
    talk(o, a, sentinel, 802, "bye").await?;
    hunt(o, a, h, counter("sprout-defense")?, 30000).await?;
    approach(o, a, places[4]).await?;
    let report = stage("/report-sprout")?;
    talk(o, a, sentinel, 810, "hi").await?;
    assert_eq!(talk(o, a, sentinel, 811, "report").await?, report.reply);
    assert_eq!(progress(h).await?, Some(report.storage[0].set));
    assert_eq!(receipts(h, &report.key, None).await?, 1);
    talk(o, a, sentinel, 812, "bye").await?;
    hunt(o, a, h, counter("cocoons")?, 40000).await?;
    approach(o, a, places[4]).await?;
    let report = stage("/report-symbiosis")?;
    talk(o, a, sentinel, 820, "hi").await?;
    assert_eq!(talk(o, a, sentinel, 821, "report").await?, report.reply);
    assert_eq!(progress(h).await?, Some(report.storage[0].set));
    assert_eq!(receipts(h, &report.key, None).await?, 1);
    talk(o, a, sentinel, 822, "bye").await?;
    clear_guards(o, a, action("coin-toss-entry")?, 50000).await?;
    activate(
        o,
        a,
        action("weakened-barrier")?,
        Some(action("coin-toss-entry")?),
    )
    .await?;
    activate(o, a, action("coin-toss")?, Some(action("coin-toss-entry")?)).await?;
    assert_eq!(
        quantity(h, &coins.item).await?,
        i64::from(final_coins.count)
    );
    assert_eq!(
        progress(h).await?,
        Some(action("coin-toss")?.storage[0].set)
    );
    activate(o, a, action("descent")?, None).await?;
    // Encounter kill credit is fenced at admission. The generator must leave
    // the journey revision intact even though it writes its own counter.
    let admission = journey_revision(h).await?;
    clear_guards(o, a, action("rootkraken-entry")?, 60000).await?;
    for name in ["vortex", "barrier-west", "barrier-east", "final-generator"] {
        activate(o, a, action(name)?, Some(action("rootkraken-entry")?)).await?;
    }
    assert_eq!(quantity(h, &coins.item).await?, 0);
    assert_eq!(
        track(h, &quota("/generator")?.key).await?,
        quota("/generator")?.maximum
    );
    assert_eq!(journey_revision(h).await?, admission);
    let boss = counter("rootkraken")?;
    let targets = super::engworldchg_journals_fixtures::live_creatures(o, &boss.creature).await?;
    assert_eq!(targets.len(), 1);
    super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
        o,
        a,
        targets[0],
        70000,
        &boss.creature,
    )
    .await?;
    assert_eq!(track(h, &boss.track).await?, boss.maximum);
    assert_eq!(progress(h).await?, boss.advance_gate_to);
    activate(o, a, action("return-to-two-lips")?, None).await?;
    talk(o, a, two_lips, 901, "hi").await?;
    assert_eq!(talk(o, a, two_lips, 902, "leader").await?, leader.reply);
    let outfit = leader.outfit.as_ref().ok_or("Rootwalker")?;
    assert_eq!(
        (outfit.outfit.as_str(), outfit.addons),
        ("oteryn:outfit.rootwalker", 0)
    );
    assert_eq!(crusher, "oteryn:item.tibia.i46628");
    for replay in [false, true] {
        if replay {
            talk_expecting(o, a, two_lips, 903, "leader", Rejected).await?;
        }
        assert_eq!(quantity(h, crusher).await?, 1);
        assert_eq!(grants(h).await?, ["oteryn:outfit.rootwalker/quest-grant/0"]);
        assert_eq!(progress(h).await?, Some(leader.storage[0].set));
        assert_eq!(receipts(h, &leader.key, None).await?, 1);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes").bind(podzilla::QUEST).fetch_one(&h.pool).await?,1);
    }
    Ok(())
}

async fn activate(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    callback: &Callback,
    entry: Option<&Callback>,
) -> TestResult {
    let obj = callback.selector.native.as_ref().ok_or("native action")?;
    let pos = obj.position;
    if let Some(entry) = entry {
        let room = entry.effects.encounter.as_ref().ok_or("encounter")?;
        let near = [
            Position {
                y: pos.y + 1,
                ..pos
            },
            Position {
                x: pos.x + 1,
                ..pos
            },
            Position {
                x: pos.x - 1,
                ..pos
            },
            Position {
                y: pos.y - 1,
                ..pos
            },
        ]
        .into_iter()
        .find(|&p| {
            native::walkable(o, p)
                && (room.room_min.x..=room.room_max.x).contains(&p.x)
                && (room.room_min.y..=room.room_max.y).contains(&p.y)
                && !room.monsters.iter().any(|m| {
                    m.position == p
                        && [podzilla::MARROW, podzilla::ROOTKRAKEN_ACTOR]
                            .contains(&m.creature.as_str())
                })
        })
        .ok_or_else(|| format!("no in-room approach to {pos:?}"))?;
        relocate(o, a, near).await?;
    } else {
        approach(o, a, pos).await?;
    }
    assert!(
        crate::gameplay_transport::quest_callbacks::matches(
            o.bundle_map().ok_or("map")?,
            callback,
            crate::map::view::placement_key(tile(pos), obj.ordinal).ok_or("action placement")?
        ),
        "{}",
        callback.key
    );
    eprintln!("{} from {:?}", callback.key, at(o, a).await?);
    let result = if let Some(input) = &callback.item_on_target {
        let id = input
            .item
            .strip_prefix("oteryn:item.tibia.i")
            .ok_or("tool")?
            .parse::<u16>()?;
        native::use_tool(o, a, id, obj.position, obj.ordinal, 0).await?
    } else {
        native::use_object(o, a, obj.position, obj.ordinal).await?
    };
    assert_eq!(result, UseDisposition::Committed, "{}", callback.key);
    if let Some(arrival) = callback.teleport {
        assert_eq!(at(o, a).await?, arrival);
    }
    Ok(())
}

async fn hunt(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
    counter: &oteryn_gameplay_quests::quest::authored_bindings::KillCounter,
    first: u64,
) -> TestResult {
    let source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/spawns/spawns-crystal-201189f8.json"
    )))?;
    let area = counter.death_area.ok_or("death area")?;
    let mut cells = Vec::new();
    for record in source["records"].as_array().ok_or("spawns")? {
        for point in record["declaration"]["points"].as_array().ok_or("points")? {
            if point["creature"] != counter.creature {
                continue;
            }
            let p = position(&point["cell"])?;
            if area.contains([i32::from(p.x), i32::from(p.y), -i32::from(p.floor)]) {
                cells.push(p);
            }
        }
    }
    assert!(!cells.is_empty());
    assert_eq!(progress(h).await?, Some(counter.gate_value));
    for (count, cell) in (1..=counter.maximum).zip(cells.into_iter().cycle()) {
        approach(o, a, cell).await?;
        let target = super::creature_death_fixtures::queue_death_at(
            o,
            a,
            &counter.creature,
            first + u64::try_from(count)?,
            None,
            Some(super::quest_world_callbacks_fixtures::local(cell)),
        )
        .await?;
        super::creature_death_fixtures::drain_deaths(o, a, &[target]).await?;
        assert_eq!(track(h, &counter.track).await?, count, "{}", counter.key);
    }
    assert_eq!(counter.advance_gate_to, None);
    assert_eq!(progress(h).await?, Some(counter.gate_value));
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

async fn clear_guards(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    selector: &Callback,
    first: u64,
) -> TestResult {
    let entry = selector.selector.native.as_ref().ok_or("room entrance")?;
    let room = selector.effects.encounter.as_ref().ok_or("encounter")?;
    let player = room.players.first().ok_or("player")?;
    relocate(o, a, player.from).await?;
    let actor = a.runtime_actor.ok_or("actor")?;
    assert!(
        o.refresh_source_party_presence(actor, a.game_session_id)
            .await
    );
    {
        let runtime = o.runtime.lock().await;
        let states = o.states.spell_states.lock().await;
        assert!(
            states
                .get(&runtime, actor, a.game_session_id)
                .ok_or("live character")?
                .character_facts()
                .level
                >= room.minimum_level
        );
        oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::capture_encounter_admission(
            &o.quests(),
            &runtime,
            &[(actor, a.game_session_id)],
        )
        .map_err(debug)?;
    }
    assert_eq!(at(o, a).await?, player.from);
    assert!(crate::gameplay_transport::quest_callbacks::matches(
        o.bundle_map().ok_or("map")?,
        selector,
        crate::map::view::placement_key(tile(entry.position), entry.ordinal)
            .ok_or("roots placement")?
    ));
    assert_eq!(
        native::use_object(o, a, entry.position, entry.ordinal).await?,
        UseDisposition::Committed,
        "{}",
        selector.key
    );
    assert_eq!(at(o, a).await?, player.to);
    let guards: Vec<_> = room
        .monsters
        .iter()
        .filter(|m| ![podzilla::MARROW, podzilla::ROOTKRAKEN_ACTOR].contains(&m.creature.as_str()))
        .collect();
    let creature = &guards.first().ok_or("room guards")?.creature;
    let targets = super::engworldchg_journals_fixtures::live_creatures(o, creature).await?;
    assert_eq!(targets.len(), guards.len());
    for (command, target) in (first..).zip(targets) {
        super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
            o, a, target, command, creature,
        )
        .await?;
    }
    Ok(())
}

async fn use_item(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    item: &str,
) -> TestResult<UseDisposition> {
    let reference = o
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", item, "definition-r1"))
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

async fn journey_revision(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT committed_character_revision::bigint FROM game_character_quest_tracks WHERE track_key=$1")
        .bind(podzilla::TRACK)
        .fetch_one(&h.pool)
        .await?)
}

async fn progress(h: &Harness) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(podzilla::TRACK)
            .fetch_optional(&h.pool)
            .await?,
    )
}
