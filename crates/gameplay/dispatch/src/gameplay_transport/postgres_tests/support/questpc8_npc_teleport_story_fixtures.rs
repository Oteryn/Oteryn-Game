use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::durability::character_authority::ReconciledCharacterAuthority;

pub(super) const RAPANAIO: &str = "qengine-rewards-s10-rapanaio";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let [peter] = super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.peter"]).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let before = owner
        .root
        .read_character_quest_state(authority, fence.character_id)
        .await
        .map_err(debug)?;
    let revision: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    let paid: i64 = sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
        .fetch_one(&h.pool)
        .await?;
    super::classic_quests_fixtures::talk(owner, admitted, peter, 5400, "hi").await?;
    super::classic_quests_fixtures::talk(owner, admitted, peter, 5401, "factory").await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let placed = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(
        (
            placed.position().x,
            placed.position().y,
            placed.position().floor
        ),
        (32859, 31302, 7)
    );
    assert!(!owner.states.newhaven_travel.held(admitted.game_session_id));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_pending_arrivals")
            .fetch_one(&h.pool)
            .await?,
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_quest_npc_teleport_receipts")
            .fetch_one(&h.pool)
            .await?,
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_newhaven_travel_receipts")
            .fetch_one(&h.pool)
            .await?,
        paid
    );
    assert_eq!(sqlx::query_scalar::<_,String>("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?,revision);
    let after = owner
        .root
        .read_character_quest_state(authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(after.tracks(), before.tracks());
    assert_eq!(after.states(), before.states());
    super::classic_quests_fixtures::talk(owner, admitted, peter, 5401, "factory").await?;
    let replayed = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(
        replayed.revision(),
        placed.revision(),
        "replay never places twice"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_quest_npc_teleport_receipts")
            .fetch_one(&h.pool)
            .await?,
        1
    );
    Ok(())
}

pub(super) async fn exercise_rapanaio(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    use super::classic_quests_fixtures::{install, progress, talk};
    use crate::durability::quest_state::{
        QuestCause, QuestTransitionOutcome, QuestTransitionRequest,
    };
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_quests::quest::{
        QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, isle_of_evil as isle,
    };
    use std::sync::Arc;

    let [captain, island] = install(
        owner,
        admitted,
        ["oteryn:npc.rapanaio_boat", "oteryn:npc.rapanaio_isle_of_evil"],
    )
    .await?;
    let book = isle::load()?;
    talk(owner, admitted, captain, 6400, "hi").await?;
    assert_eq!(
        talk(owner, admitted, captain, 6401, "mission").await?,
        book.reply("rapanaio_boat:90").ok_or("mission refusal")?.lines
    );

    let mission = format!("{}mission06", isle::PREFIX);
    let questline = format!("{}questline", isle::PREFIX);
    let setup = "oteryn:quest-transition/s10-fixture-rapanaio-departure";
    let catalogue = Arc::new(
        owner
            .quest_catalogue
            .as_ref()
            .ok_or("quest catalogue")?
            .with_fixture_transition(QuestTransition {
                key: setup.into(),
                quest: isle::QUEST.into(),
                effects: [(mission.clone(), 1), (questline.clone(), 12)]
                    .into_iter()
                    .map(|(track, value)| QuestEffect {
                        track,
                        from: QuestComparison::Any,
                        effect: QuestEffectKind::Set(value),
                    })
                    .collect(),
                completes: false,
                experience: None,
                world_change: None,
            })
            .map_err(debug)?,
    );
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    {
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let result = slot
            .commit_quest_transition(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: setup.into(),
                    cause: QuestCause::Command(CommandRef::new(
                        session,
                        CommandId::new(6402).map_err(debug)?,
                    )),
                },
                catalogue,
            )
            .await
            .map_err(debug)?;
        assert!(matches!(result, QuestTransitionOutcome::Committed(_)));
    }
    owner.refresh_quest_session(session, false).await;

    let actor = admitted.runtime_actor.ok_or("actor")?;
    let origin = owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?;
    talk(owner, admitted, captain, 6403, "mission").await?;
    for command in 6404..6411 {
        talk(owner, admitted, captain, command, "yes").await?;
    }
    assert_eq!(progress(owner, admitted, authority, &mission).await?, 1);
    assert_eq!(progress(owner, admitted, authority, &questline).await?, 12);
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
        origin.position()
    );
    assert_eq!(
        talk(owner, admitted, captain, 6411, "yes").await?,
        book.reply("rapanaio_boat:131").ok_or("departure reply")?.lines
    );
    assert_eq!(progress(owner, admitted, authority, &mission).await?, 2);
    assert_eq!(progress(owner, admitted, authority, &questline).await?, 13);
    let placed = owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?;
    let at = placed.position();
    assert_eq!((at.x, at.y, at.floor), (32668, 31457, 6));
    assert!(!owner.states.newhaven_travel.held(session));
    talk(owner, admitted, captain, 6411, "yes").await?;
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.revision(),
        placed.revision()
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_quest_npc_teleport_receipts")
            .fetch_one(&h.pool).await?,
        1
    );
    talk(owner, admitted, captain, 6412, "bye").await?;
    talk(owner, admitted, island, 6413, "hi").await?;
    assert_eq!(
        talk(owner, admitted, island, 6414, "mission").await?,
        book.reply("rapanaio_isle_of_evil:85").ok_or("start Mission 7")?.lines
    );
    let mission_seven = format!("{}mission07", isle::PREFIX);
    let repeat_access = format!("{}rapanaio-travel", isle::KV_PREFIX);
    assert_eq!(progress(owner, admitted, authority, &mission_seven).await?, 1);
    assert_eq!(progress(owner, admitted, authority, &repeat_access).await?, 1);
    assert_eq!(progress(owner, admitted, authority, &questline).await?, 14);

    // The compact fixture brings the player back to the boat after Mission 7 starts.
    talk(owner, admitted, island, 6415, "bye").await?;
    owner.runtime.lock().await
        .relocate_arena_player(actor, session, placed, origin.position())
        .map_err(debug)?;
    talk(owner, admitted, captain, 6416, "hi").await?;
    assert_eq!(
        talk(owner, admitted, captain, 6417, "evil isle").await?,
        book.reply("rapanaio_boat:79").ok_or("repeat offer")?.lines
    );
    talk(owner, admitted, captain, 6418, "yes").await?;
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
        at,
        "the offered repeat voyage must depart"
    );
    assert_eq!(progress(owner, admitted, authority, &mission).await?, 2);
    assert_eq!(progress(owner, admitted, authority, &questline).await?, 14);
    assert_eq!(progress(owner, admitted, authority, &mission_seven).await?, 1);
    assert_eq!(progress(owner, admitted, authority, &repeat_access).await?, 1);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_quest_npc_teleport_receipts")
            .fetch_one(&h.pool).await?,
        2
    );
    Ok(())
}
