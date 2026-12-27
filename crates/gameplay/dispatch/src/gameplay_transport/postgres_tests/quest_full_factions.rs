//! Crystal 201189f8, melchior.lua, umar.lua and ubaid.lua. Each oath ends
//! Factions. The generals' missions belong to the separate Djinn War quests.
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::{Harness, debug};
use super::m39_bone_journey_fixtures::stage;
use super::{Dependencies, TestResult};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, reward_callbacks};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

#[test]
fn factions_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "factions_full_journey",
        256 << 20,
        || {
            for marid in [true, false] {
                super::fixture::run(async move |admin| {
                    super::reset();
                    let h = Harness::create_quest_reward(admin, "factions", true).await?;
                    let result = journey(&h, marid).await;
                    h.cleanup().await?;
                    result
                })?;
            }
            Ok(())
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED factions_full_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness, marid: bool) -> TestResult {
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = super::fixture::fence(1)?.runtime_scope.world_id();
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active generation")?);
    let catalogue = load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
    let mut admitted = deps.admitted;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;

    let callbacks = reward_callbacks::load()?;
    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(suffix))
            .ok_or("missing Factions callback")
    };
    let greeting = find("/djinn-greeting-word")?;
    let blue = find("/marid-umar-passage")?;
    let green = find("/efreet-passage")?;
    let (chosen, other) = if marid { (blue, green) } else { (green, blue) };
    assert_eq!(chosen.quest, greeting.quest);
    assert_eq!(other.quest, greeting.quest);
    // Only travel is compressed. Install the content NPCs beside the player.
    let [melchior, guard, rival] =
        install(&owner, &admitted, [&greeting.npc, &chosen.npc, &other.npc]).await?;
    let progress = |suffix: &str| {
        greeting
            .storage
            .iter()
            .chain(&chosen.storage)
            .chain(&other.storage)
            .find(|s| s.track.ends_with(suffix))
            .map(|s| s.track.as_str())
            .ok_or("missing faction track")
    };
    let started = progress("/factions")?;
    let word = progress("/greeting")?;
    let blue_door = progress("/marid_door")?;
    let green_door = progress("/efreet_door")?;
    let snapshot = async || -> TestResult<_> {
        let completed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)")
            .bind(&greeting.quest).fetch_one(&h.pool).await?;
        Ok((
            stage(h, started).await?,
            stage(h, word).await?,
            stage(h, blue_door).await?,
            stage(h, green_door).await?,
            completed,
        ))
    };
    talk_expecting(
        &mut owner,
        &admitted,
        guard,
        1,
        "hi",
        NpcIntentDisposition::NoConversation,
    )
    .await?;
    assert_eq!(snapshot().await?, (None, None, None, None, false));
    talk(&mut owner, &admitted, melchior, 2, "hi").await?;
    let lines = talk(&mut owner, &admitted, melchior, 3, "word of greeting").await?;
    assert!(lines.join(" ").to_lowercase().contains("djanni'hah"));
    let learned = (Some(1), Some(1), None, None, false);
    assert_eq!(snapshot().await?, learned);
    talk(&mut owner, &admitted, melchior, 4, "bye").await?;
    let prompts: &[&str] = if marid {
        &["djanni'hah", "passage", "yes"]
    } else {
        &["djanni'hah", "passage", "no", "yes"]
    };
    for (id, text) in (5..).zip(prompts) {
        assert!(
            !talk(&mut owner, &admitted, guard, id, text)
                .await?
                .is_empty(),
            "{text}"
        );
        assert_eq!(snapshot().await?, learned, "{text}");
    }
    assert_eq!(
        talk(&mut owner, &admitted, guard, 9, "yes").await?,
        chosen.reply
    );
    let final_state = (
        Some(1),
        Some(0),
        marid.then_some(1),
        (!marid).then_some(1),
        true,
    );
    assert_eq!(snapshot().await?, final_state);
    let replay = talk(&mut owner, &admitted, guard, 10, "passage").await?;
    assert_eq!(
        replay,
        if marid {
            ["You already have the permission to enter Ashta'daramai."]
        } else {
            ["You already pledged loyalty to king Malor!"]
        }
    );
    talk(&mut owner, &admitted, guard, 11, "bye").await?;
    talk(&mut owner, &admitted, rival, 12, "djanni'hah").await?;
    talk_expecting(
        &mut owner,
        &admitted,
        rival,
        13,
        "passage",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(snapshot().await?, final_state);
    let sessions = owner
        .states
        .quest_sessions
        .lock()
        .map_err(|_| "quest sessions")?;
    let copy = sessions
        .get(&admitted.game_session_id)
        .and_then(|s| s.copy.as_ref())
        .ok_or("quest copy")?;
    // quest-door-bindings.json, Marid and Efreet fortress entrances.
    assert_eq!(copy.meets_door_storage(40431), marid);
    assert_eq!(copy.meets_door_storage(40432), !marid);
    eprintln!(
        "Factions PostgreSQL completion and exclusive passage verified for {}",
        chosen.npc
    );
    Ok(())
}
