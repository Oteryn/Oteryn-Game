use crate::bestiary_postgres_harness::{
    CHARACTER, Harness, TestResult, configured_admin, debug, fence, id, runtime,
};
use crate::durability::account_achievement::{
    AchievementCatalogueLookup, AchievementGrantRequest, AchievementSourceEvent,
};
use crate::durability::DurabilityRoot;
use crate::native_admission_source::public_projections::v2::{Body, Family, encode};
use oteryn_gameplay_progression::achievement_catalogue::VersionedCatalogue;
use serde_json::{Value, json};
use sqlx::Executor;

const KEY: &str = "oteryn:achievement/hunting_permit";
const OTHER: &str = "01934f10-7c04-7001-805b-3b1122334402";
const HOLDER: &str = "01934f10-7c01-7001-805b-3b1122334402";
const WORLD: &str = "01934f10-7c02-7001-805b-3b1122334402";
const SHARD: &str = include_str!(
    "../../../../../docs/contracts/fixtures/achievement-feed-v1/catalogue-source.fixture.json"
);

fn run(
    tag: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async {
                let h = Harness::create(admin, tag, false).await.map_err(debug)?;
                let result = case(&h).await.map_err(debug);
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "G-4 PostgreSQL case panicked")?
        .map_err(Into::into)
}

async fn sync(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    h.root
        .sync_public_achievement_catalogue(&authority)
        .await
        .map_err(debug)?;
    Ok(())
}

async fn grant(h: &Harness, key: &str, tag: u8) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    h.root
        .commit_test_achievement_grants(
            &authority,
            &h.node,
            fence(1)?,
            vec![AchievementGrantRequest {
                achievement_key: key.into(),
                catalogue: AchievementCatalogueLookup::Earnable {
                    revision: "1".into(),
                },
                source: AchievementSourceEvent {
                    kind: "oteryn:g4-test".into(),
                    event_id: id(tag).to_vec(),
                },
            }],
        )
        .await
        .map_err(debug)?;
    Ok(())
}

