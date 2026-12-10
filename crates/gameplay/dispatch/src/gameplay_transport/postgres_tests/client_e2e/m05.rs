use super::super::{autowalk_fixtures, fixture::Harness};
use super::TestResult;
use super::support::{self, ClientSession, client::world_interaction as interaction};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{ActorPosition, StepDirection, StepDisposition, world_map::MapOrigin};

#[test]
fn client_e2e_m05_door_opens_passage() -> TestResult {
    support::scenario(support::Case::M05)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_client(owner, admitted, async |mut session| {
        let start = session.world_spatial().actor_position;
        let blocked = session.step(StepDirection::West).await?;
        assert_eq!(blocked.disposition, StepDisposition::Blocked);
        assert_eq!(session.world_spatial().actor_position, start);
        let door = ActorPosition {
            x: 6,
            y: 0,
            floor: 7,
        };
        let (header, closed, revision) = door_pose(&session, door)?;
        assert_eq!((closed, revision), (1629, 0));

        let target = autowalk_fixtures::object(
            header.bundle_digest,
            autowalk_fixtures::pos(6, 0),
            revision,
        )?;
        let command = interaction::Command {
            target: interaction::Target::Object(target),
            action: interaction::Action::Use,
            selection: Some(interaction::Selection {
                position: door,
                binding: Some((
                    header.content_generation,
                    header.bundle_digest,
                    header.reset_epoch,
                )),
            }),
        };
        assert_eq!(
            interaction::send(&mut session, &command).await?,
            "Use: completed"
        );
        session
            .service_liveness(std::time::Duration::from_millis(50))
            .await?;
        let (_, opened, revision) = door_pose(&session, door)?;
        assert_eq!((opened, revision), (1630, 1));

        assert_eq!(
            session
                .step_retrying(StepDirection::West)
                .await?
                .disposition,
            StepDisposition::Moved
        );
        assert_eq!(session.world_spatial().actor_position, door);
        support::logout_position(h, &mut session, (6, 0, 7)).await
    })
    .await
}

fn door_pose(
    session: &ClientSession,
    position: ActorPosition,
) -> TestResult<(oteryn_session::world_map::MapViewHeader, u16, u64)> {
    let map = session.world_map_snapshot().ok_or("native map view")?;
    let tile = map
        .tiles
        .iter()
        .find(|tile| tile.position == position)
        .ok_or("door tile")?;
    let door = tile.items.get(1).ok_or("door item")?;
    let MapOrigin::BaseOrdinal {
        ordinal: 1,
        object_revision,
    } = door.origin
    else {
        return Err("door lost its stable map ordinal".into());
    };
    Ok((map.header, door.appearance_id, object_revision))
}
