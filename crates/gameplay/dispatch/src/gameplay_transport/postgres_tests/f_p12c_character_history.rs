use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, id, pvp_source_death_fixture, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, debug, prepare_current_session, reset};
use crate::domain::CharacterId;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
    convert_vocation,
};
use crate::durability::character_death::PublicDeathCause;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::foundation::{AuthenticatedTransportRefV1, CharacterLease};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::cyclopedia_character::{
    CAPABILITY_CYCLOPEDIA_CHARACTER_V1 as CAPABILITY,
    CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1 as DEATH_DETAILS,
    COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB as TAB, DeathDetails, KillStatus, TabExtension, TabView,
};
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, encode_client_command};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[derive(Clone, Copy)]
enum Case {
    Consent,
    Unavailable,
    Resume,
    Parity,
}

#[test]
fn foreign_kill_history_refuses_reads_and_suppresses_replays_without_consent() -> TestResult {
    run_case(
        Case::Consent,
        "foreign_kill_history_refuses_reads_and_suppresses_replays_without_consent",
    )
}

#[test]
fn unavailable_postgres_refuses_fresh_kill_history_without_returning_prior_data() -> TestResult {
    run_case(
        Case::Unavailable,
        "unavailable_postgres_refuses_fresh_kill_history_without_returning_prior_data",
    )
}

#[test]
fn resumed_kill_history_replays_unapplied_page_and_fresh_page_sees_new_kill() -> TestResult {
    run_case(
        Case::Resume,
        "resumed_kill_history_replays_unapplied_page_and_fresh_page_sees_new_kill",
    )
}

