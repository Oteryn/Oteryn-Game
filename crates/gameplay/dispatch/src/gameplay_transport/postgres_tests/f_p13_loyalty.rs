use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::{NativeGameplayInput, test_support::try_activate_input};
use crate::foundation::{AuthenticatedTransportRefV1, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::write_frame;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use oteryn_protocol_oteryn::loyalty_skills::{
    CAPABILITY_LOYALTY_SKILLS_V1, COMMAND_TYPE_LOYALTY_SKILLS_QUERY as QUERY, LoyaltySkills,
};
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, encode_client_command};

const OFFER: &[OfferedCapability] = &[OfferedCapability {
    id: CAPABILITY_LOYALTY_SKILLS_V1,
    requires: &[],
}];

#[derive(Clone, Copy)]
enum Case {
    MissingFormula,
    MismatchedDigest,
    LostReply,
    Parity,
}

#[test]
fn loyalty_query_refuses_published_content_without_training_formula() -> TestResult {
    postgres_case(
        "loyalty_query_refuses_published_content_without_training_formula",
        Case::MissingFormula,
    )
}

#[test]
fn loyalty_query_refuses_mismatched_postgres_content_digest() -> TestResult {
    postgres_case(
        "loyalty_query_refuses_mismatched_postgres_content_digest",
        Case::MismatchedDigest,
    )
}

#[test]
fn loyalty_query_after_lost_reply_replays_old_projection_and_reads_fresh_points() -> TestResult {
    postgres_case(
        "loyalty_query_after_lost_reply_replays_old_projection_and_reads_fresh_points",
        Case::LostReply,
    )
}

#[test]
fn loyalty_query_preserves_vocation_vectors_and_exact_progress_rollovers() -> TestResult {
    postgres_case(
        "loyalty_query_preserves_vocation_vectors_and_exact_progress_rollovers",
        Case::Parity,
    )
}