async fn head(h: &Harness, character: u8) -> TestResult<(i64, Value)> {
    Ok(sqlx::query_as(
        "SELECT revision,payload FROM game_public_v2_heads
          WHERE family='character_achievements' AND subject=encode($1,'hex')::uuid::text",
    )
    .bind(id(character).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn change_root(h: &Harness, statement: &'static str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    // Import only the historical authority rows for this isolated test. The
    // exercised capture triggers are ENABLE ALWAYS and still run at commit.
    tx.execute("SET LOCAL session_replication_role=replica")
        .await?;
    sqlx::query(statement)
        .bind(id(CHARACTER).as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn g4_runtime_catalogue_sync_publishes_achievements() -> TestResult {
    run("g4_runtime", async |h| {
        grant(h, KEY, 66).await?;

        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL ROLE oteryn_game_runtime").await?;
        let (role, can_update_epoch): (String, bool) = sqlx::query_as(
            "SELECT current_user::text, has_any_column_privilege('game_public_projection_epoch', 'UPDATE')",
        )
        .fetch_one(&mut *tx)
        .await?;
        assert_eq!(role, "oteryn_game_runtime");
        assert!(!can_update_epoch);
        tx.rollback().await?;

        // DurabilityRoot opens its own transactions, so apply the same role to each connection.
        let root = DurabilityRoot::connect_test_runtime(&format!(
            "{}?options=-c%20role%3Doteryn_game_runtime",
            h.database.url
        ))?;
        assert!(root.maintain_ready_once().await?);
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = root.open_character_authority(&seal).await.map_err(debug)?;
        root.sync_public_achievement_catalogue(&authority)
            .await
            .map_err(debug)?;

        let family = Family::CharacterAchievements;
        let snapshot = root
            .next_public_v2(&authority, family, &[])
            .await
            .map_err(debug)?
            .ok_or("runtime catalogue sync did not make an achievement head publishable")?;
        let Body::Achievements(rows) = &snapshot.body else {
            return Err("expected an achievement snapshot".into());
        };
        let [row] = rows.as_slice() else {
            return Err("expected one character achievement row".into());
        };
        let catalogue = VersionedCatalogue::embedded().map_err(debug)?;
        assert_eq!(row.catalogue_revision, catalogue.revision);
        assert_eq!(row.earned.len(), 1);
        assert_eq!(row.earned[0].key, KEY);
        encode("oteryn:game:primary", &snapshot).map_err(debug)?;

        root.ack_public_v2(&authority, &snapshot)
            .await
            .map_err(debug)?;
        root.sync_public_achievement_catalogue(&authority)
            .await
            .map_err(debug)?;
        assert!(
            root.next_public_v2(&authority, family, &[])
                .await
                .map_err(debug)?
                .is_none()
        );
        Ok(())
    })
}

#[test]
fn g4_fresh_cut_distinguishes_earned_and_known_empty() -> TestResult {
    run("g4_fresh", async |h| {
        sync(h).await?;
        let empty = head(h, CHARACTER).await?;
        h.pool
            .execute("ALTER TABLE game_account_achievements DISABLE TRIGGER public_v2_earned")
            .await?;
        grant(h, "oteryn:achievement/allow_cookies", 61).await?;
        assert_eq!(head(h, CHARACTER).await?, empty);
        println!("G4_RED committed fact without earned capture left the head empty");
        h.pool
            .execute("ALTER TABLE game_account_achievements ENABLE TRIGGER public_v2_earned")
            .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let first = h
            .root
            .next_public_v2(&authority, Family::CharacterAchievements, &[])
            .await
            .map_err(debug)?
            .ok_or("initial empty head")?;
        assert!(
            matches!(&first.body, Body::Achievements(rows) if rows.len() == 1 && rows[0].earned.is_empty())
        );
        grant(h, KEY, 62).await?;
        let earned = head(h, CHARACTER).await?;
        assert!(earned.0 > empty.0);
        let catalogue = VersionedCatalogue::embedded().map_err(debug)?;
        assert_eq!(earned.1[0]["catalogue_revision"], catalogue.revision);
        assert_eq!(
            earned.1[0]["earned"].as_array().ok_or("earned rows")?.len(),
            2
        );
        assert_eq!(earned.1[0]["earned"][1]["key"], KEY);
        grant(h, KEY, 65).await?;
        assert_eq!(head(h, CHARACTER).await?, earned);
        h.root
            .ack_public_v2(&authority, &first)
            .await
            .map_err(debug)?;
        let successor = h
            .root
            .next_public_v2(&authority, Family::CharacterAchievements, &[])
            .await
            .map_err(debug)?
            .ok_or("old ACK erased a successor")?;
        assert!(successor.projection_revision > first.projection_revision);

        h.pool
            .execute(
                "ALTER TABLE game_character_roots ENABLE ALWAYS TRIGGER public_v2_character_root",
            )
            .await?;
        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica")
            .await?;
        sqlx::query(
            "INSERT INTO game_character_roots
             (character_id,account_id,world_id,lifecycle,character_revision,profile_revision,
              ruleset_revision,content_revision,starter_template_revision,name)
             SELECT $2::text::uuid,$3::text::uuid,world_id,1,1,profile_revision,ruleset_revision,
                    content_revision,starter_template_revision,'Feed Empty'
              FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(CHARACTER).as_slice())
        .bind(OTHER)
        .bind(HOLDER)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let payload: Value = sqlx::query_scalar(
            "SELECT payload FROM game_public_v2_heads
              WHERE family='character_achievements' AND subject=$1",
        )
        .bind(OTHER)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(payload[0]["earned"], json!([]));
        Ok(())
    })
}

#[test]
fn g4_catalogue_change_requires_recapture_before_coverage() -> TestResult {
    run("g4_catalogue", async |h| {
        sync(h).await?;
        let before = head(h, CHARACTER).await?;
        sqlx::query("UPDATE game_public_v2_achievement_catalogue SET revision='g4-old'")
            .execute(&h.pool)
            .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        assert!(
            h.root
                .next_public_v2(&authority, Family::CharacterAchievements, &[])
                .await
                .is_err()
        );
        assert!(
            h.root
                .public_v2_facts(&authority, Family::CharacterAchievements)
                .await
                .is_err()
        );
        println!("G4_RED mismatching catalogue withheld heads and coverage");
        sync(h).await?;
        let next = head(h, CHARACTER).await?;
        assert!(next.0 > before.0);
        let catalogue = VersionedCatalogue::embedded().map_err(debug)?;
        assert_eq!(next.1[0]["catalogue_revision"], catalogue.revision);
        assert!(
            h.root
                .public_v2_facts(&authority, Family::CharacterAchievements)
                .await
                .map_err(debug)?
                .oldest_undelivered_ms
                .is_some()
        );
        Ok(())
    })
}

#[test]
fn g4_rename_and_retirement_preserve_the_earned_fact() -> TestResult {
    run("g4_retire", async |h| {
        sync(h).await?;
        grant(h, KEY, 63).await?;
        let before = head(h, CHARACTER).await?;
        let mut shard: Value = serde_json::from_str(SHARD)?;
        let original = VersionedCatalogue::from_shards(&[SHARD]).map_err(debug)?;
        let exported: Value = serde_json::from_str(include_str!(
            "../../../../../docs/contracts/fixtures/achievement-feed-v1/catalogue.valid.json"
        ))?;
        assert_eq!(exported["catalogue_revision"], original.revision);
        let original_entry = original.entries.get(KEY).ok_or("fixture key")?;
        assert_eq!(
            exported["achievements"][0]["featureable"],
            original_entry.is_public_active()
        );
        assert!(original_entry.is_public_active());
        shard["records"][0]["name"] = json!("Renamed Hunting Permit");
        shard["records"][0]["identity"]["revision"] = json!("2");
        let renamed = serde_json::to_string(&shard)?;
        let renamed = VersionedCatalogue::from_shards(&[&renamed]).map_err(debug)?;
        let renamed_entry = renamed.entries.get(KEY).ok_or("renamed fixture key")?;
        assert_ne!(original_entry.name, renamed_entry.name);
        assert_ne!(original_entry.revision, renamed_entry.revision);
        assert!(renamed_entry.is_public_active());

        shard["records"][0]["identity"]["revision"] = json!("3");
        shard["records"][0]["retired"] = json!(true);
        shard["records"][0]["points"] = json!(0);
        let retired = serde_json::to_string(&shard)?;
        let retired = VersionedCatalogue::from_shards(&[&retired]).map_err(debug)?;
        let entry = retired.entries.get(KEY).ok_or("retired fixture key")?;
        assert!(renamed_entry.is_public_active());
        println!(
            "G4_RED reusing the pre-retirement featureable flag would retain a retired selection"
        );
        assert!(!entry.is_public_active());
        sqlx::query("UPDATE game_public_v2_achievement_catalogue SET revision=$1, entries=$2")
            .bind(&retired.revision)
            .bind(json!({(KEY): {"revision": entry.revision, "retired": entry.retired}}))
            .execute(&h.pool)
            .await?;
        h.pool
            .execute("SELECT game_public_projection_resync('character_achievements',false)")
            .await?;
        let after = head(h, CHARACTER).await?;
        assert!(after.0 > before.0);
        assert_eq!(after.1[0]["earned"], before.1[0]["earned"]);
        assert_eq!(after.1[0]["catalogue_revision"], retired.revision);
        Ok(())
    })
}

#[test]
fn g4_lifecycle_and_transfer_replace_the_previous_subject_view() -> TestResult {
    run("g4_lifecycle", async |h| {
        sync(h).await?;
        grant(h, KEY, 64).await?;
        let before = head(h, CHARACTER).await?;
        h.pool
            .execute("ALTER TABLE game_character_roots DISABLE TRIGGER public_v2_character_root")
            .await?;
        change_root(h, "UPDATE game_character_roots SET world_id='01934f10-7c02-7001-805b-3b1122334402', character_revision=2 WHERE character_id=encode($1,'hex')::uuid").await?;
        assert_eq!(head(h, CHARACTER).await?, before);
        println!("G4_RED missing root capture left the old World bound to the earned view");
        h.pool
            .execute(
                "ALTER TABLE game_character_roots ENABLE ALWAYS TRIGGER public_v2_character_root",
            )
            .await?;
        h.pool
            .execute("SELECT game_public_projection_resync('character_achievements',false)")
            .await?;
        let moved = head(h, CHARACTER).await?;
        assert!(moved.0 > before.0);
        assert_eq!(moved.1[0]["world_id"], WORLD);
        assert_eq!(moved.1[0]["earned"], before.1[0]["earned"]);

        change_root(h, "UPDATE game_character_roots SET account_id='01934f10-7c01-7001-805b-3b1122334402', character_revision=3 WHERE character_id=encode($1,'hex')::uuid").await?;
        let transferred = head(h, CHARACTER).await?;
        assert!(transferred.0 > moved.0);
        assert_eq!(transferred.1[0]["character_revision"], "3");
        assert_eq!(transferred.1[0]["earned"], json!([]));

        h.pool.execute("ALTER TABLE game_account_closure_members ENABLE ALWAYS TRIGGER public_v2_closure_member").await?;
        change_root(h, "INSERT INTO game_account_closure_members(close_operation_id,character_id,account_id,root_revision,step)
            SELECT '01934f10-7c03-7001-805b-3b1122334402',character_id,account_id,character_revision,1
            FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").await?;
        let detached = head(h, CHARACTER).await?;
        assert!(detached.0 > transferred.0);
        assert_eq!(detached.1, json!([]));
        change_root(
            h,
            "DELETE FROM game_account_closure_members WHERE character_id=encode($1,'hex')::uuid",
        )
        .await?;
        assert_eq!(head(h, CHARACTER).await?.1[0]["earned"], json!([]));
        change_root(h, "UPDATE game_character_roots SET lifecycle=4, character_revision=4 WHERE character_id=encode($1,'hex')::uuid").await?;
        let deleted = head(h, CHARACTER).await?;
        assert!(deleted.0 > detached.0);
        assert_eq!(deleted.1, json!([]));
        Ok(())
    })
}
