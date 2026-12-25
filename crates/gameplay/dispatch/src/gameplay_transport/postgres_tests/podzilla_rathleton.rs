//! Gunther's offer advances the native Podzilla expedition through NPC dispatch.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::WorldId;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, podzilla};
use std::sync::Arc;

#[test]
fn podzilla_gunther_accepts_after_the_offer() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("podzilla-acceptance", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "podzilla_acceptance", true, false)
                .await?;
            let result = acceptance(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn acceptance(h: &Harness) -> TestResult {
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
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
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
    owner.active_generation = Some(controller.active().ok_or("active generation")?);
    owner.premium_coordinator = Some(&premium);
    let catalogue = load_embedded_quest_state("content-1")
        .map_err(debug)?
        .catalogue()
        .clone();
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
    let [gunther, seahorse] = super::classic_quests_fixtures::install(
        &owner,
        &admitted,
        ["oteryn:npc.gunther", "oteryn:npc.captain_seahorse"],
    )
    .await?;
    super::qd_world_fixtures::select_talk_capabilities(&owner, &mut admitted, &[3, 6, 25])?;

    let talk = super::classic_quests_fixtures::talk;
    talk(&mut owner, &admitted, gunther, 601, "hi").await?;
    talk(&mut owner, &admitted, gunther, 602, "yes").await?;
    assert_eq!(progress(h).await?, None);

    let offer = talk(&mut owner, &admitted, gunther, 603, "mission").await?;
    assert!(offer.iter().any(|line| line.contains("giant plant")));
    let refusal = talk(&mut owner, &admitted, gunther, 604, "no").await?;
    assert_eq!(refusal, ["Very well."]);
    talk(&mut owner, &admitted, gunther, 605, "yes").await?;
    assert_eq!(progress(h).await?, None);

    let offer = talk(&mut owner, &admitted, gunther, 606, "adventurer").await?;
    assert!(offer.iter().any(|line| line.contains("giant plant")));
    let acceptance = talk(&mut owner, &admitted, gunther, 607, "yes").await?;
    assert_eq!(
        acceptance,
        ["Speak to Captain Seahorse about Gunther at the Edron ship."]
    );
    assert_eq!(progress(h).await?, Some(1));
    talk(&mut owner, &admitted, gunther, 608, "yes").await?;
    assert_eq!(progress(h).await?, Some(1));

    talk(&mut owner, &admitted, gunther, 609, "bye").await?;
    talk(&mut owner, &admitted, seahorse, 610, "hi").await?;
    let passage = talk(&mut owner, &admitted, seahorse, 611, "gunther").await?;
    assert_eq!(
        passage,
        ["Use the deck planks beside me to board the expedition."]
    );
    assert_eq!(progress(h).await?, Some(2));
    let acceptances: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind("oteryn:quest-reward/podzilla/accept")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(acceptances, 1);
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