fn postgres_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "P13 PostgreSQL scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        reset();
        let h = if matches!(case, Case::LostReply) {
            Harness::create_appearance(admin, "f_p13_loyalty_resume").await?
        } else {
            Harness::create_with_admission_seed(admin, "f_p13_loyalty", true, false).await?
        };
        let recovery = if matches!(case, Case::LostReply) {
            let recovery = RecoverySource::start(&h).await?;
            prepare_owned_session(&h).await?;
            Some(recovery)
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
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let mut input = NativeGameplayInput::from_manifest(&path).map_err(debug)?;
        input.source_world = None;
        if matches!(case, Case::MissingFormula) {
            // Publish a valid pre-training native envelope. Later sections
            // depend on training and cannot appear in this generation.
            input.build_training = None;
            input.familiar_config = None;
            input.familiar_defenses = None;
            input.wheel_profile = None;
            input.progression = None;
            input.item_keys = None;
            input.loot_tables = None;
            input.cosmetics = NativeGameplayInput::unavailable_cosmetics();
        }
        let (controller, pin) = try_activate_input(world, &input).map_err(debug)?;
        let active = controller.active().ok_or("published generation")?;
        let room = pin.qualified_room().clone();
        let frame_digest = pin.frame_binding().digest();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
            owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
                &[],
                crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id),
                1,
                "policy-1",
                OFFER,
            )
            .map_err(debug)?;
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(
            owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|_| "current fence")?
                .ok_or("current session")?
                .item_fence(),
        );
        // A peer with an already negotiated capability still has to pass the read's gates.
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(OFFER, &[CAPABILITY_LOYALTY_SKILLS_V1])
                .ok_or("loyalty capability")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .command_selected(QUERY)
        );

        let mut server_digest = active.identity().server_artifact_digest();
        if matches!(case, Case::MismatchedDigest) {
            server_digest[0] ^= 1;
        }
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(server_digest.as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(frame_digest.as_slice()).execute(&h.pool).await?;

        seed_build(&h, "druid", 1600).await?;
        set_points(&h, 360).await?;
        match case {
            Case::MissingFormula | Case::MismatchedDigest => {
                assert_eq!(
                    owner.loyalty_skills_available(),
                    matches!(case, Case::MismatchedDigest)
                );
                let before = snapshot(&h).await?;
                assert_eq!(
                    exchange(&owner, &mut admitted, 1, QUERY, &[]).await?,
                    (CommandStatus::Rejected, Vec::new()),
                );
                assert_eq!(snapshot(&h).await?, before);
            }
            Case::LostReply => lost_reply(&h, &owner, admitted).await?,
            Case::Parity => parity(&h, &owner, admitted).await?,
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

pub(super) async fn seed_build(h: &Harness, vocation: &str, mana: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,
         fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,
         distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,
         committed_character_revision,last_build_occurrence_id)
         VALUES(encode($1,'hex')::uuid,$2,1,$3,11,45,11,45,11,45,11,45,11,27,11,95,11,19,
         2,encode($4,'hex')::uuid)
         ON CONFLICT(character_id) DO UPDATE SET vocation=EXCLUDED.vocation,magic_level=1,
         mana_spent=EXCLUDED.mana_spent,fist_level=11,fist_tries=45,club_level=11,club_tries=45,
         sword_level=11,sword_tries=45,axe_level=11,axe_tries=45,distance_level=11,distance_tries=27,
         shielding_level=11,shielding_tries=95,fishing_level=11,fishing_tries=19",
    )
    .bind(id(41).as_slice()).bind(vocation).bind(mana).bind(id(30).as_slice())
    .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn set_points(h: &Harness, points: i64) -> TestResult {
    sqlx::query(
        "INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision)
         SELECT account_id,$2,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
         ON CONFLICT(account_id) DO UPDATE SET loyalty_points=EXCLUDED.loyalty_points,
         platform_revision=game_account_loyalty_projections.platform_revision+1",
    )
    .bind(id(41).as_slice())
    .bind(points)
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn snapshot(h: &Harness) -> TestResult<(serde_json::Value, String, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT to_jsonb(b),r.character_revision::text,l.loyalty_points,l.platform_revision
         FROM game_character_roots r JOIN game_character_build_state b USING(character_id)
         JOIN game_account_loyalty_projections l USING(account_id)
         WHERE r.character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn lost_reply(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use tokio::io::AsyncWriteExt;

    let before = snapshot(h).await?;
    let mut expected_session = admitted;
    let expected = exchange(owner, &mut expected_session, 1, QUERY, &[]).await?;
    assert_eq!(expected.0, CommandStatus::Accepted);

    // Half-close input and leave the result buffered. The old client drops the
    // transport without consuming or acknowledging command 2.
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let wire = encode_client_command(
        expected_session.continuity.connection_generation,
        &ClientCommandValue {
            command_id: 2,
            command_type: QUERY,
            payload: &[],
        },
    )
    .map_err(debug)?;
    write_frame(&mut client, &wire).await?;
    client.shutdown().await?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) =
        serve_admitted(&mut server, expected_session, owner, IDLE_LIVENESS).await
    else {
        return Err("old transport did not finish after dispatch".into());
    };
    assert_eq!(ended.continuity.next_command_id, 3);
    drop(client);
    drop(server);

    assert_eq!(
        owner
            .lose_control(ended, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    set_points(h, 7000).await?;
    let token = RecoverySource::token(71)?;
    let mut resumed = owner
        .resume(ResumeAttempt {
            game_session_id: ended.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?,
            last_applied_server_sequence: expected_session.continuity.server_sequence,
            supported_capabilities: ended.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    assert_eq!(resumed.game_session_id, ended.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        ended.continuity.connection_generation + 1
    );
    assert_eq!(resumed.continuity.next_command_id, 3);
    assert!(owner.loyalty_skills_page(ended, 3).await.is_none());
    assert_eq!(
        exchange(owner, &mut resumed, 2, QUERY, &[]).await?,
        (CommandStatus::DuplicateReplay, expected.1)
    );
    let (status, bytes) = exchange(owner, &mut resumed, 3, QUERY, &[]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let page = LoyaltySkills::decode(&bytes).ok_or("fresh projection")?;
    assert_eq!(
        (page.points, page.bonus_percent, page.title.as_deref()),
        (7000, 50, Some("Enlightened of Tibia"))
    );
    assert_eq!(snapshot(h).await?, (before.0, before.1, 7000, before.3 + 1));
    Ok(())
}

async fn parity(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    // Crystal 201189f8 data/libs/functions/player.lua:819-844,857-865 (titles).
    // https://tibia.fandom.com/wiki/Loyalty_System (5% per 360 points, cumulative skill points).
    // https://tibia.fandom.com/wiki/Formulae (vocation-specific training).
    // Druid magic: floor(3199 * 1.05) = 3358 < 3360, while 3200 * 1.05 = 3360.
    // Knight magic: floor(4266 * 1.5) = 6399 < 6400, while floor(4267 * 1.5) = 6400.
    let vectors = [
        (
            "druid",
            359,
            1600,
            0,
            "Steward of Tibia",
            [1, 11, 11, 11, 11, 11, 11, 11],
        ),
        (
            "druid",
            360,
            1599,
            5,
            "Steward of Tibia",
            [1, 11, 11, 11, 11, 11, 11, 11],
        ),
        (
            "druid",
            360,
            1600,
            5,
            "Steward of Tibia",
            [2, 11, 11, 11, 11, 11, 11, 11],
        ),
        (
            "knight",
            3600,
            2666,
            50,
            "Keeper of Tibia",
            [1, 12, 12, 12, 12, 12, 12, 12],
        ),
        (
            "knight",
            3600,
            2667,
            50,
            "Keeper of Tibia",
            [2, 12, 12, 12, 12, 12, 12, 12],
        ),
        (
            "sorcerer",
            720,
            1000,
            10,
            "Warden of Tibia",
            [1, 11, 11, 11, 11, 11, 11, 12],
        ),
        (
            "monk",
            1800,
            1000,
            25,
            "Squire of Tibia",
            [1, 12, 11, 11, 11, 11, 12, 12],
        ),
    ];
    for (vocation, points, mana, bonus, title, levels) in vectors {
        seed_build(h, vocation, mana).await?;
        set_points(h, i64::from(points)).await?;
        let before = snapshot(h).await?;
        let command = admitted.continuity.next_command_id;
        let (status, bytes) = exchange(owner, &mut admitted, command, QUERY, &[]).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let page = LoyaltySkills::decode(&bytes).ok_or("loyalty projection")?;
        assert_eq!(
            (page.points, page.bonus_percent, page.title.as_deref()),
            (points, bonus, Some(title))
        );
        assert_eq!(
            page.skills.map(|skill| skill.base),
            [1, 11, 11, 11, 11, 11, 11, 11]
        );
        assert_eq!(
            page.skills.map(|skill| skill.with_loyalty),
            levels,
            "{vocation}, {points} points, {mana} mana"
        );
        assert_eq!(snapshot(h).await?, before);
    }
    Ok(())
}
