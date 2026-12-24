//! G-11 progress journal capture (5242) on the production schema: off by default, one contiguous
//! stream per family, bytes the wire codec accepts, and a capture that never refuses its owner.
use crate::bestiary_postgres_harness::{
    self as fixture, CHARACTER, Harness, SESSION, TestResult, WORLD, debug, id,
};
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
use oteryn_gameplay_native_admission_source::journal::progress::{
    ProgressPayload, PublishGameJournalProgressV1,
};

const ACCOUNT: &str = "28020304-0506-7008-800a-0b0c0d0e0f28";
const SOURCE: &str = "OTERYN_GAME_PRIMARY";
const LOSE_CONTROL: &str = "UPDATE game_durability_reconnect_sessions SET session_state=1, \
    current_transport_ref=NULL,control_loss_epoch=1,original_grace_deadline=1,predecessor_generation=1 \
    WHERE game_session_id=encode($1,'hex')::uuid AND session_state=2";
const END: &str = "UPDATE game_durability_reconnect_sessions \
    SET session_state=3,current_transport_ref=NULL,prepared_attempt_ref=NULL \
    WHERE game_session_id=encode($1,'hex')::uuid AND session_state IN (1,2)";

fn run(
    name: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
                    let result = case(&h).await;
                    h.cleanup().await?;
                    result?;
                    println!("JOURNAL_PROGRESS_PG_EXECUTED {name}");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(debug)
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

fn uuid_text(seed: u8) -> String {
    let hex: String = id(seed).iter().map(|byte| format!("{byte:02x}")).collect();
    let (a, b, c, d, e) = (
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    );
    format!("{a}-{b}-{c}-{d}-{e}")
}

/// Turns the journal worker's setting and the given families on.
async fn enable(h: &Harness, families: &[&str]) -> TestResult {
    sqlx::query(
        "UPDATE game_journal_export_settings \
         SET game_journal_items_export_enabled=true,source_authority=$1 WHERE singleton",
    )
    .bind(SOURCE)
    .execute(&h.pool)
    .await?;
    sqlx::query("UPDATE game_journal_progress_settings SET families=$1")
        .bind(families)
        .execute(&h.pool)
        .await?;
    Ok(())
}

/// The records of `family` in stream order. Every one passes the wire codec, and its columns are
/// those of its bytes.
async fn records(h: &Harness, family: &str) -> TestResult<Vec<PublishGameJournalProgressV1>> {
    let rows: Vec<(String, String, Option<String>, Vec<u8>, bool)> = sqlx::query_as(
        "SELECT o.source_revision::text,o.record_id::text,o.character_id::text,o.export_bytes, \
         o.export_sha256=sha256(o.export_bytes) \
         FROM game_journal_progress_outbox o JOIN game_journal_progress_streams s USING(stream_id) \
         WHERE s.family=$1 AND o.export_bytes IS NOT NULL ORDER BY o.stream_id,o.source_revision",
    )
    .bind(family)
    .fetch_all(&h.pool)
    .await?;
    rows.into_iter()
        .map(|(revision, record, character, bytes, digest)| {
            let decoded = PublishGameJournalProgressV1::decode(&bytes)
                .map_err(|error| format!("{error:?}: {}", String::from_utf8_lossy(&bytes)))?;
            assert!(digest);
            assert_eq!(decoded.source_authority, SOURCE);
            assert_eq!(decoded.family, family);
            assert_eq!(decoded.source_revision, revision);
            assert_eq!(decoded.record_id, record);
            assert_eq!(decoded.character_id, character);
            Ok(decoded)
        })
        .collect()
}

async fn count(h: &Harness, sql: &'static str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(sql).fetch_one(&h.pool).await?)
}

async fn gaps(h: &Harness) -> TestResult<i64> {
    count(h, "SELECT count(*) FROM game_journal_progress_gaps").await
}

async fn logout(h: &Harness) -> TestResult {
    let session = GameSessionId::decode(&id(SESSION)).map_err(debug)?;
    let transport = AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?;
    let released = FreshAdmissionStore::from_root(h.root.clone())
        .release_logout_session(session, ACCOUNT, transport)
        .await?;
    assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
    Ok(())
}

async fn session(h: &Harness, sql: &'static str) -> TestResult {
    let changed = sqlx::query(sql)
        .bind(id(SESSION).as_slice())
        .execute(&h.pool)
        .await?;
    assert_eq!(changed.rows_affected(), 1);
    Ok(())
}

/// Leaves only the capture triggers on an owner table, so that a case can commit one owner row
/// without the rest of its semantic transaction.
async fn only_capture(h: &Harness, table: &str, triggers: &[&str]) -> TestResult {
    let mut sql = format!("ALTER TABLE {table} DISABLE TRIGGER USER");
    for trigger in triggers {
        sql.push_str(&format!(", ENABLE TRIGGER {trigger}"));
    }
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .execute(&h.pool)
        .await?;
    Ok(())
}

/// One login record as (entered, left, reason).
fn login(
    record: &PublishGameJournalProgressV1,
) -> TestResult<(String, Option<String>, Option<String>)> {
    assert!(record.character_id.is_none() && record.world_id.is_none());
    assert_eq!(record.account_id, ACCOUNT);
    let Some(ProgressPayload::GameLogin(login)) = &record.payload else {
        return Err("a login payload".into());
    };
    assert_ne!(login.login_event_id, uuid_text(SESSION));
    Ok((
        login.entered_at.clone(),
        login.left_at.clone(),
        login.end_reason.clone(),
    ))
}

#[test]
fn game_journal_progress_off_by_default_writes_nothing() -> TestResult {
    run("jprog_off", async |h| {
        super::engnpc2_live_transport::fresh(h).await?;
        logout(h).await?;
        // The families alone do not start it: the worker that expires the payloads is off.
        sqlx::query("UPDATE game_journal_progress_settings SET families=ARRAY['achievement']")
            .execute(&h.pool)
            .await?;
        grant_achievement(h, 1).await?;
        let written = count(
            h,
            "SELECT (SELECT count(*) FROM game_journal_progress_streams)+ \
             (SELECT count(*) FROM game_journal_progress_outbox)+ \
             (SELECT count(*) FROM game_journal_open_logins)+ \
             (SELECT count(*) FROM game_journal_progress_gaps)",
        )
        .await?;
        assert_eq!(written, 0);
        let house_rent =
            sqlx::query("UPDATE game_journal_progress_settings SET families=ARRAY['house_rent']")
                .execute(&h.pool)
                .await;
        assert!(house_rent.is_err(), "no producer, no switch");
        Ok(())
    })
}

#[test]
fn game_journal_progress_login_opens_and_closes_one_entry() -> TestResult {
    run("jprog_login", async |h| {
        enable(h, &["game_login"]).await?;
        super::engnpc2_live_transport::fresh(h).await?;
        let open = records(h, "game_login").await?;
        assert_eq!(open.len(), 1);
        let (entered, left, reason) = login(&open[0])?;
        assert_eq!((left, reason), (None, None));
        logout(h).await?;
        let closed = records(h, "game_login").await?;
        assert_eq!(closed.len(), 2);
        assert_eq!(closed[0], open[0], "a written record is immutable");
        assert_eq!(closed[1].entity_key, open[0].entity_key);
        assert_eq!(closed[1].source_revision, "2");
        let (same, left, reason) = login(&closed[1])?;
        assert_eq!(same, entered);
        assert!(left.is_some());
        assert_eq!(reason.as_deref(), Some("LOGOUT"));
        assert_eq!(
            count(h, "SELECT count(*) FROM game_journal_open_logins").await?,
            0
        );
        assert_eq!(gaps(h).await?, 0);
        Ok(())
    })
}

#[test]
fn game_journal_progress_login_end_reasons() -> TestResult {
    for (name, before, expected) in [
        ("jprog_unknown", None, "UNKNOWN"),
        ("jprog_lost", Some(LOSE_CONTROL), "DISCONNECT"),
        (
            "jprog_revoked",
            Some(
                "UPDATE game_durability_reconnect_sessions SET security_revoked=true \
                 WHERE game_session_id=encode($1,'hex')::uuid",
            ),
            "REVOKED",
        ),
    ] {
        run(name, async move |h| {
            enable(h, &["game_login"]).await?;
            super::engnpc2_live_transport::fresh(h).await?;
            only_capture(
                h,
                "game_durability_reconnect_sessions",
                &["game_journal_login_closed"],
            )
            .await?;
            if let Some(sql) = before {
                session(h, sql).await?;
            }
            session(h, END).await?;
            let records = records(h, "game_login").await?;
            assert_eq!(records.len(), 2);
            assert_eq!(login(&records[1])?.2.as_deref(), Some(expected));
            Ok(())
        })?;
    }
    Ok(())
}

/// An activity, a house and their return end one session and open the next in one transaction.
#[test]
fn game_journal_progress_successor_session_continues_the_login() -> TestResult {
    run("jprog_successor", async |h| {
        enable(h, &["game_login"]).await?;
        super::engnpc2_live_transport::fresh(h).await?;
        only_capture(
            h,
            "game_durability_reconnect_sessions",
            &["game_journal_login_opened", "game_journal_login_closed"],
        )
        .await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query(END)
            .bind(id(SESSION).as_slice())
            .execute(&mut *tx)
            .await?;
        let successor = sqlx::query(
            "INSERT INTO game_durability_reconnect_sessions OVERRIDING USER VALUE SELECT n.* \
             FROM game_durability_reconnect_sessions s, \
             jsonb_populate_record(s,jsonb_build_object('game_session_id',uuidv7(), \
              'session_state',2,'current_transport_ref','\\x09090909090909090909090909090909', \
              'fresh_replay_key',NULL,'initial_fresh_replay_key',s.fresh_replay_key, \
              'character_lease_generation',s.character_lease_generation+1, \
              'control_loss_epoch',1,'original_grace_deadline',1,'predecessor_generation',1)) n \
             WHERE s.game_session_id=encode($1,'hex')::uuid",
        )
        .bind(id(SESSION).as_slice())
        .execute(&mut *tx)
        .await?;
        assert_eq!(successor.rows_affected(), 1);
        tx.commit().await?;
        assert_eq!(records(h, "game_login").await?.len(), 1);
        sqlx::query(
            "UPDATE game_durability_reconnect_sessions SET session_state=3, \
             current_transport_ref=NULL,boss_achievement_explicit_logout=true WHERE session_state=2",
        )
        .execute(&h.pool)
        .await?;
        let closed = records(h, "game_login").await?;
        assert_eq!(closed.len(), 2);
        assert_eq!(closed[1].entity_key, closed[0].entity_key);
        assert_eq!(login(&closed[1])?.2.as_deref(), Some("LOGOUT"));
        assert_eq!(gaps(h).await?, 0);
        Ok(())
    })
}

/// A login that began before capture has no start, so its end writes nothing either.
#[test]
fn game_journal_progress_login_without_a_start_is_not_invented() -> TestResult {
    run("jprog_late", async |h| {
        super::engnpc2_live_transport::fresh(h).await?;
        enable(h, &["game_login"]).await?;
        logout(h).await?;
        assert!(records(h, "game_login").await?.is_empty());
        assert_eq!(gaps(h).await?, 0);
        Ok(())
    })
}

/// One receipt row in which magic and sword move by `change`, up in a build and down in a death. `extra` holds the columns of its table.
async fn receipt(h: &Harness, table: &str, revision: i64, change: i32, extra: &str) -> TestResult {
    let sql = format!(
        "INSERT INTO {table} SELECT (jsonb_populate_record(NULL::{table}, \
          (SELECT jsonb_object_agg(k||'_level_'||w,CASE k WHEN 'magic' THEN 3 ELSE 12 END) \
            FROM unnest(ARRAY['magic','fist','club','sword','axe','distance','shielding','fishing']) k, \
             unnest(ARRAY['before','after']) w) \
          ||(SELECT jsonb_object_agg(k||'_tries_'||w,7) \
            FROM unnest(ARRAY['fist','club','sword','axe','distance','shielding','fishing']) k, \
             unnest(ARRAY['before','after']) w) \
          ||jsonb_build_object('mana_spent_before',9223372036854775806,'mana_spent_after', \
             9223372036854775806+$3::int,'sword_level_after',12+$3::int,'sword_tries_after',7-7*$3::int, \
             'character_id',encode($1,'hex')::uuid,'original_character_revision',$2, \
             'committed_character_revision',$2+1,'level_before',50,'level_after',50, \
             'experience_before',1000,'experience_after',1000,'stamina_minutes_before',2520, \
             'stamina_minutes_after',2520,'offline_pool_s_before',0,'offline_pool_s_after',0, \
             'offline_skill_before',-1,'offline_skill_after',-1,'profile_revision','profile-1', \
             'ruleset_revision','ruleset-1','content_revision','content-1','simulation_revision', \
             'simulation-1','evidence_revision','evidence-1','declaration_revision','declaration-1', \
             'policy_revision','policy-1','reward_revision','reward-1','committed_at',1790000000, \
             'command_binding','\\x01','policy_digest','\\x'||repeat('01',32)) \
          ||{extra})).*",
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id(CHARACTER).as_slice())
        .bind(revision)
        .bind(change)
        .execute(&h.pool)
        .await?;
    Ok(())
}

const BUILD: &str = "jsonb_build_object('build_occurrence_id',uuidv7(),'cause','training', \
    'vocation_before','knight','vocation_after','knight')";
const DEATH: &str = "jsonb_build_object('death_occurrence_id',uuidv7(),'vocation','knight', \
    'experience_lost',0,'blessings_before','{}'::text[],'blessings_after','{}'::text[], \
    'stacked_blessings_consumed','{}'::text[],'lost_item_ids','{}'::uuid[],'black_skull',false, \
    'death_world_id',uuidv7(),'death_channel_id',uuidv7(),'death_scope_kind',1, \
    'death_spatial_position','\\x01','respawn_position','\\x01','death_map_revision','map-1', \
    'death_policy_revision','death-1','created_xact_id','1')";

#[test]
fn game_journal_progress_skill_history_holds_only_changed_skills() -> TestResult {
    run("jprog_skills", async |h| {
        enable(h, &["skill_history"]).await?;
        let (build, death) = (
            "game_character_build_receipts",
            "game_character_death_receipts",
        );
        only_capture(h, build, &["game_journal_build_skills"]).await?;
        only_capture(h, death, &["game_journal_death_skills"]).await?;
        receipt(h, build, 1, 1, BUILD).await?;
        receipt(h, build, 2, 0, &BUILD.replace("training", "logout")).await?;
        receipt(h, death, 3, -1, DEATH).await?;
        let records = records(h, "skill_history").await?;
        assert_eq!(
            records.len(),
            2,
            "a receipt without a changed skill has no record"
        );
        for (record, (revision, cause, change)) in records.iter().zip([
            (
                "2",
                "training",
                [
                    ("magic", 3, 3, "9223372036854775807"),
                    ("sword", 12, 13, "0"),
                ],
            ),
            (
                "4",
                "death",
                [
                    ("magic", 3, 3, "9223372036854775805"),
                    ("sword", 12, 11, "14"),
                ],
            ),
        ]) {
            assert_eq!(record.character_revision.as_deref(), Some(revision));
            assert_eq!(record.occurred_at_unix_ms, "1790000000000");
            let world = uuid_text(WORLD);
            assert_eq!(record.world_id.as_deref(), Some(world.as_str()));
            let Some(ProgressPayload::SkillHistory(history)) = &record.payload else {
                return Err("a skill payload".into());
            };
            assert_eq!(history.cause, cause);
            assert_eq!(history.policy_revision, "policy-1");
            let changes: Vec<_> = history
                .skills
                .iter()
                .map(|s| {
                    (
                        s.skill.as_str(),
                        s.level_before,
                        s.level_after,
                        s.progress_after.as_str(),
                    )
                })
                .collect();
            assert_eq!(changes, change);
        }
        assert_eq!(gaps(h).await?, 0);
        Ok(())
    })
}

#[test]
fn game_journal_progress_quest_and_skull_send_the_committed_state() -> TestResult {
    run("jprog_state", async |h| {
        enable(h, &["quest", "skull"]).await?;
        only_capture(
            h,
            "game_character_quest_states",
            &["game_journal_quest_changed"],
        )
        .await?;
        only_capture(h, "game_character_quest_tracks", &[]).await?;
        only_capture(
            h,
            "game_character_pvp_state",
            &["game_journal_skull_set", "game_journal_skull_changed"],
        )
        .await?;
        let mut tx = h.pool.begin().await?;
        for sql in [
            "INSERT INTO game_character_quest_states VALUES(encode($1,'hex')::uuid, \
             'oteryn:quest/test','content-1',decode(repeat('ab',32),'hex'),2,NULL,2)",
            "INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value, \
             committed_character_revision) SELECT encode($1,'hex')::uuid,k,'oteryn:quest/test',-3,2 \
             FROM unnest(ARRAY['oteryn:track/b','oteryn:track/B','oteryn:track/a']) k",
            "UPDATE game_character_quest_states SET completed_character_revision=3, \
             committed_character_revision=3 WHERE character_id=encode($1,'hex')::uuid",
            "INSERT INTO game_character_pvp_state(character_id,world_id) \
             SELECT character_id,world_id FROM game_character_roots \
             WHERE character_id=encode($1,'hex')::uuid",
        ] {
            sqlx::query(sql)
                .bind(id(CHARACTER).as_slice())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        let quests = records(h, "quest").await?;
        assert_eq!(quests.len(), 1, "only the committed state");
        let Some(ProgressPayload::Quest(quest)) = &quests[0].payload else {
            return Err("a quest payload".into());
        };
        assert!(quest.completed);
        assert_eq!(quest.definition_hash, "ab".repeat(32));
        let tracks: Vec<_> = quest
            .tracks
            .iter()
            .map(|t| (t.track_key.as_str(), t.value.as_str()))
            .collect();
        assert_eq!(
            tracks,
            [
                ("oteryn:track/B", "-3"),
                ("oteryn:track/a", "-3"),
                ("oteryn:track/b", "-3")
            ]
        );
        assert!(records(h, "skull").await?.is_empty(), "no skull, no record");
        for sql in [
            "UPDATE game_character_pvp_state SET skull=1,revision=2, \
             skull_until=to_timestamp(1790086400) WHERE character_id=encode($1,'hex')::uuid",
            "UPDATE game_character_pvp_state SET adventurer_forfeited=true,revision=3 \
             WHERE character_id=encode($1,'hex')::uuid",
            "UPDATE game_character_pvp_state SET skull=0,skull_until=NULL,revision=4 \
             WHERE character_id=encode($1,'hex')::uuid",
        ] {
            sqlx::query(sql)
                .bind(id(CHARACTER).as_slice())
                .execute(&h.pool)
                .await?;
        }
        let skulls: Vec<_> = records(h, "skull")
            .await?
            .into_iter()
            .map(|record| match record.payload {
                Some(ProgressPayload::Skull(skull)) => Ok((
                    record.source_revision,
                    record.projection_revision,
                    skull.skull,
                    skull.skull_until_unix_ms,
                )),
                _ => Err("a skull payload"),
            })
            .collect::<Result<_, _>>()?;
        assert_eq!(
            skulls,
            [
                (
                    "1".into(),
                    Some("2".into()),
                    "RED".into(),
                    Some("1790086400000".into())
                ),
                ("2".into(), Some("4".into()), "NONE".into(), None),
            ]
        );
        assert_eq!(gaps(h).await?, 0);
        Ok(())
    })
}

/// One Account grant, written as its owner writes it.
async fn grant_achievement(h: &Harness, event: u8) -> TestResult {
    sqlx::query(
        "WITH r AS (INSERT INTO game_account_achievement_grant_requests \
          VALUES('oteryn:test',$3,'oteryn:achievement/test_'||$4::text,'r1',$1::uuid, \
          encode($2,'hex')::uuid,1790000000123) RETURNING *) \
         INSERT INTO game_account_achievements \
         SELECT account_id,achievement_key,source_kind,source_event_id FROM r",
    )
    .bind(ACCOUNT)
    .bind(id(CHARACTER).as_slice())
    .bind([event].as_slice())
    .bind(i32::from(event))
    .execute(&h.pool)
    .await?;
    Ok(())
}

#[test]
fn game_journal_progress_achievement_is_an_account_record() -> TestResult {
    run("jprog_achievement", async |h| {
        enable(h, &["achievement"]).await?;
        for event in 1..=3 {
            grant_achievement(h, event).await?;
        }
        let records = records(h, "achievement").await?;
        let revisions: Vec<_> = records.iter().map(|r| r.source_revision.as_str()).collect();
        assert_eq!(revisions, ["1", "2", "3"]);
        assert!(records.iter().all(|r| r.character_id.is_none()));
        assert_eq!(records[0].occurred_at_unix_ms, "1790000000123");
        assert_eq!(gaps(h).await?, 0);
        Ok(())
    })
}

/// A busy stream and a missing outbox cost the record, never the grant, and leave a gap.
#[test]
fn game_journal_progress_failure_never_refuses_the_owner() -> TestResult {
    run("jprog_failure", async |h| {
        enable(h, &["achievement"]).await?;
        grant_achievement(h, 1).await?;
        let mut holder = h.pool.begin().await?;
        sqlx::query("SELECT 1 FROM game_journal_progress_streams FOR UPDATE")
            .execute(&mut *holder)
            .await?;
        grant_achievement(h, 2).await?;
        holder.rollback().await?;
        sqlx::query("ALTER TABLE game_journal_progress_outbox RENAME TO gone")
            .execute(&h.pool)
            .await?;
        grant_achievement(h, 3).await?;
        sqlx::query("ALTER TABLE gone RENAME TO game_journal_progress_outbox")
            .execute(&h.pool)
            .await?;
        grant_achievement(h, 4).await?;
        assert_eq!(
            count(h, "SELECT count(*) FROM game_account_achievements").await?,
            4
        );
        let reasons: Vec<(String, String)> =
            sqlx::query_as("SELECT family,reason FROM game_journal_progress_gaps ORDER BY gap_id")
                .fetch_all(&h.pool)
                .await?;
        assert_eq!(
            reasons,
            [
                ("achievement".into(), "55P03".into()),
                ("achievement".into(), "42P01".into())
            ]
        );
        // The stream itself stays contiguous.
        let records = records(h, "achievement").await?;
        let revisions: Vec<_> = records.iter().map(|r| r.source_revision.as_str()).collect();
        assert_eq!(revisions, ["1", "2"]);
        Ok(())
    })
}

/// The runtime role causes a capture through its own writes and cannot write one itself.
#[test]
fn game_journal_progress_runtime_role_has_no_direct_write() -> TestResult {
    run("jprog_role", async |h| {
        enable(h, &["achievement"]).await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        for sql in [
            "INSERT INTO game_account_achievement_grant_requests SELECT 'oteryn:test','\\x01', \
             'oteryn:achievement/test','r1',account_id,character_id,1 FROM game_character_roots \
             WHERE character_id=encode($1,'hex')::uuid",
            "INSERT INTO game_account_achievements SELECT account_id,'oteryn:achievement/test', \
             'oteryn:test','\\x01' FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        ] {
            sqlx::query(sql)
                .bind(id(CHARACTER).as_slice())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        assert_eq!(records(h, "achievement").await?.len(), 1);
        let denied: bool = sqlx::query_scalar(
            "SELECT bool_and(NOT has_table_privilege('oteryn_game_runtime',t,p)) \
             FROM unnest(ARRAY['game_journal_progress_settings','game_journal_progress_streams', \
              'game_journal_progress_outbox','game_journal_open_logins','game_journal_progress_gaps', \
              'game_journal_progress_fences']) t, unnest(ARRAY['INSERT','UPDATE','DELETE','TRUNCATE']) p",
        )
        .fetch_one(&h.pool)
        .await?;
        assert!(denied);
        let functions: Vec<String> = sqlx::query_scalar(
            "SELECT proname::text FROM pg_proc WHERE proname LIKE 'game\\_journal\\_%' \
             AND (proname LIKE '%progress%' OR proname LIKE '%capture%') \
             AND has_function_privilege('oteryn_game_runtime',oid,'EXECUTE')",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(functions, ["game_journal_progress_purge"]);
        Ok(())
    })
}

#[test]
fn game_journal_progress_purge_expires_and_erases() -> TestResult {
    run("jprog_purge", async |h| {
        enable(h, &["achievement", "skill_history"]).await?;
        only_capture(
            h,
            "game_character_build_receipts",
            &["game_journal_build_skills"],
        )
        .await?;
        for event in 1..=2 {
            grant_achievement(h, event).await?;
        }
        receipt(h, "game_character_build_receipts", 1, 1, BUILD).await?;
        let purge = "SELECT game_journal_progress_purge()::bigint";
        assert_eq!(count(h, purge).await?, 0, "nothing is due");
        sqlx::query(
            "UPDATE game_journal_progress_outbox SET created_at=created_at-interval '31 days' \
             WHERE source_revision=1 AND character_id IS NULL",
        )
        .execute(&h.pool)
        .await?;
        assert_eq!(count(h, purge).await?, 1);
        let floors: Vec<(String, String)> = sqlx::query_as(
            "SELECT family,retained_floor::text FROM game_journal_progress_streams ORDER BY family",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            floors,
            [
                ("achievement".into(), "1".into()),
                ("skill_history".into(), "0".into())
            ]
        );
        // The Character moves to another Account: its records go, the Account's own stay.
        only_capture(
            h,
            "game_character_roots",
            &["game_journal_progress_transferred"],
        )
        .await?;
        sqlx::query(
            "WITH other AS (INSERT INTO game_character_account_guards(account_id) VALUES(uuidv7()) \
             RETURNING account_id) \
             UPDATE game_character_roots SET account_id=(SELECT account_id FROM other) \
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(CHARACTER).as_slice())
        .execute(&h.pool)
        .await?;
        assert_eq!(count(h, purge).await?, 1);
        assert!(records(h, "skill_history").await?.is_empty());
        assert_eq!(records(h, "achievement").await?.len(), 1);
        assert_eq!(
            count(h, "SELECT count(*) FROM game_journal_progress_fences").await?,
            0
        );
        sqlx::query(
            "UPDATE game_journal_progress_outbox SET erased_at=erased_at-interval '121 days' \
             WHERE erased_at IS NOT NULL",
        )
        .execute(&h.pool)
        .await?;
        assert_eq!(count(h, purge).await?, 0);
        assert_eq!(
            count(h, "SELECT count(*) FROM game_journal_progress_outbox").await?,
            1
        );
        Ok(())
    })
}
