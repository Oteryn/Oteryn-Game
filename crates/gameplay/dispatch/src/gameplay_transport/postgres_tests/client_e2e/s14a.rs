//! Advertisement acknowledgement drives the client panel; rejected edits preserve the listing.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::raw_feature::{self, FeatureCommand};
use oteryn_client_ui::team_finder_leader::{LeaderListing, Panel, TeamTarget, protocol};

#[test]
fn confirmed_team_advertisement_survives_refused_edit_postgres() -> TestResult {
    support::scenario(Case::S14a)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let listing = LeaderListing {
        min_level: 8,
        max_level: 120,
        vocation_mask: 15,
        slots: 5,
        free_slots: 4,
        party_members_join: true,
        timestamp: 1_700_000_000,
        target: TeamTarget::Hunt { kind: 2, area: 9 },
    };
    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let mut panel = Panel {
                selected: true,
                ..Panel::default()
            };
            let request = protocol::request(&mut panel, Some(listing)).ok_or("advertisement")?;
            let mut command = FeatureCommand {
                capability: request.capability,
                kind: request.command_type,
                payload: request.payload,
            };
            let reply = raw_feature::send(&mut client, &command).await?;
            protocol::apply_result(&mut panel, &reply);
            assert_eq!(panel.confirmed, Some(listing));
            assert_eq!(panel.feedback, "Advertisement confirmed");
            assert!(!panel.pending);

            let edit = LeaderListing {
                max_level: 130,
                ..listing
            };
            let request = protocol::request(&mut panel, Some(edit)).ok_or("advertisement edit")?;
            command.payload = request.payload;
            // Corrupt the encoded free-slot count to exercise server validation and actual feedback.
            let field = command
                .payload
                .iter()
                .position(|byte| *byte == 5 << 3)
                .ok_or("free slots")?;
            command.payload[field + 1] = 6;
            let reply = raw_feature::send(&mut client, &command).await?;
            protocol::apply_result(&mut panel, &reply);
            assert_eq!(panel.feedback, "The server refused the request");
            assert_eq!(panel.confirmed, Some(listing));
            assert!(!panel.pending);
            Ok(())
        },
    )
    .await?;
    let rows: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT max_level::int,free_slots::int FROM game_team_finder_leader_listings",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(rows, [(120, 4)]);
    Ok(())
}
