use super::boss_difficulty_fixtures::exchange;
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::guild_intent::GuildReply;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::boss_difficulty::{self as wire, Refusal, Reply, Request};
use oteryn_protocol_oteryn::{CommandStatus, boss_encounter};

const BOSS: &str = "oteryn:boss.phosphorus";

enum RouteCase {
    Malformed,
    OldGeneration,
    NoRoom,
    ReferenceCaps,
}

#[test]
fn f_w21_malformed_start_is_rejected_without_an_instance() -> TestResult {
    check(
        "f_w21_malformed_start_is_rejected_without_an_instance",
        RouteCase::Malformed,
    )
}

#[test]
fn f_w21_stale_connection_fence_cannot_start_or_cancel() -> TestResult {
    check(
        "f_w21_stale_connection_fence_cannot_start_or_cancel",
        RouteCase::OldGeneration,
    )
}

#[test]
fn f_w21_accepted_profile_without_room_refuses_admission() -> TestResult {
    check(
        "f_w21_accepted_profile_without_room_refuses_admission",
        RouteCase::NoRoom,
    )
}

#[test]
fn f_w21_reference_profiles_unlock_one_level_up_to_the_boss_cap() -> TestResult {
    check(
        "f_w21_reference_profiles_unlock_one_level_up_to_the_boss_cap",
        RouteCase::ReferenceCaps,
    )
}

fn check(name: &'static str, case: RouteCase) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "W21 route case panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: RouteCase) -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "w21_routes", true, false).await?;
        prepare_current_session(&h).await?;
        let deps = Dependencies::new()?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        admitted.item_fence = item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
                wire::CAPABILITY_BOSS_DIFFICULTY_V1,
            ],
        )
        .ok_or("difficulty and encounter capabilities must be offered")?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;

        if matches!(case, RouteCase::ReferenceCaps) {
            return reference_caps(&h, &owner, &mut admitted).await;
        }
        seed_catalogue(&h, BOSS).await?;
        let open = wire::encode_request(&Request::OpenWithProgress {
            boss_key: BOSS.into(),
        })
        .map_err(debug)?;
        let id = admitted.continuity.next_command_id;
        let (status, bytes) = exchange(&owner, &mut admitted, id, &open).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let Reply::Window {
            context,
            unlocked_max,
            maximum_difficulty,
            ..
        } = wire::decode_reply(&bytes).map_err(debug)?
        else {
            return Err("expected an accepted Phosphorus difficulty window".into());
        };
        assert_eq!((unlocked_max, maximum_difficulty), (1, 28));

        let mut start = wire::encode_request(&Request::Start {
            context,
            difficulty: 1,
        })
        .map_err(debug)?;
        let id = admitted.continuity.next_command_id;
        let original_session = admitted.game_session_id;
        match case {
            RouteCase::Malformed => {
                start.pop().ok_or("expected encoded Start payload")?;
                assert_eq!(
                    exchange(&owner, &mut admitted, id, &start).await?,
                    (CommandStatus::Rejected, Vec::new())
                );
            }
            RouteCase::OldGeneration => {
                let fence = admitted.item_fence.ok_or("current item fence")?;
                admitted.continuity.connection_generation = fence.connection_generation.get() + 1;
                let cancel = wire::encode_request(&Request::Cancel { context }).map_err(debug)?;
                // Invoke the route owner with a mismatched fence so the
                // connection registry cannot refuse before the command does.
                for (offset, payload) in [start, cancel].iter().enumerate() {
                    let command = id + u64::try_from(offset)?;
                    assert!(matches!(
                        owner.boss_difficulty_wire(admitted, command, payload).await,
                        GuildReply::Rejected
                    ));
                }
            }
            RouteCase::ReferenceCaps => unreachable!(),
            RouteCase::NoRoom => {
                let (status, bytes) = exchange(&owner, &mut admitted, id, &start).await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    wire::decode_reply(&bytes).map_err(debug)?,
                    Reply::Refused {
                        context: Some(context),
                        reason: Refusal::AdmissionRefused,
                    }
                );
                // A duplicate of the inaccessible room attempt must return the
                // same denial without promoting the draft to a new admission.
                assert_eq!(
                    exchange(&owner, &mut admitted, id, &start).await?,
                    (CommandStatus::DuplicateReplay, bytes)
                );
            }
        }
        assert_eq!(admitted.game_session_id, original_session);
        let activities: i64 = sqlx::query_scalar("SELECT count(*) FROM game_boss_room_activities")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(activities, 0);
        let closed: bool = sqlx::query_scalar(
            "SELECT closed FROM game_boss_difficulty_contexts WHERE context_id=encode($1,'hex')::uuid",
        )
        .bind(context.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(!closed);
        Ok(())
    })
}

async fn seed_catalogue(h: &Harness, boss: &str) -> TestResult {
    sqlx::query("INSERT INTO game_boss_room_catalogue(boss_key,content_revision,boss_creature_key,minimum_players,maximum_players,minimum_level,cooldown_seconds,time_limit_seconds,lever_positions,room_template_key,reward_key,enabled) VALUES($1,'fixture-v1','oteryn:creature.fixture',1,1,1,1,900,'[]',$2,'oteryn:reward.fixture',true)")
        .bind(boss).bind(format!("oteryn:room.fixture.{}", boss.trim_start_matches("oteryn:boss.")))
        .execute(&h.pool).await?;
    Ok(())
}

async fn reference_caps(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    // https://tibia.fandom.com/wiki/Boss_Difficulty_System
    // Unlocks are individual and victory-driven. Verified maxima are 25, 15 and 28.
    let fence = admitted.item_fence.ok_or("current character fence")?;
    for (boss, maximum, records) in [
        (
            "oteryn:boss.mimar_haffar",
            25,
            [(1_i16, 2), (24, 25), (25, 25)],
        ),
        ("oteryn:boss.maior_domus", 15, [(5, 6), (14, 15), (15, 15)]),
        (BOSS, 28, [(12, 13), (27, 28), (28, 28)]),
    ] {
        seed_catalogue(h, boss).await?;
        let open = wire::encode_request(&Request::OpenWithProgress {
            boss_key: boss.into(),
        })
        .map_err(debug)?;
        for (highest, unlocked) in records {
            sqlx::query("INSERT INTO game_character_boss_difficulty_records(character_id,boss_key,highest_defeated) VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT(character_id,boss_key) DO UPDATE SET highest_defeated=excluded.highest_defeated")
                .bind(fence.character_id.as_bytes().as_slice()).bind(boss).bind(highest)
                .execute(&h.pool).await?;
            let id = admitted.continuity.next_command_id;
            let (status, bytes) = exchange(owner, admitted, id, &open).await?;
            assert_eq!(status, CommandStatus::Accepted);
            let Reply::Window {
                boss_key,
                personal_highest,
                unlocked_max,
                maximum_difficulty,
                ..
            } = wire::decode_reply(&bytes).map_err(debug)?
            else {
                return Err("expected a reference boss window".into());
            };
            assert_eq!(boss_key, boss);
            assert_eq!(
                (personal_highest, unlocked_max, maximum_difficulty),
                (u16::try_from(highest)?, unlocked, maximum),
                "{boss} after victory at difficulty {highest}"
            );
        }
    }
    Ok(())
}