#[test]
fn live_stats_and_kill_history_preserve_reference_values_and_page_order() -> TestResult {
    run_case(
        Case::Parity,
        "live_stats_and_kill_history_preserve_reference_values_and_page_order",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| scenario(admin, case).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "f_p12c_history", true, false).await?;
    let evidence = if matches!(case, Case::Resume) {
        let evidence = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        Some(evidence)
    } else {
        prepare_current_session(&h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(&h, &authority);
    if let Some(evidence) = &evidence {
        owner.evidence = &evidence.evidence;
    }
    for character in [60, 61, 62] {
        pvp_source_death_fixture::seed_root(&h.pool, 41, character, 42).await?;
    }
    let committed_kill = if matches!(case, Case::Consent) {
        Some(settle_unjustified_death(&h, &owner).await?)
    } else {
        None
    };
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = item_fence_of(store.current_session(admitted.game_session_id).await?);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &[
            OfferedCapability {
                id: CAPABILITY,
                requires: &[],
            },
            OfferedCapability {
                id: DEATH_DETAILS,
                requires: &[CAPABILITY],
            },
        ],
        if matches!(case, Case::Consent) {
            &[CAPABILITY, DEATH_DETAILS]
        } else {
            &[CAPABILITY]
        },
    )
    .ok_or("Cyclopedia capability")?;
    let at: i64 = sqlx::query_scalar(
        "SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint - 10000",
    )
    .fetch_one(&h.pool)
    .await?;

    match case {
        Case::Consent => {
            let (at, victim) = committed_kill.ok_or("committed death")?;
            let mut target = vec![3, 0, 0, 1];
            target.extend_from_slice(&id(60));
            assert_eq!(
                exchange(&owner, &mut admitted, 1, TAB, &target).await?,
                (CommandStatus::Rejected, Vec::new())
            );
            grant_consent(&h).await?;
            assert_eq!(
                exchange(&owner, &mut admitted, 2, TAB, &target).await?,
                (
                    CommandStatus::Accepted,
                    kill_page(at, KillStatus::Unjustified, &victim)?
                )
            );
            sqlx::query("DELETE FROM game_vip_consents WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(60).as_slice())
                .execute(&h.pool)
                .await?;
            assert_eq!(
                exchange(&owner, &mut admitted, 2, TAB, &target).await?,
                (CommandStatus::DuplicateReplay, Vec::new())
            );
            assert_eq!(
                exchange(&owner, &mut admitted, 3, TAB, &target).await?,
                (CommandStatus::Rejected, Vec::new())
            );
            capture_extended_death(&h, &owner, &mut admitted).await?;
        }
        Case::Unavailable => {
            stage_kill(&h, 60, 61, 90, at, false)
                .await?
                .commit()
                .await?;
            grant_consent(&h).await?;
            let mut target = vec![3, 0, 0, 1];
            target.extend_from_slice(&id(60));
            assert_eq!(
                exchange(&owner, &mut admitted, 1, TAB, &target).await?,
                (
                    CommandStatus::Accepted,
                    kill_page(at, KillStatus::Unjustified, "Pvpcj")?
                )
            );
            // Keep the history owner unavailable across any holder reconnection.
            let mut blocked = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_character_unjustified_points IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *blocked)
                .await?;
            let refused = exchange(&owner, &mut admitted, 2, TAB, &target).await;
            blocked.rollback().await?;
            // The refusal names the busy database, so the client may ask again.
            assert_eq!(
                refused?,
                (
                    CommandStatus::Rejected,
                    oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec()
                )
            );
        }
        Case::Resume => resume_page(&h, &owner, admitted, at).await?,
        Case::Parity => reference_pages(&h, &owner, admitted, at).await?,
    }
    drop(owner);
    drop(authority);
    drop(seal);
    drop(evidence);
    h.cleanup().await
}

async fn settle_unjustified_death(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<(i64, String)> {
    sqlx::query(
        "INSERT INTO game_character_pvp_state(character_id, world_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid)",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .execute(&h.pool)
    .await?;
    pvp_source_death_fixture::seed_ledger(&h.pool, 41, 60, true, Some(1), "0 seconds").await?;
    pvp_source_death_fixture::seed_ledger(&h.pool, 41, 61, false, Some(1), "0 seconds").await?;
    let mut harm = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *harm)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_pvp_harm(game_session_id,command_id,ordinal,victim,attacker,binding,damage,unjustified)
         VALUES(encode($3,'hex')::uuid,1,0,encode($1,'hex')::uuid,encode($2,'hex')::uuid,$4,25,false)",
    ).bind(id(41).as_slice()).bind(id(61).as_slice()).bind(id(77).as_slice())
        .bind([7_u8; 32].as_slice()).execute(&mut *harm).await?;
    harm.commit().await?;
    let mut death = crate::gameplay_transport::death_ml_loss_postgres::death(90)?;
    death.public_cause = Some(PublicDeathCause::Player {
        character_id: id(60),
    });
    death.pvp_contributors = [(60, true), (61, false)]
        .into_iter()
        .map(|(attacker, unjustified)| {
            Ok(PvpDeathContributor {
                character_id: CharacterId::from_bytes(id(attacker)).map_err(debug)?,
                kind: PvpContributorKind::Damage,
                unjustified,
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
    let mut fence = super::fixture::fence(1)?;
    fence.character_lease_generation = 2;
    owner
        .settle_source_player_death(fence, death, None, None)
        .await
        .map_err(debug)?;
    Ok(sqlx::query_as(
        "SELECT floor(extract(epoch FROM p.committed_at)*1000)::bigint,r.name
         FROM game_character_unjustified_points p
         JOIN game_character_roots r ON r.character_id=p.victim_character_id
         WHERE p.death_occurrence_id=encode($1,'hex')::uuid",
    )
    .bind(id(90).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn capture_extended_death(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let (at, level): (i64, i64) = sqlx::query_as(
        "SELECT committed_at,level_before FROM game_character_death_receipts WHERE death_occurrence_id=encode($1,'hex')::uuid",
    ).bind(id(90).as_slice()).fetch_one(&h.pool).await?;
    // The summary names the PvP causes and then the top damage dealer not already listed
    // (durability/cyclopedia_character.rs, DEATHS_SQL).
    let summary = format!("Died at Level {level} by Pvpci and Pvpcj");
    let expected = TabView::RecentDeaths(vec![(at, summary)])
        .encode_extended(&TabExtension {
            vocation_id: None,
            deaths: Some(vec![DeathDetails {
                level: u32::try_from(level)?,
                killer: "Pvpci".into(),
                most_damage: "Pvpcj".into(),
                unjustified: true,
            }]),
        })
        .map_err(debug)?;
    let (status, bytes) = exchange(owner, admitted, 4, TAB, &[2, 0, 0, 1]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(bytes, expected);
    eprintln!("P12C_RECENT_DEATH_CAPTURE {bytes:?}");
    Ok(())
}

async fn resume_page(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    at: i64,
) -> TestResult {
    let page = [3, 0, 0, 1];
    stage_kill(h, 41, 60, 90, at, false).await?.commit().await?;
    let unapplied_sequence = admitted.continuity.server_sequence;
    let expected = kill_page(at, KillStatus::Unjustified, "Pvpci")?;
    // The next kill's write is in flight before the page reads committed history.
    let arriving = stage_kill(h, 41, 61, 91, at + 1, false).await?;
    admitted = disconnect_without_reading_page(owner, admitted, &page).await?;
    assert_eq!(admitted.continuity.next_command_id, 2);
    arriving.commit().await?;
    assert_eq!(
        owner.lose_control(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(71)?;
    let mut resumed = owner
        .resume(ResumeAttempt {
            game_session_id: admitted.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?,
            last_applied_server_sequence: unapplied_sequence,
            supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    assert_eq!(resumed.continuity.next_command_id, 2);
    assert!(
        owner
            .cyclopedia_character_command(admitted, 2, TAB, &page)
            .await
            .is_err(),
        "the pre-resume connection generation must be fenced"
    );
    assert_eq!(
        exchange(owner, &mut resumed, 1, TAB, &page).await?,
        (CommandStatus::DuplicateReplay, expected)
    );
    assert_eq!(
        exchange(owner, &mut resumed, 2, TAB, &page).await?,
        (
            CommandStatus::Accepted,
            kill_page(at + 1, KillStatus::Unjustified, "Pvpcj")?
        )
    );
    let ledger: (i64, Option<i64>) =
        sqlx::query_as("SELECT count(*), sum(points_milli) FROM game_character_unjustified_points")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        ledger,
        (2, Some(2000)),
        "reading and replaying history cannot award PvP points"
    );
    Ok(())
}

async fn disconnect_without_reading_page(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    page: &[u8],
) -> TestResult<AdmittedSession> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let command = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: 1,
            command_type: TAB,
            payload: page,
        },
    )?;
    crate::gameplay_transport::tcp_tls::write_frame(&mut client, &command).await?;
    client.shutdown().await?;
    let ended = tokio::time::timeout(
        Duration::from_secs(30),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = ended else {
        return Err(format!("expected disconnect with unread reply, got {ended:?}").into());
    };
    Ok(ended)
}

async fn reference_pages(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    at: i64,
) -> TestResult {
    let formula = crate::spell::mana_training::CompiledTrainingFormula::from_profile(
        include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/build-training.json"
        ),
        "content-1",
    )
    .map_err(debug)?;
    let initial = DurableBuildState::default();
    let knight = convert_vocation(&formula, &initial, "knight").map_err(debug)?;
    let mut skills = knight.skills();
    skills[2] = (43, 1);
    let trained = DurableBuildState::new("knight", (7, 0), skills).map_err(debug)?;
    let mut fence = super::fixture::fence(1)?;
    fence.character_lease_generation = 2;
    // Crystal 201189f8 protocolgame.cpp:4402-4429 (stamina, offline minutes and skills).
    for (tag, cause, before, after, sword, magic, stamina) in [
        (
            80,
            BuildCause::VocationChoice,
            initial,
            knight.clone(),
            10,
            0,
            2520,
        ),
        (81, BuildCause::Training, knight, trained, 43, 7, 2519),
    ] {
        let outcome = h
            .root
            .commit_character_build(
                owner.character,
                owner.holder,
                fence,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(tag)).map_err(debug)?,
                    cause,
                    before,
                    after,
                    pruned_stance: None,
                },
                &formula,
            )
            .await
            .map_err(debug)?;
        let BuildCommitOutcome::Committed(receipt) = outcome else {
            return Err("expected a new build commit".into());
        };
        fence.expected_character_revision = receipt.committed_character_revision;
        if tag == 81 {
            let debit = h
                .root
                .commit_hunting_stamina(
                    owner.character,
                    owner.holder,
                    fence,
                    BuildOccurrence::from_bytes(id(82)).map_err(debug)?,
                    (2520, stamina),
                )
                .await
                .map_err(debug)?;
            assert!(matches!(debit, BuildCommitOutcome::Committed(_)));
        }
        let command = u64::from(tag - 79);
        let (status, stats) = exchange(owner, &mut admitted, command, TAB, &[1, 0, 0, 1]).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(stats.len(), 42);
        assert_eq!(u16::from_le_bytes(stats[13..15].try_into()?), magic);
        assert_eq!(u16::from_le_bytes(stats[19..21].try_into()?), sword);
        assert_eq!(u16::from_le_bytes(stats[29..31].try_into()?), stamina);
        assert_eq!(u16::from_le_bytes(stats[31..33].try_into()?), 720);
    }
    // Crystal 201189f8 player_cyclopedia.cpp:94-134 and game_definitions.hpp:107-111.
    // The Oteryn contract orders equal millisecond timestamps by descending occurrence ID.
    stage_kill(h, 41, 60, 90, at, false).await?.commit().await?;
    stage_kill(h, 41, 61, 91, at, true).await?.commit().await?;
    stage_kill(h, 41, 62, 89, at + 1, false)
        .await?
        .commit()
        .await?;
    let outside = at - 70 * 24 * 60 * 60 * 1000;
    stage_kill(h, 41, 61, 92, outside, false)
        .await?
        .commit()
        .await?;
    for (offset, expected) in [
        kill_page(at + 1, KillStatus::Unjustified, "Pvpck")?,
        kill_page(at, KillStatus::GuildWar, "Pvpcj")?,
        kill_page(at, KillStatus::Unjustified, "Pvpci")?,
        vec![3, 0, 0],
    ]
    .into_iter()
    .enumerate()
    {
        let offset = u8::try_from(offset)?;
        let (status, bytes) = exchange(
            owner,
            &mut admitted,
            u64::from(offset) + 3,
            TAB,
            &[3, offset, 0, 1],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(bytes, expected);
        eprintln!("P12C_PVP_PAGE_CAPTURE {offset} {bytes:?}");
    }
    Ok(())
}

async fn grant_consent(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_vip_consents(account_id,world_id,inviter_character_id,character_id,consent,invite_expires_at) SELECT account_id,world_id,character_id,encode($2,'hex')::uuid,2,now()+interval '1 day' FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).bind(id(60).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn stage_kill(
    h: &Harness,
    killer: u8,
    victim: u8,
    occurrence: u8,
    at: i64,
    war: bool,
) -> TestResult<sqlx::Transaction<'static, sqlx::Postgres>> {
    // Seed the history owners at exact millisecond boundaries so SQL tie-breaking is observable.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_unjustified_points
         (character_id,death_occurrence_id,victim_character_id,points_milli,committed_at)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1000,
                timestamptz 'epoch' + $4::bigint * interval '1 millisecond')",
    )
    .bind(id(killer).as_slice())
    .bind(id(occurrence).as_slice())
    .bind(id(victim).as_slice())
    .bind(at)
    .execute(&mut *tx)
    .await?;
    if war {
        sqlx::query(
            "INSERT INTO game_guild_war_frags
             (death_occurrence_id,war_id,killer_character_id,victim_character_id,killer_guild,victim_guild,occurred_at)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
                    encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,$7)",
        ).bind(id(occurrence).as_slice()).bind(id(93).as_slice()).bind(id(killer).as_slice())
            .bind(id(victim).as_slice()).bind(id(94).as_slice()).bind(id(95).as_slice())
            .bind(at).execute(&mut *tx).await?;
    }
    Ok(tx)
}

fn kill_page(at: i64, status: KillStatus, victim: &str) -> TestResult<Vec<u8>> {
    TabView::RecentPvpKills(vec![(at, status, format!("Killed {victim}."))])
        .encode()
        .map_err(debug)
}
