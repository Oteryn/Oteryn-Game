use super::cyclopedia_fixtures::support::exchange;
use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::CharacterId;
use crate::durability::account_achievement::{
    SNOWBUNNY_KEY, SNOWBUNNY_TOTAL, add_snowbunny_progress,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_protocol_oteryn::{
    CommandStatus,
    cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        achievements::{
            AchievementPage, CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER, Completion, FilteredRequest,
        },
    },
};
use sqlx::types::Uuid;

#[test]
fn cyclopedia_completed_achievements_include_each_earning_sibling() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "achievement_sibling_grants", true, false)
                .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let first = Uuid::from_bytes(id(41));
        let sibling = Uuid::from_bytes(id(60));
        sqlx::query(
            "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,
                character_revision,profile_revision,ruleset_revision,content_revision,
                starter_template_revision,name)
             SELECT $2,account_id,world_id,lifecycle,1,profile_revision,ruleset_revision,
                content_revision,starter_template_revision,'Snow Sibling'
             FROM game_character_roots WHERE character_id=$1",
        )
        .bind(first)
        .bind(sibling)
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_vip_lists(account_id,world_id)
             SELECT account_id,world_id FROM game_character_roots WHERE character_id=$1",
        )
        .bind(first)
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_vip_entries(account_id,world_id,character_id,entry_no)
             SELECT account_id,world_id,$2,1 FROM game_character_roots WHERE character_id=$1",
        )
        .bind(first)
        .bind(sibling)
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_vip_consents(account_id,world_id,inviter_character_id,character_id,consent,invite_expires_at)
             SELECT account_id,world_id,character_id,$2,2,now()+interval '1 day'
             FROM game_character_roots WHERE character_id=$1",
        ).bind(first).bind(sibling).execute(&h.pool).await?;

        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        // The admission seed commits lease generation 2; prove the session's current fence.
        admitted.item_fence = Some(current_fence(&owner, admitted.game_session_id).await?.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
            ],
        )
        .ok_or("character achievement capability")?;
        let command = COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER;
        let request = |target| {
            FilteredRequest {
                completion: Completion::Completed,
                page: 0,
                target,
            }
            .encode()
        };
        let sibling_request = request(Some(*sibling.as_bytes()));
        let total = i64::from(SNOWBUNNY_TOTAL);
        let mut next = 1;
        for (character, event, finishing_event, target) in [
            (first, id(91), id(93), None),
            (sibling, id(92), id(94), Some(*sibling.as_bytes())),
        ] {
            let mut tx = h.pool.begin().await?;
            sqlx::query(
                "SELECT character_id FROM game_character_roots WHERE character_id=$1 FOR UPDATE",
            )
            .bind(character)
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO game_character_achievement_progress(character_id,achievement_key,progress) VALUES($1,$2,$3)",
            ).bind(character).bind(SNOWBUNNY_KEY).bind(total - 2).execute(&mut *tx).await?;
            let character_id = CharacterId::from_bytes(*character.as_bytes()).map_err(debug)?;
            add_snowbunny_progress(&mut tx, character_id, &event).await?;
            add_snowbunny_progress(&mut tx, character_id, &event).await?;
            let after_replay: i64 = sqlx::query_scalar(
                "SELECT progress FROM game_character_achievement_progress
                 WHERE character_id=$1 AND achievement_key=$2",
            )
            .bind(character)
            .bind(SNOWBUNNY_KEY)
            .fetch_one(&mut *tx)
            .await?;
            assert_eq!(
                after_replay,
                total - 1,
                "a repeated footprint cannot complete Snowbunny"
            );
            add_snowbunny_progress(&mut tx, character_id, &finishing_event).await?;
            tx.commit().await?;

            let payload = request(target);
            let (status, bytes) = exchange(&owner, &mut admitted, next, command, &payload).await?;
            assert_eq!(status, CommandStatus::Accepted);
            let page = AchievementPage::decode(&bytes).map_err(debug)?;
            assert_eq!(page.character, *character.as_bytes());
            assert_eq!(
                page.page
                    .rows
                    .iter()
                    .map(|row| row.key.as_str())
                    .collect::<Vec<_>>(),
                [SNOWBUNNY_KEY]
            );
            assert_eq!(page.page.fact_count, 1);
            assert_eq!(
                exchange(&owner, &mut admitted, next, command, &payload).await?,
                (CommandStatus::DuplicateReplay, bytes),
            );
            next += 1;
            if character == first {
                let (status, bytes) =
                    exchange(&owner, &mut admitted, next, command, &sibling_request).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let page = AchievementPage::decode(&bytes).map_err(debug)?;
                assert_eq!(page.character, *sibling.as_bytes());
                assert_eq!(page.page.fact_count, 0);
                assert_eq!(page.page.rows.len(), 0);
                next += 1;
            }
        }
        let grants: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
            "SELECT character_id,source_event_id FROM game_account_achievement_grant_requests
             WHERE achievement_key=$1 ORDER BY source_event_id",
        )
        .bind(SNOWBUNNY_KEY)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            grants,
            [(first, id(93).to_vec()), (sibling, id(94).to_vec())]
        );
        let account_grants: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT source_event_id FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(SNOWBUNNY_KEY)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(account_grants, [id(93).to_vec()]);
        let totals: Vec<i64> = sqlx::query_scalar(
            "SELECT progress FROM game_character_achievement_progress WHERE achievement_key=$1 ORDER BY character_id",
        ).bind(SNOWBUNNY_KEY).fetch_all(&h.pool).await?;
        assert_eq!(totals, [total, total]);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
