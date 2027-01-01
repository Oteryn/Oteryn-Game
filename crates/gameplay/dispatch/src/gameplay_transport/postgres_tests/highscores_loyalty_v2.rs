//! The composed connection selects the Loyalty rules for both query commands.
use super::cyclopedia_fixtures::support::{exchange, exchange_frame};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::highscore_snapshot::{AchievementPoints, SnapshotCatalogues};
use crate::foundation::WorldId;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use oteryn_protocol_oteryn::highscores::{
    self as wire, CAPABILITY_HIGHSCORES_V1, COMMAND_TYPE_HIGHSCORES_QUERY_V1, HighscoresQuery,
};
use oteryn_protocol_oteryn::highscores_catalogue as catalogue;
use oteryn_protocol_oteryn::highscores_loyalty::{
    CAPABILITY_HIGHSCORES_LOYALTY_V1, CAPABILITY_HIGHSCORES_LOYALTY_V2 as V2, LOYALTY_CATEGORY,
};
use oteryn_protocol_oteryn::{
    CommandStatus, FoundationProtocolError, decode_command_result, decode_wire_envelope,
};

const V2_ONLY: &[u32] = &[CAPABILITY_HIGHSCORES_V1, catalogue::CAPABILITY, V2];
const FIRST_LOYALTY_PAGE: HighscoresQuery = HighscoresQuery {
    category: LOYALTY_CATEGORY,
    page: 1,
    page_count: false,
    details: true,
    world: None,
    vocation: 0,
    snapshot_id: 0,
};
const ROYAL_DRUID: u8 = 70;

struct EmptyAchievements;

impl AchievementPoints for EmptyAchievements {
    fn total_points(
        &self,
        earned: &[crate::durability::account_achievement::EarnedAchievement],
    ) -> Option<u32> {
        earned.is_empty().then_some(0)
    }
}

#[test]
fn loyalty_v2_world_cut_and_capability_precedence_on_both_commands() -> TestResult {
    run_loyalty_case(Case::Wire)
}

#[test]
fn loyalty_v2_foreign_world_omits_own_rank_for_the_same_account() -> TestResult {
    run_loyalty_case(Case::ForeignWorld)
}

#[test]
fn loyalty_v2_withdrawal_removes_representative_from_retained_snapshot() -> TestResult {
    run_loyalty_case(Case::Withdrawal)
}

enum Case {
    Wire,
    ForeignWorld,
    Withdrawal,
}

