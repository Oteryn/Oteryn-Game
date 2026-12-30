use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::domain::CharacterId;
use crate::durability::DurabilityError;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::cyclopedia_tracker::TrackerKind;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::cyclopedia_tracker::TrackerAction;

const RACE_KEPT: &str = "oteryn:creature.rat";
const RACE_NEW: &str = "oteryn:creature.dragon";
const BOSS_KEPT: &str = "oteryn:creature.ferumbras";
const BOSS_NEW: &str = "oteryn:creature.orshabaal";
const TRACKERS: [(TrackerKind, &str, &str); 2] = [
    (TrackerKind::Bestiary, RACE_KEPT, RACE_NEW),
    (TrackerKind::Bosstiary, BOSS_KEPT, BOSS_NEW),
];

#[test]
fn f_p22c_cross_character_and_stale_generation_cannot_add_or_remove() -> TestResult {
    scenario(
        "f_p22c_cross_character_and_stale_generation_cannot_add_or_remove",
        async |h, authority, current| {
            let before = membership(h).await?;
            let foreign = CurrentCharacterItemFence {
                character_id: CharacterId::from_bytes(id(101)).map_err(debug)?,
                ..current
            };
            let stale = CurrentCharacterItemFence {
                character_lease_generation: current.character_lease_generation - 1,
                ..current
            };
            for fence in [foreign, stale] {
                for (kind, kept, new) in TRACKERS {
                    for change in [(TrackerAction::Add, new), (TrackerAction::Remove, kept)] {
                        assert_eq!(
                            h.root
                                .cyclopedia_tracker(
                                    authority,
                                    &h.node,
                                    fence,
                                    kind,
                                    Some(change),
                                    SpellLanePermit::of_fresh_scope(fence.runtime_scope).await?,
                                    known_key,
                                )
                                .await
                                .map_err(debug)?,
                            None,
                            "{fence:?} {kind:?} {change:?}"
                        );
                        assert_eq!(membership(h).await?, before);
                    }
                }
            }
            Ok(())
        },
    )
}

#[test]
fn f_p22c_failed_tracker_commit_rolls_back_add_and_remove() -> TestResult {
    scenario(
        "f_p22c_failed_tracker_commit_rolls_back_add_and_remove",
        async |h, authority, current| {
            sqlx::raw_sql(
                "CREATE FUNCTION refuse_tracker_commit() RETURNS trigger LANGUAGE plpgsql AS
                 'BEGIN RAISE EXCEPTION ''tracker commit refused'' USING ERRCODE = ''23514''; END';
                 CREATE CONSTRAINT TRIGGER refuse_tracker_commit
                 AFTER INSERT OR DELETE ON game_character_cyclopedia_tracker
                 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION refuse_tracker_commit()",
            )
            .execute(&h.pool)
            .await?;
            let before = membership(h).await?;
            for (kind, kept, new) in TRACKERS {
                for change in [(TrackerAction::Add, new), (TrackerAction::Remove, kept)] {
                    let result = h
                        .root
                        .cyclopedia_tracker(
                            authority,
                            &h.node,
                            current,
                            kind,
                            Some(change),
                            SpellLanePermit::of_fresh_scope(current.runtime_scope).await?,
                            known_key,
                        )
                        .await;
                    assert!(
                        matches!(result, Err(DurabilityError::CommitRejected)),
                        "{kind:?} {change:?}: {result:?}"
                    );
                    assert_eq!(membership(h).await?, before);
                }
            }
            Ok(())
        },
    )
}

fn known_key(key: &str) -> bool {
    matches!(key, RACE_KEPT | RACE_NEW | BOSS_KEPT | BOSS_NEW)
}

type MembershipRow = (Vec<u8>, i16, String);

async fn membership(h: &Harness) -> TestResult<Vec<MembershipRow>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(character_id), tracker_kind, creature_key
         FROM game_character_cyclopedia_tracker ORDER BY character_id, tracker_kind, creature_key",
    )
    .fetch_all(&h.pool)
    .await?)
}

fn scenario(
    name: &'static str,
    check: impl for<'a> AsyncFnOnce(
        &'a Harness,
        &'a ReconciledCharacterAuthority<'a, 'a>,
        CurrentCharacterItemFence,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "p22c_refusals", false, false).await?;
                prepare_current_session(&h).await?;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(GameSessionId::decode(&id(50)).map_err(debug)?)
                    .await?
                    .0;
                let current = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
                h.seed_appearance_observer().await?;
                sqlx::query(
                    "INSERT INTO game_character_bosstiary_progress(character_id,boss_key,kill_count)
                     SELECT character_id, keys.key, 1 FROM game_character_roots
                     CROSS JOIN unnest(ARRAY[$1,$2]::text[]) AS keys(key)",
                )
                .bind(BOSS_KEPT)
                .bind(BOSS_NEW)
                .execute(&h.pool)
                .await?;
                sqlx::query(
                    "INSERT INTO game_character_cyclopedia_tracker(character_id,tracker_kind,creature_key)
                     SELECT character_id, tracker.kind, tracker.key FROM game_character_roots
                     CROSS JOIN (VALUES (1,$1::text),(2,$2::text)) AS tracker(kind,key)",
                )
                .bind(RACE_KEPT)
                .bind(BOSS_KEPT)
                .execute(&h.pool)
                .await?;
                assert_eq!(membership(&h).await?.len(), 4);
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                check(&h, &authority, current).await?;
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "tracker refusal scenario panicked")??;
    Ok(())
}
