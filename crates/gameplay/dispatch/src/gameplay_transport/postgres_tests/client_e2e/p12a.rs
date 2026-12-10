use super::super::fixture::{Harness, debug};
use super::TestResult;
use super::support::{self, ClientSession, client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use client::character_info_panel::{self as wire, CharacterInfoOperation as Op, CharacterTitle};
use oteryn_client_ui::character_info::{self as ui, Panel};

#[test]
fn client_e2e_p12a_title_selection() -> TestResult {
    support::scenario(support::Case::P12a)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("title fence")?;
    let title = CharacterTitle::AdeptArmorer;
    assert!(
        h.root
            .unlock_character_title(owner.character, &h.node, fence, title, 0, None)
            .await
            .map_err(debug)?
    );
    support::with_client(owner, admitted, async |mut session| {
        let mut panel = Panel { selected: true, ..Default::default() };
        for op in [Op::QuerySelf(wire::PageRequest::new(0, 1).ok_or("title page")?), Op::Select(Some(title))] {
            let result = send(&mut session, op).await?;
            assert_eq!(result.status, client::CommandStatus::Accepted);
            assert!(ui::apply_title_reply(&mut panel, op, &result.payload));
        }
        let before = ui::title_rows(&panel);
        assert!(before.iter().any(|row| row.title == title && row.earned && row.selected));

        let unearned = Op::Select(Some(CharacterTitle::AdeptEnhancer));
        let result = send(&mut session, unearned).await?;
        assert_eq!(result.status, client::CommandStatus::Rejected);
        assert!(!ui::apply_title_reply(&mut panel, unearned, &result.payload));
        assert_eq!(ui::title_rows(&panel), before);
        let durable: (Option<i16>, i64) = sqlx::query_as("SELECT title,revision FROM game_character_title_selection WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(durable, (Some(i16::from(title.id())), 1));
        Ok(())
    }).await
}

async fn send(
    session: &mut ClientSession,
    op: Op,
) -> TestResult<client::raw_feature::GatedCommandResult> {
    Ok(client::raw_feature::send(
        session,
        &client::raw_feature::FeatureCommand {
            capability: wire::CAPABILITY_CHARACTER_INFO_V1,
            kind: wire::COMMAND_TYPE_CHARACTER_INFO,
            payload: wire::encode_operation(op),
        },
    )
    .await?)
}
