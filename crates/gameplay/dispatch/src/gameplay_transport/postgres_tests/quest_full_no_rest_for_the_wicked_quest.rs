//! Fernlor to Lai's tower assignment. The timed crystal uses have no world callbacks.
use super::{
    TestResult,
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread,
};
use crate::foundation::WorldId;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, reward_callbacks::offered_rows,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

#[test]
fn fernlor_to_lais_tower_assignment() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, "nrwicked_towers", true, false).await?;
        scenario_thread::with_fixture(h, exercise).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED fernlor_to_lais_tower_assignment duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    // Reserve an actor slot for the player and each of the three NPCs.
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let deps = super::Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = offered_rows(loaded.catalogue())?;
    let fernlor = callbacks
        .iter()
        .copied()
        .find(|row| row.key.ends_with("/nrwicked-fernlor-investigation"))
        .ok_or("Fernlor callback")?;
    let lai = callbacks
        .iter()
        .copied()
        .find(|row| row.key.ends_with("/nrwicked-lai-initial-essences"))
        .ok_or("Lai callback")?;
    let briefing = callbacks
        .iter()
        .copied()
        .find(|row| row.key.ends_with("/nrwicked-lai-collect-essences"))
        .ok_or("Lai essence mission")?;
    let wards = callbacks
        .iter()
        .copied()
        .find(|row| row.key.ends_with("/nrwicked-lai-tower-crystals"))
        .ok_or("Lai crystal mission")?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);
    owner.active_generation = controller.active();
    owner.quest_catalogue = Some(std::sync::Arc::new(loaded.catalogue().clone()));
    let mut admitted = deps.admitted;
    // The NPC wire connections join a session that has already entered the world.
    admitted.first_entry = super::FirstEntryOutcome::Positioned;
    // This room has no Bundle map, so its own offer has no NPC service. The talk needs
    // no map view: select only what it uses from the production offer.
    crate::gameplay_transport::capabilities::SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[3, 4, 6],
    )
    .map(|capabilities| admitted.continuity.selected_capabilities = capabilities)
    .ok_or("NPC capabilities")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "initial quest fence")?
        .ok_or("initial quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    // Lai takes the essences from the Character's own backpack.
    let [essence] = lai.take.as_slice() else {
        return Err("expected one essence payment".into());
    };
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[(essence.item.as_str(), i64::from(essence.count)); 2],
    )
    .await?;
    let content_pin = owner.runtime.lock().await.content_pin().clone();
    super::e2e_mkt_rows::record_activation(h, &content_pin).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    // Fernlor asks for level 250 and Premium.
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 250).await?;
    let [fernlor_actor, lai_actor, ortelio] = super::classic_quests_fixtures::install(
        &owner,
        &admitted,
        [fernlor.npc.as_str(), lai.npc.as_str(), "oteryn:npc.ortelio"],
    )
    .await?;

    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    let item = essence
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("essence item key")?
        .parse()?;
    let stack = i64::from(essence.count);
    // Carry two full payments so a replay cannot fail for lack of essences.
    let journey = [fernlor, briefing, lai, wards];
    let mut earned = Vec::new();
    use NpcIntentDisposition::{Ok as Accepted, Rejected};
    for (actor, callback, expected, remaining) in [
        (lai_actor, lai, Rejected, 2 * stack),
        (fernlor_actor, fernlor, Accepted, 2 * stack),
        (lai_actor, briefing, Accepted, 2 * stack),
        (lai_actor, lai, Accepted, stack),
        (lai_actor, lai, Rejected, stack),
        (lai_actor, wards, Accepted, stack),
    ] {
        let (outcome, _, _) = super::qengine_rewards_fixtures::wire_reward(
            &mut owner,
            &mut admitted,
            actor,
            callback,
            false,
        )
        .await?;
        assert_eq!(outcome, expected, "{}", callback.key);
        if expected == Accepted {
            earned.push(callback.key.as_str());
        }
        let receipts: Vec<String> = sqlx::query_scalar(
            "SELECT transition_key FROM game_character_quest_receipts
             WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2
             ORDER BY committed_character_revision",
        )
        .bind(id(41).as_slice())
        .bind(&fernlor.quest)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(receipts, earned);
        for step in journey {
            let track = &step.storage[0].track;
            let saved: Option<i64> = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks
                 WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3",
            )
            .bind(id(41).as_slice())
            .bind(&fernlor.quest)
            .bind(track)
            .fetch_optional(&h.pool)
            .await?;
            let stage = i64::from(earned.contains(&step.key.as_str()));
            assert_eq!(saved.unwrap_or_default(), stage, "{} {track}", callback.key);
        }
        assert_eq!(
            super::qengine_voucher_stories_fixtures::quantity(h, item).await?,
            remaining
        );
    }

    // Dialogue only. The fixture places Ortelio nearby because the timed wards
    // and prison route are missing. No rescue credit is prepared or claimed.
    let first = admitted.continuity.next_command_id;
    for (offset, word) in ["hi", "out", "open"].into_iter().enumerate() {
        let lines = super::classic_quests_fixtures::talk(
            &mut owner,
            &admitted,
            ortelio,
            first + u64::try_from(offset)?,
            word,
        )
        .await?;
        let clue = if word == "hi" {
            "Don't waste time."
        } else {
            "mummified demon finger"
        };
        assert!(
            lines.iter().any(|line| line.contains(clue)),
            "{word}: {lines:?}"
        );
    }
    Ok(())
}
