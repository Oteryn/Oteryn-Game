use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, character_info::offered, connection::FirstEntryOutcome,
    item_fence_of,
};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::character_info::{
    CAPABILITY_CHARACTER_INFO_V1, COMMAND_TYPE_CHARACTER_INFO, CharacterTitle,
};

#[test]
fn invalid_title_id_is_refused_without_overwriting_selection() -> TestResult {
    refused_selection(
        "invalid_title_id_is_refused_without_overwriting_selection",
        u8::MAX,
        None,
    )
}

#[test]
fn unearned_title_is_refused_without_overwriting_selection() -> TestResult {
    refused_selection(
        "unearned_title_is_refused_without_overwriting_selection",
        CharacterTitle::AdeptEnhancer.id(),
        None,
    )
}

#[test]
fn expired_title_is_refused_without_overwriting_selection() -> TestResult {
    refused_selection(
        "expired_title_is_refused_without_overwriting_selection",
        CharacterTitle::ReigningDromeChampion.id(),
        Some(CharacterTitle::ReigningDromeChampion),
    )
}

fn refused_selection(
    name: &'static str,
    requested: u8,
    expired: Option<CharacterTitle>,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                reset();
                let h = Harness::create_with_admission_seed(admin, "p12a_refusal", true, false).await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let deps = Dependencies::new()?;
                deps.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
                let owner = deps.owner(&h, &authority);
                deps.initialize(&owner).await;
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(admitted.game_session_id).await?.0;
                let fence = item_fence_of(current).ok_or("current title fence")?;
                admitted.item_fence = Some(fence);
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(&offered(&[], true), &[CAPABILITY_CHARACTER_INFO_V1])
                        .ok_or("character info capability")?;

                let original = CharacterTitle::AdeptArmorer;
                assert!(h.root.unlock_character_title(&authority, &h.node, fence, original, 0, None)
                    .await.map_err(debug)?);
                if let Some(title) = expired {
                    assert!(h.root.unlock_character_title(&authority, &h.node, fence, title, 0, Some(1))
                        .await.map_err(debug)?);
                }

                let (status, mut expected_reply) =
                    (CommandStatus::Accepted, vec![3]);
                expected_reply.extend_from_slice(&1_u64.to_le_bytes());
                let command = admitted.continuity.next_command_id;
                assert_eq!(
                    exchange(&owner, &mut admitted, command, COMMAND_TYPE_CHARACTER_INFO, &[3, original.id()]).await?,
                    (status, expected_reply)
                );
                let command = admitted.continuity.next_command_id;
                assert_eq!(
                    exchange(&owner, &mut admitted, command, COMMAND_TYPE_CHARACTER_INFO, &[3, requested]).await?,
                    (CommandStatus::Rejected, Vec::new())
                );

                let selected: (Option<i16>, i64) = sqlx::query_as(
                    "SELECT title, revision FROM game_character_title_selection WHERE character_id=encode($1,'hex')::uuid",
                ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(selected, (Some(i16::from(original.id())), 1));

                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "title refusal thread panicked")?
        .map_err(Into::into)
}