fn run_loyalty_case(case: Case) -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_async(async move |admin| {
        let label = match case {
            Case::Wire => "loyalty_v2_wire",
            Case::ForeignWorld => "loyalty_v2_foreign",
            Case::Withdrawal => "loyalty_v2_withdraw",
        };
        let h = Harness::create_with_admission_seed(admin, label, true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("admitted fence")?;
        let before = crate::durability::character_build::DurableBuildState::default();
        let after = crate::durability::character_build::DurableBuildState::new(
            "knight",
            (0, 0),
            [(10, 0); 7],
        )
        .map_err(debug)?;
        let formula = crate::spell::mana_training::CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            "content-1",
        )
        .map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                fence,
                crate::durability::character_build::BuildChangeRequest {
                    occurrence: crate::durability::character_build::BuildOccurrence::from_bytes(
                        id(69),
                    )
                    .map_err(debug)?,
                    cause: crate::durability::character_build::BuildCause::VocationChoice,
                    before,
                    after,
                    pruned_stance: None,
                },
                &formula,
            )
            .await
            .map_err(debug)?;
        let foreign = matches!(case, Case::ForeignWorld)
            .then(|| WorldId::decode(&id(72)))
            .transpose()?;
        seed_loyalty_cut(&h, current.commit().character_id().as_bytes(), foreign).await?;
        let catalogues =
            SnapshotCatalogues::activated(std::sync::Arc::new(EmptyAchievements)).map_err(debug)?;
        let published = h
            .root
            .refresh_highscore_schedule(foreign.unwrap_or(admitted.world_id), catalogues, true)
            .await
            .map_err(debug)?;
        assert!(
            published
                .snapshots
                .iter()
                .any(|snapshot| u32::from(snapshot.category) == LOYALTY_CATEGORY)
        );
        eprintln!("SW2-077 published real PostgreSQL loyalty cut");

        match case {
            Case::Wire => check_wire(&owner, admitted).await?,
            Case::ForeignWorld => {
                check_foreign_world(&owner, admitted, foreign.ok_or("foreign World")?).await?
            }
            Case::Withdrawal => check_withdrawal(&h, &owner, admitted).await?,
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn check_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    let query = FIRST_LOYALTY_PAGE;
    let v1 = [
        CAPABILITY_HIGHSCORES_V1,
        CAPABILITY_HIGHSCORES_LOYALTY_V1,
        catalogue::CAPABILITY,
    ];
    let both = [
        CAPABILITY_HIGHSCORES_V1,
        CAPABILITY_HIGHSCORES_LOYALTY_V1,
        catalogue::CAPABILITY,
        V2,
    ];
    let mut id = 1;
    for command in [COMMAND_TYPE_HIGHSCORES_QUERY_V1, catalogue::COMMAND_QUERY] {
        let mut send = async |selected: &[u32], query: HighscoresQuery| {
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, selected)
                    .ok_or("select highscores")?;
            assert_eq!(
                admitted.continuity.selected_capabilities.as_slice(),
                selected
            );
            let mut payload = wire::encode_highscores_query(query).map_err(debug)?;
            if command == catalogue::COMMAND_QUERY {
                payload.insert(0, 0);
            }
            let frame = exchange_frame(owner, &mut admitted, id, command, &payload).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            id += 1;
            Ok::<_, Box<dyn std::error::Error>>((
                reply.status,
                reply.error_code,
                reply.payload.to_vec(),
            ))
        };
        let (status, code, payload) = send(&v1, query).await?;
        assert_eq!((status, code), (CommandStatus::Accepted, 0));
        let old = wire::decode_highscores_result(&payload).map_err(debug)?;
        assert_eq!(
            old.own_row.as_ref().map(|row| row.name.as_str()),
            Some("Fixture Hero")
        );

        let (status, code, payload) = send(&both, query).await?;
        assert_eq!((status, code), (CommandStatus::Accepted, 0));
        let ranked = wire::decode_highscores_result(&payload).map_err(debug)?;
        assert!(
            ranked.own_row.is_none(),
            "the representative falls outside the unfiltered six pages, so the legacy own row must disappear"
        );
        assert_ne!(ranked.snapshot_id, old.snapshot_id);
        assert!(ranked.has_more);

        let (status, code, payload) = send(
            V2_ONLY,
            HighscoresQuery {
                vocation: 4,
                ..query
            },
        )
        .await?;
        assert_eq!((status, code), (CommandStatus::Accepted, 0));
        let druids = wire::decode_highscores_result(&payload).map_err(debug)?;
        assert_eq!(
            druids
                .rows
                .iter()
                .map(|row| (row.rank, row.name.as_str()))
                .collect::<Vec<_>>(),
            [(300, "Royal Druid")],
            "filter includes the cutoff tie and keeps World rank"
        );
        assert_eq!(druids.own_page, Some(1));
        assert_eq!(druids.own_row.as_ref(), druids.rows.first());
        let (status, code, payload) = send(
            &both,
            HighscoresQuery {
                page: 6,
                snapshot_id: ranked.snapshot_id,
                ..query
            },
        )
        .await?;
        assert_eq!((status, code), (CommandStatus::Accepted, 0));
        let last = wire::decode_highscores_result(&payload).map_err(debug)?;
        assert_eq!(last.rows.len(), 50);
        assert_eq!(
            last.rows.last().map(|row| (row.rank, row.name.as_str())),
            Some((300, "Border Knight"))
        );
        assert!(!last.has_more);
        assert!(last.own_row.is_none());

        for (selection, token) in [(&both[..], old.snapshot_id), (&v1[..], ranked.snapshot_id)] {
            let (status, code, payload) = send(
                selection,
                HighscoresQuery {
                    snapshot_id: token,
                    ..query
                },
            )
            .await?;
            assert_eq!(
                (status, code, payload.is_empty()),
                (CommandStatus::Rejected, 1201, true)
            );
        }
        for token in [0, old.snapshot_id, ranked.snapshot_id] {
            let (status, code, payload) = send(
                &[CAPABILITY_HIGHSCORES_V1, catalogue::CAPABILITY],
                HighscoresQuery {
                    snapshot_id: token,
                    ..query
                },
            )
            .await?;
            assert_eq!(
                (status, code, payload.is_empty()),
                (CommandStatus::Rejected, 1200, true)
            );
        }
    }
    Ok(())
}

