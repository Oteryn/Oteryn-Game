use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{TestResult, maintain_ready};
use crate::durability::highscore_snapshot::{
    TIBIADROME_LIFETIME_CATEGORY,
    reply::{HighscoresReply, answer_highscores},
};
use crate::foundation::{CharacterId, WorldId};
use oteryn_protocol_oteryn::highscores::{
    HighscoresQuery, MAX_HIGHSCORES_PAGE_ROWS, decode_highscores_result,
};
use sqlx::types::Uuid;

#[test]
fn highscore_pages_fill_with_visible_rows_and_locate_the_viewer() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "highscores_visible", false, false).await?;
        h.seed_pvp_target().await?;
        let viewer = CharacterId::decode(&id(41)).map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let detached = Uuid::from_bytes(id(101));
        let withdrawn = Uuid::from_bytes(id(102));
        let viewer_uuid = Uuid::from_bytes(*viewer.as_bytes());
        let width = MAX_HIGHSCORES_PAGE_ROWS;
        let peers: Vec<_> = (0..width + 1)
            .map(|index| u8::try_from(150 + index).map(|tag| Uuid::from_bytes(id(tag))))
            .collect::<Result<_, _>>()?;
        sqlx::query(
            "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,
                character_revision,profile_revision,ruleset_revision,content_revision,
                starter_template_revision,name,sex)
             SELECT peer,account_id,world_id,1,1,profile_revision,ruleset_revision,content_revision,
                starter_template_revision,'Rank Peer ' || chr(65 + (n::int-1)/26) || chr(65 + (n::int-1)%26),sex
             FROM game_character_roots CROSS JOIN unnest($1::uuid[]) WITH ORDINALITY AS p(peer,n)
             WHERE character_id=$2",
        ).bind(&peers).bind(viewer_uuid).execute(&h.pool).await?;

        sqlx::query(
            "INSERT INTO game_account_closures(account_id,termination_id,close_operation_id,
                lifecycle_generation,close_generation,state,recovery_generation,closed_at)
             SELECT account_id,$2,$3,1,1,'CLOSED_DETACHED',1,1
             FROM game_character_roots WHERE character_id=$1",
        )
        .bind(detached)
        .bind(Uuid::from_bytes(id(103)))
        .bind(Uuid::from_bytes(id(104)))
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_account_closure_members(close_operation_id,character_id,account_id,root_revision,step)
             SELECT c.close_operation_id,r.character_id,r.account_id,r.character_revision,1
             FROM game_character_roots r JOIN game_account_closures c USING(account_id) WHERE r.character_id=$1",
        ).bind(detached).execute(&h.pool).await?;
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT game_account_closure_detached($1)")
                .bind(detached)
                .fetch_one(&h.pool)
                .await?
        );

        let category = i32::from(TIBIADROME_LIFETIME_CATEGORY);
        let world_uuid = Uuid::from_bytes(*world.as_bytes());
        for captured in [0, 1, width + 1, width + 2, width + 3] {
            let mut rows = Vec::new();
            if captured > width {
                rows.push(detached);
            }
            if captured > width + 1 {
                rows.push(withdrawn);
            }
            let hidden = rows.len();
            if captured > 0 {
                rows.extend(peers.iter().take(captured - hidden - 1).copied());
                rows.push(viewer_uuid);
            }
            assert_eq!(rows.len(), captured);
            let snapshot: i64 = sqlx::query_scalar(
                "INSERT INTO game_world_highscore_snapshots(world_id,category,computed_at_ms,source_cut,row_count)
                 VALUES($1,$2,100,'visibility test',$3) RETURNING snapshot_id",
            ).bind(world_uuid).bind(category).bind(i32::try_from(captured)?).fetch_one(&h.pool).await?;
            sqlx::query(
                "INSERT INTO game_world_highscore_rows(snapshot_id,filter,position,rank,character_id,name,vocation,level,value_primary,value_progress)
                 SELECT $1,0,n,n,character,'Rank Knight','knight',100,100,0
                 FROM unnest($2::uuid[]) WITH ORDINALITY AS r(character,n)",
            ).bind(snapshot).bind(&rows).execute(&h.pool).await?;
            sqlx::query(
                "INSERT INTO game_world_highscore_heads(world_id,category,current_snapshot_id) VALUES($1,$2,$3)
                 ON CONFLICT (world_id,category) DO UPDATE SET current_snapshot_id=EXCLUDED.current_snapshot_id",
            ).bind(world_uuid).bind(category).bind(snapshot).execute(&h.pool).await?;

            let visible = captured - hidden;
            let expected: Vec<u64> =
                (u64::try_from(hidden)? + 1..=u64::try_from(captured)?).collect();
            for (page, ranks) in [
                (1, &expected[..visible.min(width)]),
                (2, &expected[visible.min(width)..]),
            ] {
                maintain_ready(&h.root).await?;
                let reply = answer_highscores(
                    &h.root,
                    world,
                    viewer,
                    HighscoresQuery {
                        world: None,
                        page_count: false,
                        details: true,
                        category: u32::try_from(category)?,
                        vocation: 0,
                        page,
                        snapshot_id: if page == 1 {
                            0
                        } else {
                            u64::try_from(snapshot)?
                        },
                    },
                )
                .await;
                assert!(
                    matches!(reply, HighscoresReply::Result(_)),
                    "captured {captured}, page {page}: {reply:?}"
                );
                let HighscoresReply::Result(bytes) = reply else {
                    return Err("highscore result".into());
                };
                let page = decode_highscores_result(&bytes).map_err(debug)?;
                assert_eq!(page.snapshot_id, u64::try_from(snapshot)?);
                assert_eq!(
                    page.rows.iter().map(|row| row.rank).collect::<Vec<_>>(),
                    ranks
                );
                assert_eq!(page.has_more, page.page == 1 && visible > width);
                assert_eq!(
                    page.own_page,
                    (visible != 0).then_some(if visible > width { 2 } else { 1 })
                );
                assert_eq!(
                    page.own_row.map(|row| row.rank),
                    (visible != 0).then_some(u64::try_from(captured)?)
                );
            }
        }
        h.cleanup().await
    })
}
