use super::fixture::{Harness, debug, id, pvp_source_death_fixture};
use super::{
    Dependencies, TestResult, kill_reward_e2e_fixtures::scenario_thread, prepare_current_session,
    reset,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::character_info::PageRequest;
use oteryn_protocol_oteryn::cyclopedia_character::{CharacterTab, KillStatus, TabView};

#[test]
fn cyclopedia_history_uses_separate_death_and_kill_windows_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "cyclopedia_history_windows", true, false)
                .await?;
        eprintln!(
            "POSTGRES_STARTED S7 cyclopedia_history_uses_separate_death_and_kill_windows_postgres"
        );
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
        let now: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM now()) * 1000)::bigint")
            .fetch_one(&h.pool)
            .await?;
        let days_ago = |days: i64| now - days * 24 * 60 * 60 * 1_000;

        let mut tx = h.pool.begin().await?;
        // Backdate committed history without letting the write guards assign today's timestamp.
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        for (occurrence, victim, age) in [(90, 41, 31), (91, 41, 29), (92, 60, 71), (93, 60, 69)] {
            sqlx::query(
                "INSERT INTO game_character_death_receipts(
                    death_occurrence_id,command_binding,policy_digest,character_id,
                    original_character_revision,committed_character_revision,level_before,level_after,
                    experience_before,experience_after,experience_lost,blessings_before,blessings_after,
                    lost_item_ids,death_world_id,death_channel_id,death_spatial_position,
                    death_map_revision,respawn_position,death_policy_revision,profile_revision,
                    ruleset_revision,content_revision,simulation_revision,evidence_revision,
                    declaration_revision,policy_revision,reward_revision,committed_at)
                 VALUES (encode($1,'hex')::uuid,decode('01','hex'),decode(repeat('01',32),'hex'),
                    encode($2,'hex')::uuid,$3::bigint,$3::bigint+1,20,20,0,0,0,'{}','{}','{}',
                    encode($4,'hex')::uuid,encode($5,'hex')::uuid,decode('01','hex'),'fixture',
                    decode('01','hex'),'fixture','fixture','fixture','fixture','fixture',
                    'fixture','fixture','fixture','fixture',$6)",
            )
            .bind(id(occurrence).as_slice())
            .bind(id(victim).as_slice())
            .bind(i64::from(occurrence))
            .bind(id(42).as_slice())
            .bind(id(43).as_slice())
            .bind(days_ago(age))
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            "INSERT INTO game_character_unjustified_points
                (character_id, death_occurrence_id, victim_character_id, points_milli, committed_at)
             SELECT encode($1,'hex')::uuid, death_occurrence_id, character_id, 1000,
                    to_timestamp(committed_at::double precision / 1000)
               FROM game_character_death_receipts
              WHERE character_id = encode($2,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .bind(id(60).as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let victim: String = sqlx::query_scalar(
            "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(60).as_slice())
        .fetch_one(&h.pool)
        .await?;

        let store = FreshAdmissionStore::from_root(h.root.clone());
        let (current, _) = store
            .current_session_at(GameSessionId::decode(&id(50)).map_err(debug)?)
            .await?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        let page = PageRequest::new(0, 2).ok_or("history page")?;
        let deaths = h
            .root
            .read_cyclopedia_character_tab(
                &authority,
                &h.node,
                fence,
                fence.character_id,
                CharacterTab::RecentDeaths,
                page,
                now,
            )
            .await
            .map_err(debug)?;
        let kills = h
            .root
            .read_cyclopedia_character_tab(
                &authority,
                &h.node,
                fence,
                fence.character_id,
                CharacterTab::RecentPvpKills,
                page,
                now,
            )
            .await
            .map_err(debug)?;
        let summary = h
            .root
            .read_character_info(
                &authority,
                fence.character_id,
                fence.character_id,
                page,
                now,
            )
            .await
            .map_err(debug)?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let early_delete = sqlx::query(
            "DELETE FROM game_character_unjustified_points
             WHERE character_id = encode($1,'hex')::uuid
               AND death_occurrence_id = encode($2,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .bind(id(93).as_slice())
        .execute(&mut *tx)
        .await;
        tx.rollback().await?;
        let dependencies = Dependencies::new()?;
        let owner = dependencies.owner(&h, &authority);
        let cleaned = owner
            .drain_source_pvp_expiry()
            .await
            .ok_or("current owner PvP cleanup refused")?;
        let retained: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT uuid_send(death_occurrence_id) FROM game_character_unjustified_points
             WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_all(&h.pool)
        .await?;
        drop(owner);
        drop(store);
        drop(authority);
        drop(seal);
        h.cleanup().await?;

        assert_eq!(
            deaths,
            TabView::RecentDeaths(vec![(days_ago(29), "Died at Level 20".into())])
        );
        assert_eq!(
            kills,
            TabView::RecentPvpKills(vec![(
                days_ago(69),
                KillStatus::Unjustified,
                format!("Killed {victim}.").into()
            )])
        );
        // The Character Info summary ends with two little-endian u16 history counts.
        assert_eq!(
            summary.get(1 + 8 * size_of::<i64>()..),
            Some(&[1, 0, 1, 0][..])
        );
        let guard_rejected_early_delete = matches!(
            &early_delete,
            Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("23514")
        );
        assert_eq!(
            (cleaned.points, retained, guard_rejected_early_delete),
            (1, vec![id(93).to_vec()], true),
            "cleanup must retain the 69-day kill and the database must reject its early delete: {early_delete:?}"
        );
        Ok(())
    })
}
