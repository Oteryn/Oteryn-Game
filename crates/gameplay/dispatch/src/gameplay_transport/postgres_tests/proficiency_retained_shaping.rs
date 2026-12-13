use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use crate::durability::character_proficiency::{
    DurableProficiencyState, ProficiencyDefinitions, StoredProficiencyTrack,
};
use crate::gameplay_transport::weapon_proficiency::ProductionProficiencyCatalogue;
use crate::gameplay_transport::weapon_proficiency::shaping::modified_value;
use oteryn_gameplay_content::content::{
    import_committed_proficiency_shaping, import_retired_proficiency_shaping_r1,
};
use oteryn_gameplay_domain::domain::{
    CharacterRevision, weapon_proficiency::ProficiencyModifiedPerk,
};
use sqlx::{Acquire, Row, types::Uuid};

const WEAPON: &str = "oteryn:item.tibia.i3264";
const WRITE_SLOT: &str = "
    INSERT INTO game_character_proficiency_modifications
        (character_id,item_key,slot,level,shaping_key,shaping_revision,entry_index,rank,
         committed_character_revision,last_proficiency_occurrence_id)
    VALUES($1,$2,1,0,$3,$4,$5,$6,2,$7)
    ON CONFLICT (character_id,item_key,slot) DO UPDATE
        SET shaping_revision=EXCLUDED.shaping_revision,entry_index=EXCLUDED.entry_index,rank=EXCLUDED.rank
    RETURNING level,shaping_key,shaping_revision,entry_index,rank";

#[test]
fn retained_proficiency_shaping_rows_load_with_their_own_revision() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(
            admin,
            "proficiency_retained_shaping",
            false,
            false,
        )
        .await?;
        let catalogue = ProductionProficiencyCatalogue::embedded().ok_or("weapon catalogue")?;
        let resolved = catalogue
            .resolve_weapon(WEAPON)
            .ok_or("weapon definition")?;
        let definition = &resolved.definition_key;
        let key = format!(
            "oteryn:proficiency-shaping.{}",
            definition
                .strip_prefix("oteryn:proficiency.")
                .ok_or("definition key")?
        );
        let character = Uuid::from_bytes(id(41));
        let occurrence = Uuid::from_bytes(id(91));
        let progress = resolved.shape.track_shape().final_progress();
        let mut selections = vec![None; usize::from(resolved.shape.track_shape().perk_levels())];
        selections[0] = Some(0);
        let mut stored = StoredProficiencyTrack {
            state: DurableProficiencyState::new(
                WEAPON,
                definition.as_str(),
                resolved.definition_revision.as_str(),
                u64::from(progress),
                selections.clone(),
            )
            .map_err(debug)?,
            committed_character_revision: CharacterRevision::new(2).map_err(debug)?,
            last_proficiency_occurrence_id: *occurrence.as_bytes(),
            modifications: [None, None],
        };

        // Sweep storage-admitted rows in a scratch transaction. The immediate SQL
        // retention trigger and CHECKs run, and no synthetic command lineage is committed.
        let mut tx = h.pool.begin().await?;
        sqlx::query(
            "INSERT INTO game_character_proficiency(character_id,item_key,definition_key,definition_revision,
                 progress,selections,committed_character_revision,last_proficiency_occurrence_id)
             VALUES($1,$2,$3,$4,$5,$6,2,$7)",
        ).bind(character).bind(WEAPON).bind(definition).bind(&resolved.definition_revision)
            .bind(i64::from(progress)).bind(selections.iter().map(|choice| choice.map(i16::from)).collect::<Vec<_>>())
            .bind(occurrence).execute(&mut *tx).await?;

        let mut entry_limit = 0;
        let mut rank_limit = 0;
        let old = import_retired_proficiency_shaping_r1().map_err(debug)?;
        let current = import_committed_proficiency_shaping().map_err(debug)?;
        for (shaping, expected_active) in [(old, false), (current, true)] {
            let active: bool = sqlx::query_scalar(
                "SELECT active FROM game_proficiency_shaping_revisions WHERE shaping_key=$1 AND shaping_revision=$2",
            ).bind(&key).bind(&shaping.revision).fetch_one(&mut *tx).await?;
            assert_eq!(active, expected_active);
            let vocation = shaping
                .definition_vocations
                .get(definition)
                .ok_or("shaping vocation")?;
            let pool = shaping.pools.get(vocation).ok_or("shaping pool")?;
            entry_limit = i16::try_from(pool.len())?;
            rank_limit = i16::try_from(pool.first().ok_or("shaping entry")?.rank_values.len())?;
            for (index, entry) in pool.iter().enumerate() {
                for (rank, value) in entry.rank_values.iter().enumerate() {
                    let row = sqlx::query(WRITE_SLOT)
                        .bind(character)
                        .bind(WEAPON)
                        .bind(&key)
                        .bind(&shaping.revision)
                        .bind(i16::try_from(index)?)
                        .bind(i16::try_from(rank)?)
                        .bind(occurrence)
                        .fetch_one(&mut *tx)
                        .await?;
                    let slot = ProficiencyModifiedPerk {
                        level: u8::try_from(row.try_get::<i16, _>("level")?)?,
                        shaping_key: row.try_get("shaping_key")?,
                        shaping_revision: row.try_get("shaping_revision")?,
                        entry_index: u8::try_from(row.try_get::<i16, _>("entry_index")?)?,
                        rank: u8::try_from(row.try_get::<i16, _>("rank")?)?,
                        pending_offer: None,
                    };
                    if index == 0 {
                        stored.modifications[0] = Some(slot.clone());
                        let live = catalogue.live_track(&stored);
                        assert_eq!(live.as_ref().map(|track| track.progress), Some(progress));
                        let live = live.ok_or("retained track")?;
                        assert_eq!(live.modifications, stored.modifications);
                        let cast = catalogue
                            .cast_perks(WEAPON, &live, None)
                            .ok_or("retained cast perks")?;
                        assert_eq!(cast.spell_augments().len(), 0);
                    }
                    assert_eq!(
                        modified_value(&slot, definition),
                        Some((entry.identity.as_str(), entry.unit, *value)),
                        "revision {}, entry {index}, rank {rank}",
                        shaping.revision,
                    );
                }
            }
        }
        for (revision, index, rank) in [
            ("shaping-r1", -1, 0),
            ("shaping-r1", entry_limit, 0),
            ("shaping-r1", 0, -1),
            ("shaping-r1", 0, rank_limit),
            ("shaping-unknown", 0, 0),
        ] {
            let mut savepoint = tx.begin().await?;
            let error = sqlx::query(WRITE_SLOT)
                .bind(character)
                .bind(WEAPON)
                .bind(&key)
                .bind(revision)
                .bind(index)
                .bind(rank)
                .bind(occurrence)
                .fetch_one(&mut *savepoint)
                .await
                .err()
                .ok_or("invalid shaping row admitted")?;
            assert_eq!(
                error
                    .as_database_error()
                    .and_then(|error| error.code())
                    .as_deref(),
                Some("23514")
            );
            savepoint.rollback().await?;
        }
        tx.rollback().await?;
        h.cleanup().await
    })
}
