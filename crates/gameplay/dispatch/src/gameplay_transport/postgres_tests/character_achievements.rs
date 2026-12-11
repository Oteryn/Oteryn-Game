//! Rich Character achievement metadata through the production command and privacy boundary.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::CharacterId;
use crate::durability::{
    account_achievement::{
        AchievementGrantOutcome, AchievementGrantRequest, AchievementSourceEvent, EarnedAchievement,
    },
    character_progression::CurrentCharacterGameplayFence,
    fresh_admission::FreshAdmissionStore,
};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, OfferedCapability, SelectedCapabilities},
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_protocol_oteryn::{
    CommandStatus,
    cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1 as CAP, COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB as TAB,
        achievements::{AchievementPage, AchievementRequest},
    },
};
#[test]
fn character_achievement_metadata_postgres_real_dispatch_and_privacy() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(ReviewCase::Original).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Character achievements scenario panicked")??;
    Ok(())
}
#[derive(Clone, Copy)]
enum ReviewCase {
    Original,
    Replay,
    Credit,
}

#[path = "character_achievements/character_achievement_review.rs"]
mod review;

fn scenario(case: ReviewCase) -> TestResult {
    use super::cyclopedia_fixtures::support::exchange;
    run(async |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(
            admin,
            "character_achievement_metadata",
            true,
            false,
        )
        .await?;
        eprintln!(
            "POSTGRES_STARTED character_achievement_metadata_postgres_real_dispatch_and_privacy"
        );
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        deps.initialize(&owner).await;
        let current = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(fence);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let query = AchievementRequest {
            page: 0,
            target: None,
        }
        .encode();
        assert!(
            owner
                .cyclopedia_character_wire(admitted, 0, TAB, &query)
                .await
                .is_err()
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &[OfferedCapability {
                id: CAP,
                requires: &[],
            }],
            &[CAP],
        )
        .ok_or("capability")?;
        let record = h
            .root
            .read_current_character(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let gameplay = CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: record.revision,
        };
        let requests = ["here_fishy_fishy", "skin_deep"]
            .into_iter()
            .enumerate()
            .map(|(i, slug)| {
                let key = format!("oteryn:achievement/{slug}");
                AchievementGrantRequest {
                    catalogue: deps.achievements.lookup(&key),
                    achievement_key: key,
                    source: AchievementSourceEvent {
                        kind: "oteryn:character-achievement-test".into(),
                        event_id: vec![i as u8 + 1],
                    },
                }
            })
            .collect();
        let grants = h
            .root
            .commit_test_achievement_grants(&authority, &h.node, gameplay, requests)
            .await
            .map_err(debug)?;
        let mut facts = Vec::new();
        for grant in grants {
            let AchievementGrantOutcome::Granted(grant) = grant else {
                return Err("grant".into());
            };
            facts.push(EarnedAchievement {
                achievement_key: grant.achievement_key,
                earned_at_unix_ms: grant.earned_at_unix_ms,
            });
        }
        let (status, payload) = exchange(&owner, &mut admitted, 1, TAB, &query).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let result = AchievementPage::decode(&payload).map_err(debug)?;
        assert_eq!(result.character, id(41));
        assert_eq!(
            result.page,
            deps.achievements
                .account_achievements_page(&facts, 0)
                .map_err(debug)?
        );
        assert!(
            result.page.rows.iter().all(|row| !row.name.is_empty()
                && !row.description.is_empty()
                && row.earned_at > 0)
        );
        use oteryn_protocol_oteryn::account_achievements::decode_account_achievements_result;
        assert_eq!(
            exchange(&owner, &mut admitted, 2, 6387, &[1]).await?,
            (CommandStatus::Rejected, Vec::new())
        );
        let original = admitted.continuity.selected_capabilities;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[612])
                .ok_or("completion capability")?;
        let (status, completed) = exchange(&owner, &mut admitted, 3, 6387, &[0]).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_account_achievements_result(&completed).map_err(debug)?,
            result.page
        );
        let (status, incomplete) = exchange(&owner, &mut admitted, 4, 6387, &[1]).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let incomplete = decode_account_achievements_result(&incomplete).map_err(debug)?;
        assert_eq!(incomplete.fact_count, 2);
        assert_eq!(incomplete.total_points, result.page.total_points);
        assert!(!incomplete.rows.is_empty());
        assert!(incomplete.rows.iter().all(|row| row.earned_at == 0
            && !row.secret
            && facts.iter().all(|fact| fact.achievement_key != row.key)));
        assert!(incomplete.rows.windows(2).all(|pair| (
            pair[0].grade,
            &pair[0].name,
            &pair[0].key
        ) < (
            pair[1].grade,
            &pair[1].name,
            &pair[1].key
        )));
        admitted.continuity.selected_capabilities = original;
        sqlx::query(
            "INSERT INTO game_character_account_guards(account_id) VALUES(encode($1,'hex')::uuid)",
        )
        .bind(id(61).as_slice())
        .execute(&h.pool)
        .await?;
        sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name) SELECT encode($2,'hex')::uuid,encode($3,'hex')::uuid,world_id,lifecycle,1,profile_revision,ruleset_revision,content_revision,starter_template_revision,'Peer Hero' FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).bind(id(60).as_slice()).bind(id(61).as_slice()).execute(&h.pool).await?;
        let foreign = AchievementRequest {
            page: 0,
            target: Some(id(60)),
        }
        .encode();
        assert!(
            owner
                .cyclopedia_character_wire(admitted, 0, TAB, &foreign)
                .await
                .is_err()
        );
        const FILTER: u32 = 6478;
        const FILTER_CAP: u32 = 738;
        assert_eq!(
            exchange(&owner, &mut admitted, 5, FILTER, &[1, 0]).await?,
            (CommandStatus::Rejected, Vec::new())
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[CAP, FILTER_CAP])
                .ok_or("character achievement filter capability")?;
        let peer_request = |mode, page| {
            let mut request = vec![mode, page];
            request.extend_from_slice(&id(60));
            request
        };
        assert_eq!(
            exchange(&owner, &mut admitted, 6, FILTER, &peer_request(2, 0)).await?,
            (CommandStatus::Rejected, Vec::new())
        );
        assert_eq!(
            exchange(&owner, &mut admitted, 7, FILTER, &[3, 0]).await?,
            (CommandStatus::Rejected, Vec::new())
        );
        sqlx::query("INSERT INTO game_vip_lists(account_id,world_id) SELECT account_id,world_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_vip_entries(account_id,world_id,character_id,entry_no) SELECT account_id,world_id,encode($2,'hex')::uuid,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).bind(id(60).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_vip_consents(account_id,world_id,inviter_character_id,character_id,consent,invite_expires_at) SELECT account_id,world_id,character_id,encode($2,'hex')::uuid,2,now()+interval '1 day' FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).bind(id(60).as_slice()).execute(&h.pool).await?;
        let permitted = owner
            .cyclopedia_character_wire(admitted, 0, TAB, &foreign)
            .await
            .map_err(|_| "permitted profile")?;
        let permitted = AchievementPage::decode(&permitted).map_err(debug)?;
        assert_eq!(permitted.character, id(60));
        assert_eq!(permitted.name, "Peer Hero");
        assert_eq!(permitted.page.fact_count, 0);
        assert!(
            permitted.page.rows.is_empty(),
            "foreign profile must not inherit viewer facts"
        );
        let mut stale = admitted;
        let mut stale_fence = fence;
        stale_fence.character_lease_generation += 1;
        stale.item_fence = Some(stale_fence);
        assert!(
            owner
                .cyclopedia_character_wire(stale, 0, TAB, &foreign)
                .await
                .is_err()
        );
        sqlx::query(
            "UPDATE game_vip_consents SET consent=1 WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(60).as_slice())
        .execute(&h.pool)
        .await?;
        assert!(
            owner
                .cyclopedia_character_wire(admitted, 0, TAB, &foreign)
                .await
                .is_err()
        );
        assert_eq!(
            exchange(&owner, &mut admitted, 8, FILTER, &peer_request(2, 0)).await?,
            (CommandStatus::Rejected, Vec::new())
        );
        let own = h
            .root
            .read_cyclopedia_achievement_facts(
                &authority,
                &h.node,
                fence,
                CharacterId::from_bytes(id(41)).map_err(debug)?,
                false,
            )
            .await
            .map_err(debug)?;
        assert_eq!(own.1.len(), 2);
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_account_achievement_grant_requests")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(count, 2, "read-only pages must never create grant requests");
        sqlx::query(
            "UPDATE game_vip_consents SET consent=2 WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(60).as_slice())
        .execute(&h.pool)
        .await?;
        // The peer and sibling share an account but each earned a different secret.
        sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name) SELECT encode($2,'hex')::uuid,account_id,world_id,lifecycle,1,profile_revision,ruleset_revision,content_revision,starter_template_revision,'Sibling Hero' FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(60).as_slice()).bind(id(62).as_slice()).execute(&h.pool).await?;
        let peer_fact = facts.first().ok_or("own achievement fact")?;
        let seeded = sqlx::query(
            "WITH grants AS (
                INSERT INTO game_account_achievement_grant_requests
                    (source_kind,source_event_id,achievement_key,achievement_revision,account_id,character_id,earned_at)
                SELECT source_kind,source_event_id || decode('01','hex'),achievement_key,achievement_revision,
                    encode($1,'hex')::uuid,
                    CASE WHEN achievement_key=$4 THEN encode($2,'hex')::uuid ELSE encode($3,'hex')::uuid END,
                    earned_at
                FROM game_account_achievement_grant_requests WHERE source_kind='oteryn:character-achievement-test'
                RETURNING account_id,achievement_key,source_kind,source_event_id
            )
            INSERT INTO game_account_achievements(account_id,achievement_key,source_kind,source_event_id)
                SELECT account_id,achievement_key,source_kind,source_event_id FROM grants",
        )
        .bind(id(61).as_slice())
        .bind(id(60).as_slice())
        .bind(id(62).as_slice())
        .bind(&peer_fact.achievement_key)
        .execute(&h.pool)
        .await?;
        assert_eq!(seeded.rows_affected(), 2);
        let peer = AchievementPage {
            page: deps
                .achievements
                .account_achievements_page(std::slice::from_ref(peer_fact), 0)
                .map_err(debug)?,
            ..permitted
        };
        let sibling_secret = result
            .page
            .rows
            .iter()
            .find(|row| row.key != peer_fact.achievement_key && row.secret)
            .ok_or("fixture needs a different secret earned by the sibling")?;
        let mut command_id = 9;
        for (target, expected) in [(id(41), &result), (id(60), &peer)] {
            let mut filtered = Vec::new();
            for mode in 0..=2 {
                let mut rows = Vec::new();
                for page in 0..=u8::MAX {
                    let request = if target == id(41) {
                        vec![mode, page]
                    } else {
                        peer_request(mode, page)
                    };
                    let (status, payload) =
                        exchange(&owner, &mut admitted, command_id, FILTER, &request).await?;
                    command_id += 1;
                    assert_eq!(
                        status,
                        CommandStatus::Accepted,
                        "target {target:?}, mode {mode}"
                    );
                    let reply = AchievementPage::decode(&payload).map_err(debug)?;
                    assert_eq!(reply.character, target);
                    assert_eq!(reply.name, expected.name);
                    assert_eq!(reply.page.page, u32::from(page));
                    assert_eq!(reply.page.fact_count, expected.page.fact_count);
                    assert_eq!(reply.page.total_points, expected.page.total_points);
                    rows.extend(reply.page.rows);
                    if !reply.page.has_more {
                        break;
                    }
                    assert_ne!(page, u8::MAX, "catalogue must fit in the page range");
                }
                filtered.push(rows);
            }
            let [completed, incomplete, all]: [_; 3] = filtered
                .try_into()
                .map_err(|_| "three completion filters")?;
            assert_eq!(completed, expected.page.rows);
            assert!(!incomplete.is_empty());
            assert!(
                incomplete
                    .iter()
                    .all(|row| row.earned_at == 0 && !row.secret)
            );
            assert!(
                completed
                    .iter()
                    .all(|row| incomplete.iter().all(|other| row.key != other.key))
            );
            let mut combined = completed;
            combined.extend(incomplete);
            combined.sort_unstable_by(|left, right| {
                (left.grade, &left.name, &left.key).cmp(&(right.grade, &right.name, &right.key))
            });
            assert_eq!(all, combined);
            if target == peer.character {
                assert!(all.iter().all(|row| row.key != sibling_secret.key));
            }
        }
        let after_filters: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_account_achievement_grant_requests")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(after_filters, count + 2, "filtered pages are read-only");
        eprintln!(
            "POSTGRES_EXECUTED character_achievement_metadata_postgres_real_dispatch_and_privacy"
        );
        match case {
            ReviewCase::Original => {}
            ReviewCase::Replay => review::replay(&h, &owner, &mut admitted, command_id).await?,
            ReviewCase::Credit => review::credit(&h, &owner, &mut admitted, command_id).await?,
        }
        h.pool.close().await;
        Ok(())
    })
}