async fn check_foreign_world(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    foreign: WorldId,
) -> TestResult {
    assert_ne!(admitted.world_id, foreign);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, V2_ONLY)
            .ok_or("select Loyalty V2")?;
    let reply = read_v2_page(
        owner,
        &mut admitted,
        1,
        HighscoresQuery {
            world: Some(foreign),
            vocation: 4,
            ..FIRST_LOYALTY_PAGE
        },
    )
    .await?;
    assert_eq!(reply.world, Some(foreign));
    assert_eq!(reply.rows.len(), 1);
    assert_eq!(reply.rows[0].name, "Royal Druid");
    assert_eq!((reply.own_page, reply.own_row), (None, None));
    Ok(())
}

async fn check_withdrawal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, V2_ONLY)
            .ok_or("select Loyalty V2")?;
    let first = read_v2_page(owner, &mut admitted, 1, FIRST_LOYALTY_PAGE).await?;
    assert!(first.has_more);
    let next = HighscoresQuery {
        page: 2,
        snapshot_id: first.snapshot_id,
        ..FIRST_LOYALTY_PAGE
    };
    let before = read_v2_page(owner, &mut admitted, 2, next).await?;
    let withdrawn = "Rival BZ";
    assert!(before.rows.iter().any(|row| row.name == withdrawn));
    assert_eq!(before.rows.len(), 50);

    // Model a representative who became non-live after the cut. Only the fixture
    // write bypasses lifecycle transitions. The next page read uses the real owner.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_character_roots SET lifecycle=2
         WHERE name=$1 AND world_id=encode($2,'hex')::uuid AND lifecycle=1",
    )
    .bind(withdrawn)
    .bind(admitted.world_id.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;

    let payload = wire::encode_highscores_query(next).map_err(debug)?;
    let frame = exchange_frame(
        owner,
        &mut admitted,
        3,
        COMMAND_TYPE_HIGHSCORES_QUERY_V1,
        &payload,
    )
    .await?;
    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
    let stale = decode_command_result(envelope.payload()).map_err(debug)?;
    assert_eq!(
        (stale.status, stale.error_code, stale.payload.is_empty()),
        (
            CommandStatus::Rejected,
            FoundationProtocolError::SnapshotExpired.code(),
            true,
        )
    );

    let refreshed = read_v2_page(owner, &mut admitted, 4, FIRST_LOYALTY_PAGE).await?;
    assert_ne!(refreshed.snapshot_id, first.snapshot_id);
    let after = read_v2_page(
        owner,
        &mut admitted,
        5,
        HighscoresQuery {
            snapshot_id: refreshed.snapshot_id,
            ..next
        },
    )
    .await?;
    assert_eq!(after.snapshot_id, refreshed.snapshot_id);
    assert_eq!(after.computed_at, first.computed_at);
    assert_eq!(after.page, 2);
    assert_eq!(after.rows.len(), 50);
    let (last, retained) = after.rows.split_last().ok_or("retained page rows")?;
    assert_eq!(
        retained.iter().collect::<Vec<_>>(),
        before
            .rows
            .iter()
            .filter(|row| row.name != withdrawn)
            .collect::<Vec<_>>(),
    );
    assert_eq!(last.name, "Rival DW");
    assert_eq!(last.rank, 1);
    assert!(after.has_more);
    Ok(())
}

