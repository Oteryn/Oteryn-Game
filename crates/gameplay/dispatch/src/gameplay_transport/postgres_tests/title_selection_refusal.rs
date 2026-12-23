use super::cyclopedia_fixtures::support::exchange_frame;
use super::fixture::{Harness, debug};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::connection::{FirstEntryOutcome, fresh_capability_selection};
use oteryn_protocol_oteryn::character_info::{
    CAPABILITY_CHARACTER_INFO_V1, CAPABILITY_TITLE_SELECTION_REFUSAL_V1,
    COMMAND_TYPE_CHARACTER_INFO, CharacterTitle, decode_ineligible_title,
};
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_wire_envelope};

#[test]
fn title_refusal_preserves_empty_legacy_bytes() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "title_refusal", true, false).await?;
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
            prepare_current_session(h).await?;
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
            let owner = deps.owner(h, &authority);
            deps.initialize(&owner).await;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
            let fence = admitted.item_fence.ok_or("current session fence")?;
            let title = CharacterTitle::AdeptEnhancer;
            let request = [3, title.id()];

            let extension_alone =
                fresh_capability_selection(&owner, &[CAPABILITY_TITLE_SELECTION_REFUSAL_V1])
                    .await
                    .ok_or("title refusal prerequisite selection")?;
            assert!(extension_alone.as_slice().is_empty());
            admitted.continuity.selected_capabilities =
                fresh_capability_selection(&owner, &[CAPABILITY_CHARACTER_INFO_V1])
                    .await
                    .ok_or("legacy character info selection")?;
            assert_eq!(
                result_body(
                    &owner,
                    &mut admitted,
                    1,
                    COMMAND_TYPE_CHARACTER_INFO,
                    &request
                )
                .await?,
                [0x08, 1, 0x10, 2, 0x2a, 0]
            );

            admitted.continuity.selected_capabilities = fresh_capability_selection(
                &owner,
                &[
                    CAPABILITY_CHARACTER_INFO_V1,
                    CAPABILITY_TITLE_SELECTION_REFUSAL_V1,
                ],
            )
            .await
            .ok_or("typed title refusal selection")?;
            let body = result_body(
                &owner,
                &mut admitted,
                2,
                COMMAND_TYPE_CHARACTER_INFO,
                &request,
            )
            .await?;
            // The payload is the refusal code (TitleIneligible, 2) and then the title.
            assert_eq!(body, [0x08, 2, 0x10, 2, 0x2a, 2, 2, title.id()]);
            let result = decode_command_result(&body).map_err(debug)?;
            assert_eq!(result.status, CommandStatus::Rejected);
            assert_eq!(decode_ineligible_title(result.payload), Some(title));

            admitted.item_fence = Some(
                crate::durability::item_transfer::CurrentCharacterItemFence {
                    character_lease_generation: fence.character_lease_generation + 1,
                    ..fence
                },
            );
            assert_eq!(
                result_body(
                    &owner,
                    &mut admitted,
                    3,
                    COMMAND_TYPE_CHARACTER_INFO,
                    &request
                )
                .await?,
                [0x08, 3, 0x10, 2, 0x2a, 0]
            );
            Ok(())
        })
        .await
    })
}

async fn result_body(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    command: u64,
    kind: u32,
    payload: &[u8],
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let frame = exchange_frame(owner, admitted, command, kind, payload).await?;
    Ok(decode_wire_envelope(&frame)
        .map_err(debug)?
        .payload()
        .to_vec())
}
