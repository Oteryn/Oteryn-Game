use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::animus_mastery::{
    CAPABILITY_ANIMUS_MASTERY_V1, CAPABILITY_ANIMUS_MASTERY_XP_V1,
    COMMAND_TYPE_ANIMUS_MASTERY_QUERY, COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY, encode_page,
    encode_xp_page,
};

#[test]
fn f_w08_xp_query_requires_negotiated_xp_capability() -> TestResult {
    query_refusal("f_w08_xp_query_requires_negotiated_xp_capability", false)
}

#[test]
fn f_w08_xp_query_refuses_failed_postgres_page_read() -> TestResult {
    query_refusal("f_w08_xp_query_refuses_failed_postgres_page_read", true)
}

fn query_refusal(name: &'static str, fail_read: bool) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "w08_query_refusal", true, false)
                .await?;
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
            let fence = owner
                .current_quest_fence(deps.admitted.game_session_id)
                .await
                .map_err(|()| "fence")?
                .ok_or("current session")?;
            let keys = ["oteryn:creature.dragon".to_owned()];
            assert!(
                h.root
                    .complete_animus_mastery(&authority, &h.node, fence, &keys[0])
                    .await
                    .map_err(debug)?
            );

            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(fence.item_fence());
            let offered = crate::gameplay_transport::animus_mastery::offered(
                owner.offered_capabilities(),
                owner.animus_mastery_available(),
            );
            let capabilities = if fail_read {
                &[
                    CAPABILITY_ANIMUS_MASTERY_V1,
                    CAPABILITY_ANIMUS_MASTERY_XP_V1,
                ][..]
            } else {
                &[CAPABILITY_ANIMUS_MASTERY_V1][..]
            };
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offered, capabilities).ok_or("query capabilities")?;
            let page = [0, 0, 0, 2];
            assert_eq!(
                exchange(
                    &owner,
                    &mut admitted,
                    1,
                    COMMAND_TYPE_ANIMUS_MASTERY_QUERY,
                    &page
                )
                .await?,
                (
                    CommandStatus::Accepted,
                    encode_page(1, &keys).ok_or("legacy page")?
                )
            );

            if fail_read {
                sqlx::query("ALTER TABLE game_character_animus_masteries RENAME TO unavailable_animus_masteries")
                    .execute(&h.pool).await?;
            }
            let refused = exchange(
                &owner,
                &mut admitted,
                2,
                COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
                &page,
            )
            .await;
            if fail_read {
                sqlx::query("ALTER TABLE unavailable_animus_masteries RENAME TO game_character_animus_masteries")
                    .execute(&h.pool).await?;
            }
            assert_eq!(refused?, (CommandStatus::Rejected, Vec::new()));
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                &offered,
                &[
                    CAPABILITY_ANIMUS_MASTERY_V1,
                    CAPABILITY_ANIMUS_MASTERY_XP_V1,
                ],
            )
            .ok_or("XP capability")?;
            assert_eq!(
                exchange(
                    &owner,
                    &mut admitted,
                    3,
                    COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
                    &page
                )
                .await?,
                (
                    CommandStatus::Accepted,
                    encode_xp_page(200, 1, &keys).ok_or("XP page")?
                )
            );
            assert_eq!(
                h.root
                    .read_animus_masteries(&authority, fence.character_id)
                    .await
                    .map_err(debug)?,
                keys
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}