async fn read_v2_page(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command_id: u64,
    query: HighscoresQuery,
) -> TestResult<wire::HighscoresResult> {
    let payload = wire::encode_highscores_query(query).map_err(debug)?;
    let (status, reply) = exchange(
        owner,
        admitted,
        command_id,
        COMMAND_TYPE_HIGHSCORES_QUERY_V1,
        &payload,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    wire::decode_highscores_result(&reply).map_err(debug)
}

async fn seed_loyalty_cut(
    h: &Harness,
    template: &[u8; 16],
    foreign: Option<WorldId>,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    // The admitted account has three eligible Characters. The two highest levels
    // tie, with their names in the reverse order of their CharacterIds.
    sqlx::query("CREATE TEMP TABLE loyalty_fixture ON COMMIT DROP AS
        SELECT game_character_uuid_v7() AS account, game_character_uuid_v7() AS id,
               game_character_uuid_v7() AS occurrence, 'Rival ' || chr(65+n/26) || chr(65+n%26) AS name,
               'knight'::text AS vocation, 50::bigint AS level, 100::bigint AS points
        FROM generate_series(0,298) n
        UNION ALL SELECT game_character_uuid_v7(),game_character_uuid_v7(),game_character_uuid_v7(),
                         'Border Knight','knight',50,60
        UNION ALL SELECT game_character_uuid_v7(),game_character_uuid_v7(),game_character_uuid_v7(),
                         'Below Druid','druid',50,10
        UNION ALL SELECT account_id,encode($2,'hex')::uuid,game_character_uuid_v7(),'Royal Druid','druid',60,60
            FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
        UNION ALL SELECT account_id,encode($3,'hex')::uuid,game_character_uuid_v7(),'Adept Knight','knight',60,60
            FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(template.as_slice()).bind(id(ROYAL_DRUID).as_slice()).bind(id(71).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_account_guards SELECT DISTINCT account FROM loyalty_fixture ON CONFLICT DO NOTHING")
        .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision)
                  SELECT DISTINCT account,points,1 FROM loyalty_fixture",
    )
    .execute(&mut *tx)
    .await?;
    // Clone the durable build/progression recipe under the normal deferred guards.
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
        SELECT x.id,x.account,
            CASE WHEN x.id=encode($2,'hex')::uuid THEN coalesce(encode($3,'hex')::uuid,r.world_id) ELSE r.world_id END,
            1,1,r.profile_revision,r.ruleset_revision,r.content_revision,r.starter_template_revision,x.name
        FROM loyalty_fixture x CROSS JOIN game_character_roots r WHERE r.character_id=encode($1,'hex')::uuid")
        .bind(template.as_slice())
        .bind(id(ROYAL_DRUID).as_slice())
        .bind(foreign.as_ref().map(|world| world.as_bytes().as_slice()))
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_progression_state SELECT (jsonb_populate_record(NULL::game_character_progression_state,
        to_jsonb(p)||jsonb_build_object('character_id',x.id,'character_revision',2,'level',x.level))).*
        FROM loyalty_fixture x CROSS JOIN game_character_progression_state p WHERE p.character_id=encode($1,'hex')::uuid")
        .bind(template.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_build_receipts SELECT (jsonb_populate_record(NULL::game_character_build_receipts,
        to_jsonb(b)||jsonb_build_object('character_id',x.id,'build_occurrence_id',x.occurrence,'level_before',x.level,
        'level_after',x.level,'vocation_after',x.vocation,'created_xact_id',pg_current_xact_id()::text))).*
        FROM loyalty_fixture x CROSS JOIN game_character_build_receipts b WHERE b.character_id=encode($1,'hex')::uuid")
        .bind(template.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_build_state SELECT (jsonb_populate_record(NULL::game_character_build_state,
        to_jsonb(b)||jsonb_build_object('character_id',x.id,'last_build_occurrence_id',x.occurrence,'vocation',x.vocation))).*
        FROM loyalty_fixture x CROSS JOIN game_character_build_state b WHERE b.character_id=encode($1,'hex')::uuid")
        .bind(template.as_slice()).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_character_roots SET character_revision=2 WHERE character_id IN(SELECT id FROM loyalty_fixture)")
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
