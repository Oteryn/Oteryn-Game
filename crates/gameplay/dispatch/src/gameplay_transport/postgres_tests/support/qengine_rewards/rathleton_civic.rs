use super::*;

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    replay: bool,
) -> TestResult {
    let election = oteryn_gameplay_world_change::owner::civic::rathleton().ok_or("election")?;
    let [npc] = super::super::classic_quests_fixtures::install(owner, admitted, [&election.npc]).await?;
    let highest = election.ranks.last().ok_or("ranks")?.threshold;
    super::super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h, owner, admitted, &[(election.rights.clone(), highest)], 106,
    ).await?;
    // Read newly seeded prerequisites through the normal quest session refresh.
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|_| "quest fence")?.ok_or("quest fence")?;
    owner.refresh_quest_session(admitted.game_session_id, false).await;

    let speak = async |owner: &mut ComposedFreshAdmission<'_, '_, '_>, admitted: &mut AdmittedSession, text: &str| -> TestResult<u64> {
        let command = admitted.continuity.next_command_id;
        admitted.continuity.next_command_id += 1;
        assert_eq!(talk(owner, admitted, npc, command, text).await?, NpcIntentDisposition::Ok, "{text}");
        Ok(command)
    };
    for word in ["hi", "voting", "status", "yes"] {
        speak(owner, admitted, word).await?;
    }
    let last = if replay { 1 } else { election.ranks.len() };
    let mut spent = 0;
    for rank in &election.ranks[..last] {
        let amount = (rank.threshold - spent).to_string();
        for word in ["shortcut", "fungi", &amount] {
            speak(owner, admitted, word).await?;
        }
        spent = rank.threshold;
        if replay {
            use crate::gameplay_transport::connection::UseCommand;
            let current = owner.current_quest_fence(admitted.game_session_id).await
                .map_err(|_| "confirmation fence")?.ok_or("confirmation fence")?;
            let command_id = admitted.continuity.next_command_id;
            admitted.continuity.next_command_id += 1;
            let command = UseCommand {
                game_session_id: admitted.game_session_id, command_id,
                item_fence: Some(current.item_fence()),
            };
            let actor = admitted.runtime_actor.ok_or("actor")?;
            owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
                .ok_or("clock")?;
            owner.states.npc_conversations.fixture_interrupt_quest_dialogue_commit(
                command.game_session_id, command_id,
            )?;
            let lost = owner.npc_talk(actor, command, NpcTalkIntent {
                npc_actor: npc, text: "yes".into(),
            }).await;
            assert!(lost.unknown, "lost acknowledgement");
            let recovered = owner.resume_npc_bank(actor, command).await.ok_or("vote receipt")?;
            assert!(!recovered.unknown);
            assert_eq!(recovered.disposition, NpcIntentDisposition::Ok);
            let extra = admitted.continuity.next_command_id;
            admitted.continuity.next_command_id += 1;
            let _ = talk(owner, admitted, npc, extra, "yes").await?;
            speak(owner, admitted, "results").await?;
        } else {
            speak(owner, admitted, "yes").await?;
            for word in ["promotion", "yes"] {
                speak(owner, admitted, word).await?;
            }
        }
    }
    let state = owner.root.read_character_quest_state(owner.character, fence.character_id)
        .await.map_err(debug)?;
    assert_eq!(state.tracks().get(&election.rights), Some(&(highest - spent)));
    assert_eq!(state.tracks().get(&election.spent_track), Some(&spent));
    assert_eq!(state.tracks().get(&election.journal_track), Some(&1));
    let votes: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(votes),0)::bigint FROM game_world_civic_ballot_totals
         WHERE election_key=$1 AND topic='shortcut' AND choice='fungi'",
    ).bind(&election.key).fetch_one(&h.pool).await?;
    assert_eq!(votes, spent);
    // Tibiadrome/Rotation starts Wed 14 July 2021. The next Monday save
    // opens the fortnight numbered for the Thursday it contains.
    let current: bool = sqlx::query_scalar(
        "SELECT bool_and(period = 1345 + floor((game_server_save_day(clock_timestamp())
            - DATE '2021-07-19')::numeric / 14)::bigint)
         FROM game_world_civic_ballot_totals WHERE election_key=$1",
    ).bind(&election.key).fetch_one(&h.pool).await?;
    assert!(current, "ballot outside Monday server-save period");
    if !replay {
        assert!(state.states().get(&election.quest).is_some_and(|state| state.completed));
        let achievements: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key LIKE 'oteryn:achievement/rathleton_%'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(achievements, i64::try_from(last)?);
    }
    Ok(())
}
