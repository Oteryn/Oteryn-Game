//! An admin stats correction keeps the build's mana encoding: a reload after it reads the
//! encoding of the newest build receipt before it, never the correction's own intent digest.
use crate::bestiary_postgres_harness::{
    self as harness, Harness, TestResult, debug, fence, id, runtime,
};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use oteryn_gameplay_content::content::training_formula::CompiledTrainingFormula;

#[test]
fn admin_correction_keeps_the_wiki_mana_encoding_on_reload_postgres() -> TestResult {
    let Some(admin) = harness::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "admin_mana_encoding", true).await?;
                    let result = exercise(&h).await;
                    let cleanup = h.cleanup().await;
                    result.and(cleanup)
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "admin mana encoding scenario panicked")?
        .map_err(Into::into)
}

async fn exercise(h: &Harness) -> TestResult {
    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!("../../../../../tools/content-schema/native-gameplay/build-training.json"),
        &harness::context().content,
    )
    .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let before = DurableBuildState::default();
    let after = convert_vocation(&formula, &before, "monk")?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            fence(1)?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(80))?,
                cause: BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            &formula,
        )
        .await?;
    // Banked magic progress, so the encoding is observable (a seed build has none).
    let occurrence = BuildOccurrence::from_bytes(id(81))?;
    let character = fence(2)?.character_id;
    let before = h
        .root
        .read_character_build_state(&authority, character)
        .await?;
    let after = DurableBuildState::new(before.vocation(), (1, 100), before.skills())?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            fence(2)?,
            BuildChangeRequest {
                occurrence,
                cause: BuildCause::Training,
                before,
                after,
                pruned_stance: None,
            },
            &formula,
        )
        .await?;
    assert!(
        !h.root
            .read_character_build_state(&authority, character)
            .await?
            .legacy_mana()
    );

    // The native writer and the offline SQL correction (migration 3692) both bind the raw
    // intent digest and repoint the build projection. This digest starts with the version-3
    // tag and both legacy flags.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let correction: sqlx::types::Uuid = sqlx::query_scalar(
        "INSERT INTO game_character_build_receipts
         SELECT (jsonb_populate_record(r, jsonb_build_object(
             'build_occurrence_id', game_character_uuid_v7(),
             'cause', 'admin_correction',
             'command_binding', '\\x0303' || repeat('ab', 30),
             'vocation_before', r.vocation_after,
             'original_character_revision', r.committed_character_revision,
             'committed_character_revision', r.committed_character_revision + 1))).*
         FROM game_character_build_receipts r
         WHERE r.build_occurrence_id = encode($1, 'hex')::uuid
         RETURNING build_occurrence_id",
    )
    .bind(occurrence.as_bytes().as_slice())
    .fetch_one(&mut *tx)
    .await?;
    let repointed = sqlx::query(
        "UPDATE game_character_build_state
         SET last_build_occurrence_id = $1,
             committed_character_revision = committed_character_revision + 1
         WHERE character_id = encode($2, 'hex')::uuid",
    )
    .bind(correction)
    .bind(character.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(repointed.rows_affected(), 1);
    tx.commit().await?;
    let binding: Vec<u8> = sqlx::query_scalar(
        "SELECT r.command_binding FROM game_character_build_state b
         JOIN game_character_build_receipts r ON r.build_occurrence_id = b.last_build_occurrence_id
         WHERE b.character_id = encode($1, 'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(binding[..2], [3, 3]);

    let reloaded = h
        .root
        .read_character_build_state(&authority, character)
        .await?;
    assert_eq!(reloaded.magic(), (1, 100));
    assert!(!reloaded.legacy_mana());
    drop(authority);
    drop(seal);
    Ok(())
}
