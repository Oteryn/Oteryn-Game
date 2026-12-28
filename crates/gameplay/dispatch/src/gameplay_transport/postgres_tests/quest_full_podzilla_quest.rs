//! The current deck action skips the sailing challenge and goes straight to landfall.
use super::fixture::{Harness, debug, id, run};
use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_without};
use super::stealth_ring_quest_journey_fixtures::{local, position, tile, use_placement};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::ChannelContentPin;
use crate::foundation::WorldId;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::log::{
    JournalText, QuestJournal, loader::load_embedded_quest_log,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, podzilla};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::Arc;
use std::time::Instant;

#[test]
fn expedition_to_voyage_gate() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "podzilla-landfall",
        256 << 20,
        || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "podzilla_landfall", true, false)
                        .await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {} duration={:?} success={}",
        podzilla::QUEST,
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let state = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&state)?.content;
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
    let catalogue = state.catalogue().clone();
    let minimum_level = catalogue
        .authored_bindings()
        .and_then(|bindings| {
            bindings
                .quests
                .iter()
                .find(|quest| quest.quest == podzilla::QUEST)
        })
        .and_then(|quest| quest.admission.as_ref())
        .ok_or("Podzilla admission")?
        .minimum_level;
    let callbacks = reward_callbacks::offered_for(&catalogue)?;
    let stage = |suffix: &str| {
        callbacks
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
    let generation = controller.active().ok_or("active generation")?;
    let landfall = world_callbacks::load_for(&catalogue)?
        .into_iter()
        .find(|c| c.quest == podzilla::QUEST && c.key.ends_with("/landfall"))
        .ok_or("landfall")?;
    let deck = landfall.selector.native.ok_or("native planks")?;
    let p = deck.position;
    let dest = landfall.teleport.ok_or("landing")?;
    let start = tile(p.x - 1, p.y, p.floor);
    let arrival = tile(dest.x, dest.y, dest.floor);
    let crop = |at: crate::map::overlay::TilePos, bytes: &'static [u8]| NativeCrop {
        bytes,
        region: (at.floor.unsigned_abs(), at.x / 256, at.y / 256),
        bounds: (at.x - 2, at.y - 2, at.x + 3, at.y + 3),
        start: (at.x, at.y),
        expected: vec![],
    };
    let scene = native_scene_without(
        generation.native_gameplay().ok_or("native gameplay")?,
        vec![
            crop(
                start,
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z06-x129-y124.b3"
                )),
            ),
            crop(
                arrival,
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z07-x132-y125.b3"
                )),
            ),
        ],
        &[],
        &[45374, 45426, 45477, 45478, 45481, 45483, 45485, 45487],
    )?;
    let cells = scene
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let at = local(start);
    let channel_pin = ChannelContentPin::from_activation(
        world,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        scene.map_revision_digest(),
        (at.x, at.y, at.floor),
    );
    super::e2e_mkt_rows::record_activation(h, &channel_pin).await?;
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        7,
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
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(Arc::new(catalogue));
    let mut admitted = deps.admitted;
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "initial quest fence")?
        .ok_or("initial quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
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
    }
    owner.admit_premium(id(40), admitted.game_session_id);
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    // An offer reads Premium from memory, so settle its activation as admission does.
    assert!(owner.premium_gate(id(40)).await.premium_current());
    // The harness row carries fixture revisions, which a progression binding refuses.
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    super::qengine_outfit_stories_fixtures::earn_level(
        &owner,
        &admitted,
        &authority,
        minimum_level,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;

    let [gunther, captain, two_lips] = super::classic_quests_fixtures::install(
        &owner,
        &admitted,
        [&accept.npc, &passage.npc, &leader.npc],
    )
    .await?;
    let plain = admitted.continuity.selected_capabilities;
    super::qd_world_fixtures::select_talk_capabilities(&owner, &mut admitted, &[3, 6, 25])?;
    let talk = super::classic_quests_fixtures::talk;
    let talk_expecting = super::classic_quests_fixtures::talk_expecting;
    talk(&mut owner, &admitted, captain, 601, "hi").await?;
    let early = talk_expecting(&mut owner, &admitted, captain, 602, "gunther", Rejected).await?;
    assert_ne!(early, passage.reply);
    assert_eq!(progress(h).await?, None);
    talk(&mut owner, &admitted, captain, 603, "bye").await?;

    talk(&mut owner, &admitted, gunther, 604, "hi").await?;
    let offer = talk(&mut owner, &admitted, gunther, 605, "mission").await?;
    assert!(offer.iter().any(|line| line.contains("giant plant")));
    assert_eq!(
        talk(&mut owner, &admitted, gunther, 606, "no").await?,
        ["Very well."]
    );
    talk(&mut owner, &admitted, gunther, 607, "yes").await?;
    assert_eq!(progress(h).await?, None);
    assert_eq!(
        talk(&mut owner, &admitted, gunther, 608, "adventurer").await?,
        offer
    );
    assert_eq!(
        talk(&mut owner, &admitted, gunther, 609, "yes").await?,
        accept.reply
    );
    assert_eq!(progress(h).await?, Some(accept.storage[0].set));
    talk(&mut owner, &admitted, gunther, 610, "bye").await?;

    talk(&mut owner, &admitted, captain, 611, "hi").await?;
    assert_eq!(
        talk(&mut owner, &admitted, captain, 612, "gunther").await?,
        passage.reply
    );
    assert_eq!(progress(h).await?, Some(passage.storage[0].set));
    assert_ne!(
        talk_expecting(&mut owner, &admitted, captain, 613, "gunther", Rejected).await?,
        passage.reply
    );
    talk(&mut owner, &admitted, captain, 614, "bye").await?;

    // Neither a premature claim nor a second attempt should deliver either reward.
    talk(&mut owner, &admitted, two_lips, 615, "hi").await?;
    for command in [616, 617] {
        let refusal =
            talk_expecting(&mut owner, &admitted, two_lips, command, "leader", Rejected).await?;
        assert_ne!(refusal, leader.reply);
        assert_eq!(progress(h).await?, Some(passage.storage[0].set));
    }
    let receipts: Vec<String> = sqlx::query_scalar("SELECT transition_key FROM game_character_quest_receipts WHERE quest_key=$1 ORDER BY transition_key")
        .bind(podzilla::QUEST).fetch_all(&h.pool).await?;
    assert_eq!(receipts, [accept.key.as_str(), passage.key.as_str()]);
    assert_eq!(
        super::qengine_outfit_stories_fixtures::quantity(h, crusher).await?,
        0
    );
    let unlocked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks
         WHERE unlock_key LIKE 'oteryn:outfit.rootwalker/quest-grant/%')",
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(!unlocked);
    talk(&mut owner, &admitted, two_lips, 618, "bye").await?;
    // The bare use wire does not include the appearance state negotiated for talk.
    admitted.continuity.selected_capabilities = plain;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[4, 6, 11, 13, 15, 16, 18],
    )?;
    use_placement(
        &mut owner,
        &mut admitted,
        tile(p.x, p.y, p.floor),
        deck.ordinal,
        UseDisposition::Committed,
    )
    .await?;
    assert_eq!(position(&owner, admitted).await?, local(arrival));
    assert_eq!(progress(h).await?, Some(landfall.storage[0].set));
    let receipts: Vec<String> = sqlx::query_scalar(
    "SELECT transition_key FROM game_character_quest_receipts WHERE quest_key=$1 ORDER BY transition_key"
).bind(podzilla::QUEST).fetch_all(&h.pool).await?;
    assert_eq!(
        receipts,
        [
            landfall.key.as_str(),
            accept.key.as_str(),
            passage.key.as_str()
        ]
    );
    Ok(())
}

async fn progress(h: &Harness) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(podzilla::TRACK)
            .fetch_optional(&h.pool)
            .await?,
    )
}
