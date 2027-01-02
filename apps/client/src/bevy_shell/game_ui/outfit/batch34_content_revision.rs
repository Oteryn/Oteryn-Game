//! OK in the outfit window sends a change that names the server's content revision.
use super::{
    Action, Kind,
    batch33_familiar::{looks, press},
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_protocol_oteryn::appearance::{
    CAPABILITY_APPEARANCE_V1, COMMAND_TYPE_APPEARANCE_CHANGE, Change, ChangeResult,
    SNAPSHOT_TYPE_APPEARANCE, STATE_DOMAIN_APPEARANCE, Snapshot,
    content_revision::{
        CAPABILITY_APPEARANCE_CONTENT_REVISION_V1, ContentRevision,
        SNAPSHOT_TYPE_APPEARANCE_CONTENT_REVISION_V1, STATE_DOMAIN_APPEARANCE_CONTENT_REVISION,
    },
};
use oteryn_session::test_support::wire::{CommandStatus, DomainSnapshot};

#[test]
fn ok_sends_the_outfit_with_the_revision_of_the_server() -> TestResult {
    scenario(|| {
        let looks = looks(None)?;
        let context = Snapshot::decode(&looks)
            .map_err(|error| format!("{error:?}"))?
            .catalogue
            .context;
        let revision = ContentRevision {
            context,
            content_revision: "content-r7".into(),
        }
        .encode()
        .map_err(|error| format!("{error:?}"))?;
        for size in SIZES {
            let mut live = Live::new(
                size,
                &[
                    6,
                    CAPABILITY_APPEARANCE_V1,
                    CAPABILITY_APPEARANCE_CONTENT_REVISION_V1,
                ],
                &[
                    DomainSnapshot {
                        domain_id: STATE_DOMAIN_APPEARANCE,
                        revision: 1,
                        snapshot_type: SNAPSHOT_TYPE_APPEARANCE,
                        payload: &looks,
                    },
                    DomainSnapshot {
                        domain_id: STATE_DOMAIN_APPEARANCE_CONTENT_REVISION,
                        revision: 1,
                        snapshot_type: SNAPSHOT_TYPE_APPEARANCE_CONTENT_REVISION_V1,
                        payload: &revision,
                    },
                ],
            )?;
            live.client.press_chord("Ctrl+Alt+A")?;
            press(&mut live, "OK")?;
            let (id, payload) = live.request(COMMAND_TYPE_APPEARANCE_CHANGE)?;
            let change = Change::decode(&payload).map_err(|error| format!("{error:?}"))?;
            assert_eq!(change.content_revision, "content-r7");
            assert_eq!(change.context, context);
            assert_eq!(change.expected_root_revision, 4);
            assert_eq!(change.selection.outfit_key, "knight");
            let committed = ChangeResult::Committed(5)
                .encode()
                .map_err(|error| format!("{error:?}"))?;
            live.reply(id, CommandStatus::Accepted, &committed)?;
            // The window closes only after the server took the outfit.
            live.client.wait("the closed outfit window", |app| {
                let world = app.world_mut();
                !world
                    .query::<&Action>()
                    .iter(world)
                    .any(|action| matches!(action.kind, Kind::Ok))
            })?;
        }
        Ok(())
    })
}
