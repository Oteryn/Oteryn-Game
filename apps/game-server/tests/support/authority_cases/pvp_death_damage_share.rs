//! A monster kill is a PvP death only when players dealt 5 % of the recent damage.
use crate::bestiary_postgres_harness::{
    CHARACTER, Harness, TestResult, WORLD, configured_admin, debug, fence, id, runtime,
};
use crate::character_progression_postgres_cases::pvp_death_request;
use crate::domain::CharacterId;
use crate::durability::DurabilityError;
use crate::durability::character_death::PublicDeathCause;
use crate::durability::character_death::promotion::DeathPremiumOwner;
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::durability::pvp_state::{PvpDeadlineKinds, PvpWriteAhead};
use std::{future::Future, pin::Pin};

const ATTACKER: u8 = 60;
const REGULAR: &str = "oteryn:blessing.spiritual_shielding";
const TWIST: &str = "oteryn:blessing.twist_of_fate";

struct RecentDamage(Option<u64>);

impl DeathPremiumOwner for RecentDamage {
    fn recent_damage(&self) -> Option<u64> {
        self.0
    }

    fn current<'a>(
        &'a self,
        _: &'a mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Pin<Box<dyn Future<Output = Result<bool, DurabilityError>> + Send + 'a>> {
        Box::pin(async { Ok(false) })
    }
}

#[test]
fn a_monster_kill_consumes_blessings_by_the_player_damage_share() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "pvp_death_share", false).await?;
                    let outcome = settle_shares(&h).await;
                    h.cleanup().await?;
                    outcome?;
                    println!(
                        "POSTGRES_CASE_COMPLETED a_monster_kill_consumes_blessings_by_the_player_damage_share"
                    );
                    TestResult::Ok(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "PvP death share thread panicked")??;
    Ok(())
}

async fn settle_shares(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let owner = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    sqlx::query(
        "INSERT INTO game_character_roots
         (character_id, account_id, world_id, lifecycle, character_revision,
          profile_revision, ruleset_revision, content_revision, starter_template_revision, name)
         SELECT encode($2,'hex')::uuid, account_id, encode($3,'hex')::uuid, lifecycle, 1,
                profile_revision, ruleset_revision, content_revision, starter_template_revision,
                'Share Attacker'
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(CHARACTER).as_slice())
    .bind(id(ATTACKER).as_slice())
    .bind(id(WORLD).as_slice())
    .execute(&h.pool)
    .await?;
    h.root
        .write_ahead_pvp_deadlines(
            &owner,
            &h.node,
            fence(1)?,
            vec![PvpWriteAhead {
                character_id: CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
                kinds: PvpDeadlineKinds {
                    logout_block: true,
                    ..PvpDeadlineKinds::default()
                },
            }],
        )
        .await
        .map_err(debug)?;
    let sequencer = CharacterRevisionSequencer::new();
    // Of 100 damage the player dealt 4 (a PvE death), 5 (a PvP death), then 4 without a known
    // total (a PvP death, as after a restart).
    for (tag, player_damage, total, kept) in [
        (90_u8, 4_i32, Some(100), TWIST),
        (91, 5, Some(100), REGULAR),
        (92, 4, None, REGULAR),
    ] {
        // Held blessings and harm receipts are fixture setup only.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_character_blessings(character_id, blessing_key, provenance)
             VALUES (encode($1,'hex')::uuid, $2, 'fixture'), (encode($1,'hex')::uuid, $3, 'fixture')
             ON CONFLICT DO NOTHING",
        )
        .bind(id(CHARACTER).as_slice())
        .bind(REGULAR)
        .bind(TWIST)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_character_pvp_harm
             (game_session_id,command_id,ordinal,victim,attacker,binding,damage,unjustified)
             VALUES(encode($1,'hex')::uuid,$2::bigint,0,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,$6,true)",
        )
        .bind(id(77).as_slice())
        .bind(i64::from(tag))
        .bind(id(CHARACTER).as_slice())
        .bind(id(ATTACKER).as_slice())
        .bind([7_u8; 32].as_slice())
        .bind(player_damage)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        sqlx::query(
            "INSERT INTO game_character_pvp_ledger
             (victim_character_id, contributor_character_id, buckets, last_at, compact, compact_kind)
             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, '[]', clock_timestamp(), true, 1)",
        )
        .bind(id(CHARACTER).as_slice())
        .bind(id(ATTACKER).as_slice())
        .execute(&h.pool)
        .await?;
        let mut request = pvp_death_request(tag)?;
        request.public_cause = Some(PublicDeathCause::native_creature(
            "oteryn:creature.dragon",
            "Dragon",
        ));
        request.pvp_contributors = vec![PvpDeathContributor {
            character_id: CharacterId::from_bytes(id(ATTACKER)).map_err(debug)?,
            kind: PvpContributorKind::Damage,
            unjustified: true,
        }];
        let settled = h
            .root
            .settle_runtime_player_death(
                &sequencer,
                &owner,
                &h.node,
                fence(1)?,
                request.clone(),
                None,
                Some(&RecentDamage(total)),
            )
            .await
            .map_err(|error| format!("settle {player_damage} of {total:?}: {error:?}"))?;
        assert_eq!(settled.blessings_before, [REGULAR, TWIST]);
        assert_eq!(
            settled.blessings_after,
            [kept],
            "{player_damage} of {total:?} damage by the player"
        );
        // The total is lost in a restart; the committed death still replays.
        let replay = h
            .root
            .settle_runtime_player_death(
                &sequencer,
                &owner,
                &h.node,
                fence(1)?,
                request,
                None,
                Some(&RecentDamage(None)),
            )
            .await
            .map_err(|error| format!("replay {player_damage} of {total:?}: {error:?}"))?;
        assert_eq!(replay, settled);
        // The contributor rule still counts the frag of every such death.
        let frags: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_unjustified_points
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(ATTACKER).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(frags, i64::from(tag - 89));
    }
    Ok(())
}
