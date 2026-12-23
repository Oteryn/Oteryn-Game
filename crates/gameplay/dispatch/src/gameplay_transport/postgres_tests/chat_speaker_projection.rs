use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::item_fence_of;

#[test]
fn chat_speaker_projection_matches_durable_name_level_and_mute_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("chat-speaker-projection", || {
        run(async |admin| {
            reset();
            let h =
                Harness::create_with_admission_seed(admin, "chat_speaker_projection", true, false)
                    .await?;
            let _source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let deps = Dependencies::new()?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let owner = deps.owner(&h, &authority);
            let session = deps.admitted.game_session_id;
            let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
            let fence = item_fence_of(current).ok_or("current item fence")?;
            let mut missing = [0xff; 16];
            missing[6] = 0x7f;
            missing[8] = 0xbf;
            let missing = GameSessionId::decode(&missing).map_err(debug)?;
            assert_ne!(missing, session);
            assert!(h.root.observe_session_chat_speaker(&authority, missing)
                .await.map_err(debug)?.is_none());

            let initial = h.root.observe_session_chat_speaker(&authority, session)
                .await.map_err(debug)?.ok_or("initial speaker")?;
            assert_eq!(initial.character, fence.character_id);
            let (name, sex): (String, Option<i16>) = sqlx::query_as(
                "SELECT name, sex FROM game_character_roots \
                  WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1",
            )
            .bind(initial.character.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            let level: Option<i64> = sqlx::query_scalar(
                "SELECT level FROM game_character_progression_state \
                  WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(initial.character.as_bytes().as_slice())
            .fetch_optional(&h.pool)
            .await?;
            assert_eq!(initial.name.as_str(), name.as_str());
            assert_eq!(initial.level, u32::try_from(level.unwrap_or(1))?);
            assert_eq!(initial.sex.map(|value| match value {
                crate::domain::appearance::Sex::Female => 1,
                crate::domain::appearance::Sex::Male => 2,
            }), sex);
            assert!(initial.spam_mute.0 > 0);
            assert!(initial.spam_mute.1.is_empty());
            assert_eq!(initial.spam_mute.2, None);
            let now = initial.spam_mute.0;
            let offences = vec![now - 3_600_000_000];
            for (until, active) in [(now - 1_800_000_000, false), (now + 1_800_000_000, true)] {
                let saved = h.root.chat_spam_mute(
                    &authority, owner.holder, fence, Some((until, offences.clone())),
                ).await?.ok_or("fenced mute update")?;
                let read = h.root.observe_session_chat_speaker(&authority, session)
                    .await.map_err(debug)?.ok_or("speaker with mute")?;
                assert_eq!(read.character, initial.character);
                assert_eq!(read.name.as_str(), initial.name.as_str());
                assert_eq!(read.level, initial.level);
                assert_eq!((read.spam_mute.1, read.spam_mute.2), (saved.1, saved.2));
                assert_eq!(read.spam_mute.2, Some(until));
                assert_eq!(read.spam_mute.0 < until, active);
            }
            Ok(())
        })
    })
}
