use super::{
    lane01_marks_tests::{Error, scenario, tick},
    run_session,
};
use crate::{
    input::StepDir,
    play::{PlayView, play_channel, tests::tests_audit::wire_admission},
};
use oteryn_protocol_oteryn::{self as wire, target_move};
use oteryn_renderer::TileCoord;
use oteryn_session::{CommandStatus, read_frame, write_frame};
use std::time::Duration;

#[test]
fn target_walk_does_not_demand_personal_map_marks() -> Result<(), Error> {
    use super::lane01_marks_tests::marks_session;
    scenario(async {
        let (link, mut peer, task, mut view) = marks_session(&[3, 4, 6, 18, 64, 451]).await?;
        assert!(link.target_walk_state().selected);
        view.walk_to(TileCoord::new(108, 200));
        tick(&mut view, &link)?;
        let frame = read_frame(&mut peer).await?;
        let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            request.command_type,
            target_move::COMMAND_TYPE_TARGET_MOVE_INTENT
        );
        assert!(
            matches!(target_move::decode_target_move_intent(request.payload),
            Ok(target_move::TargetMoveIntent::Walk(position)) if position.x == 108)
        );
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                42,
                request.command_id,
                CommandStatus::Accepted,
                &[8, 1],
            )?,
        )
        .await?;
        for _ in 0..5 {
            tick(&mut view, &link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                .await
                .is_err(),
            "target walk must leave marks at the idle cadence"
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn manual_step_with_marks_unselected_sends_no_marks_read() -> Result<(), Error> {
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[3, 4, 6, 18], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        let mut view = PlayView::new(TileCoord::new(101, 200), 7, &[])?;
        write_frame(&mut peer, &wire::encode_liveness_probe(1, 1)?).await?;
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .liveness_ack(1)?
                .probe_id,
            1
        );
        view.arrow(StepDir::North);
        tick(&mut view, &link)?;
        let frame = read_frame(&mut peer).await?;
        let step = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(step.command_type, 1);
        let body =
            wire::world_spatial::encode_step_result(wire::world_spatial::StepDisposition::Blocked);
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 41, step.command_id, CommandStatus::Accepted, &body)?,
        )
        .await?;
        assert!(
            tokio::time::timeout(Duration::from_secs(6), read_frame(&mut peer))
                .await
                .is_err(),
            "unselected marks must stay off even past the idle deadline"
        );
        tick(&mut view, &link)?;
        assert!(
            crate::play::feature_local_minimap::state::lock(&view.minimap)
                .quest_marks
                .0
                .is_empty()
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn replacement_scope_clears_source_marks_before_the_destination_read() -> Result<(), Error> {
    use super::lane01_activity_tests::write_activity_handoff;
    use oteryn_client_ui::personal_map_marks::{PersonalMapMark, PersonalMapMarks};
    scenario(async {
        let caps = [3, 4, 6, 18, 117, 451];
        let (link, mut peer, task) = PlayLink::fixture_start_wire(&caps).await?;
        let earliest_destination_read = tokio::time::Instant::now() + Duration::from_millis(999);
        let frame = read_frame(&mut peer).await?;
        let first = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(first.command_type, 741);
        let source_marks = PersonalMapMarks(vec![PersonalMapMark {
            key: "source".into(),
            x: 101,
            y: 200,
            floor: 7,
            text: "Source".into(),
        }]);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                41,
                first.command_id,
                CommandStatus::Accepted,
                &source_marks.encode().ok_or("source marks")?,
            )?,
        )
        .await?;
        let mut view = PlayView::new(TileCoord::new(101, 200), 7, &[])?;
        while crate::play::feature_local_minimap::state::lock(&view.minimap).quest_marks
            != source_marks
        {
            tick(&mut view, &link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        view.arrow(StepDir::North);
        tick(&mut view, &link)?;
        let frame = read_frame(&mut peer).await?;
        let step = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(step.command_type, 1);
        let body =
            wire::world_spatial::encode_step_result(wire::world_spatial::StepDisposition::Blocked);
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 42, step.command_id, CommandStatus::Accepted, &body)?,
        )
        .await?;
        while view.step_receipt().is_none() {
            tick(&mut view, &link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        write_activity_handoff(&mut peer, &caps, false, Some(1), 43).await?;
        while view.own() != TileCoord::new(102, 200) {
            tick(&mut view, &link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            crate::play::feature_local_minimap::state::lock(&view.minimap)
                .quest_marks
                .0
                .is_empty()
        );
        assert!(
            tokio::time::timeout_at(earliest_destination_read, read_frame(&mut peer))
                .await
                .is_err(),
            "the destination read must respect the source read's minimum spacing"
        );
        let frame = tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
            .await
            .map_err(|_| "the first destination marks read did not arm after the handoff")??;
        let destination = wire::decode_wire_envelope(&frame)?.client_command(2)?;
        assert_eq!((destination.command_type, destination.command_id), (741, 1));
        let destination_marks = PersonalMapMarks(vec![PersonalMapMark {
            key: "destination".into(),
            x: 102,
            y: 200,
            floor: 7,
            text: "Destination".into(),
        }]);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                2,
                2,
                destination.command_id,
                CommandStatus::Accepted,
                &destination_marks.encode().ok_or("destination marks")?,
            )?,
        )
        .await?;
        while crate::play::feature_local_minimap::state::lock(&view.minimap).quest_marks
            != destination_marks
        {
            tick(&mut view, &link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                .await
                .is_err()
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

#[cfg(bevy_shell)]
use crate::play::PlayLink;
