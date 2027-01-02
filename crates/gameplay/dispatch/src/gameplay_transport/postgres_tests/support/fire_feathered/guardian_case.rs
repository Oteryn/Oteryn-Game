use crate::durability::{
    quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest},
    world_event::changes,
};
use crate::foundation::{CommandId, CommandRef, GameSessionId};
use oteryn_gameplay_quests::quest::{
    fire_feathered_native,
    log::{QuestLogFacts, QuestLogState, loader::load_embedded_quest_log},
};
pub(super) async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let world = scope.world_id();
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world.as_bytes().as_slice()).bind([7_u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    let _day = h.root.world_changes(world, 1).await?.ok_or("current day")?;
    // Fixture is already in the awake phase; physical phase producer is covered separately.
    sqlx::query("UPDATE game_world_change_counters SET state=jsonb_set(state,'{stage}','3') WHERE world_id=encode($1,'hex')::uuid AND change_key='the_fire_feathered_serpent'")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(fixture::debug)?;
    let catalogue = std::sync::Arc::new(loaded.catalogue().clone());
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let session = GameSessionId::decode(&fixture::id(fixture::SESSION)).map_err(fixture::debug)?;
    // A previous personal completion and fresh energies predate this world cycle.
    // The live writer rejects synthetic transitions touching the protected reward tracks.
    {
        use fire_feathered_native::{CHARGED, PERSONAL_COMPLETION, QUEST};
        let mut keys = fire_feathered_native::tracks();
        keys.push(PERSONAL_COMPLETION);
        keys.sort_unstable();
        let hash = catalogue
            .definition_hash(QUEST)
            .ok_or("Guardian definition")?;
        let mut seed = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        // Character integrity wants the root, the progression row and one receipt per revision.
        let advanced = sqlx::query("WITH prior AS (UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1 RETURNING character_id,character_revision) UPDATE game_character_progression_state p SET character_revision=prior.character_revision FROM prior WHERE p.character_id=prior.character_id AND p.character_revision=1")
        .bind(fixture::id(fixture::CHARACTER).as_slice()).execute(&mut *seed).await?;
        assert_eq!(advanced.rows_affected(), 1);
        let receipt = sqlx::query("INSERT INTO game_character_quest_receipts(character_id,cause_kind,cause_id,cause_ordinal,transition_key,quest_key,request_binding,pinned_content_revision,definition_hash,completes,track_keys,values_before,values_after,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at) SELECT character_id,'command',encode($2,'hex')::uuid,1,'oteryn:test/guardian-history',$3,sha256(uuid_send(character_id)),'content-1',$7,true,$4,$5,$6,1,2,level,level,total_experience,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,1 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(fixture::id(fixture::CHARACTER).as_slice()).bind(fixture::id(95).as_slice()).bind(QUEST)
        .bind(keys.as_slice()).bind(vec![0_i64; keys.len()]).bind(vec![CHARGED; keys.len()]).bind(hash.as_slice())
        .execute(&mut *seed).await?;
        assert_eq!(receipt.rows_affected(), 1);
        let state = sqlx::query("INSERT INTO game_character_quest_states(character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,completed_character_revision,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,2,2,2)")
        .bind(fixture::id(fixture::CHARACTER).as_slice()).bind(QUEST).bind(catalogue.content_revision()).bind(hash.as_slice())
        .execute(&mut *seed).await?;
        assert_eq!(state.rows_affected(), 1);
        for key in keys {
            let row = sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,2)")
            .bind(fixture::id(fixture::CHARACTER).as_slice()).bind(key).bind(QUEST).bind(CHARGED)
            .execute(&mut *seed).await?;
            assert_eq!(row.rows_affected(), 1);
        }
        seed.commit().await?;
    }
    let request = |ordinal| -> fixture::TestResult<QuestTransitionRequest> {
        Ok(QuestTransitionRequest {
            transition_key: fire_feathered_native::COMPLETE.into(),
            cause: QuestCause::Command(CommandRef::new(
                session,
                CommandId::new(ordinal).map_err(fixture::debug)?,
            )),
        })
    };
    let completed = h
        .root
        .commit_character_quest_transition(
            &authority,
            &h.node,
            fixture::fence(2)?,
            request(1)?,
            catalogue.clone(),
        )
        .await?;
    assert!(
        matches!(&completed, QuestTransitionOutcome::Committed(_)),
        "native completion: {completed:?}"
    );
    let character = fixture::fence(2)?.character_id;
    let copy = h
        .root
        .read_character_quest_state(&authority, character)
        .await?;
    let journal = load_embedded_quest_log(&loaded)?.content;
    let index = journal
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == fire_feathered_native::QUEST)
        .ok_or("Fire-Feathered journal entry")?;
    let index = u32::try_from(index)?;
    let line = journal
        .line(&JournalFacts(&copy), index)
        .ok_or("Fire-Feathered journal line after reloading stored state")?;
    assert!(line.completed);
    assert_eq!(line.missions.len(), 1);
    assert!(line.missions[0].done);
    let state = || async {
        Ok::<serde_json::Value,Box<dyn std::error::Error>>(sqlx::query_scalar("SELECT state FROM game_world_change_counters WHERE world_id=encode($1,'hex')::uuid AND change_key='the_fire_feathered_serpent'").bind(world.as_bytes().as_slice()).fetch_one(&h.pool).await?)
    };
    let after = state().await?;
    assert_eq!(after["stage"], 3);
    assert_eq!(after["condition"], true);
    for track in fire_feathered_native::tracks() {
        let value:i64=sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2").bind(fixture::id(fixture::CHARACTER).as_slice()).bind(track).fetch_one(&h.pool).await?;
        assert_eq!(value, 0);
    }
    assert!(matches!(
        h.root
            .commit_character_quest_transition(
                &authority,
                &h.node,
                fixture::fence(3)?,
                request(1)?,
                catalogue.clone()
            )
            .await?,
        QuestTransitionOutcome::AlreadyCommitted(_)
    ));
    assert!(matches!(
        h.root
            .commit_character_quest_transition(
                &authority,
                &h.node,
                fixture::fence(3)?,
                request(2)?,
                catalogue
            )
            .await?,
        QuestTransitionOutcome::Refused(_)
    ));
    assert_eq!(state().await?, after);
    // Mission completion alone did not end the change. The final native-counter
    // Renegade death reaches the independent 2000-kill arm of the conjunction.
    sqlx::query("UPDATE game_world_change_counters SET state=jsonb_set(state,'{counts,1}','1999') WHERE world_id=encode($1,'hex')::uuid AND change_key='the_fire_feathered_serpent'").bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    let day = h.root.world_changes(world, 1).await?.ok_or("awake day")?;
    let crate::foundation::RuntimeScopeRefV1::Channel { channel_id, .. } = scope else {
        return Err("channel".into());
    };
    let mut occurrence = world.as_bytes().to_vec();
    occurrence.extend_from_slice(channel_id.as_bytes());
    occurrence.extend_from_slice(&1_u64.to_be_bytes());
    occurrence.extend_from_slice(&100_u32.to_be_bytes());
    occurrence.extend_from_slice(&1_u64.to_be_bytes());
    let event = changes::counters::CreditEvent {
        source_kind: 1,
        occurrence,
        credits: vec![(
            changes::counters::CounterKind::FireFeathered,
            changes::counters::Credit::Kill(1),
        )],
        counter_generations: day.counter_generations,
        occurred_at_ms: 100,
        character: Some(
            crate::foundation::CharacterId::decode(fixture::fence(3)?.character_id.as_bytes())
                .map_err(fixture::debug)?,
        ),
    };
    let generation = crate::foundation::ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    assert!(matches!(
        h.root
            .credit_world_change_event(&authority, &h.node, scope, generation, 1, event)
            .await?,
        changes::counters::CreditOutcome::Applied { .. }
    ));
    assert_eq!(state().await?["stage"], 1);
    let after_reset = h
        .root
        .read_character_quest_state(&authority, character)
        .await?;
    assert_eq!(journal.line(&JournalFacts(&after_reset), index), Some(line));
    Ok(())
}

struct JournalFacts<'a>(&'a crate::durability::quest_state::QuestStateCopy);

impl QuestLogFacts for JournalFacts<'_> {
    fn track_value(&self, track: &str) -> Option<i64> {
        self.0.tracks().get(track).copied()
    }

    fn quest_state(&self, quest: &str) -> Option<QuestLogState<'_>> {
        let state = self.0.states().get(quest)?;
        Some(QuestLogState {
            pinned_content_revision: &state.pinned_content_revision,
            completed: state.completed,
        })
    }
}
