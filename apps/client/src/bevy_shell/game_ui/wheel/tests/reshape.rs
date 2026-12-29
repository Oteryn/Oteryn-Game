use super::*;

/// The refresh behind Reshape modifier changes nothing yet; its hint must outlive the reply, and
/// the review of that one click opens after it.
#[test]
fn crv10_reshape_refresh_hint_survives_the_refresh_reply() -> TestResult {
    use oteryn_client_ui::wheel_allocation::{CommandStatus, Intent, WheelResponse};
    const HINT: &str = "Refreshing reshape requirements. The review opens after the refresh.";
    for (status, kept) in [
        (CommandStatus::Accepted, true),
        (CommandStatus::Rejected, false),
    ] {
        let mut p = model();
        p.atelier_v2 = true;
        p.confirmed_atelier
            .as_mut()
            .ok_or("atelier")?
            .gems
            .push(atelier::GemView {
                id: [17; 16],
                quality: 2,
                domain: 0,
                locked: false,
                vessel: false,
                modifiers: vec![31, 0, 5],
            });
        p.gem = Some([17; 16]);
        p.modifier = Some((0, 31));
        let (app, mut commands, outbox) = fixture(p)?;
        while commands.try_recv().is_ok() {}
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .wheel_request(Intent::Reshape);
        let PlayCommand::Wheel(refresh) = commands.try_recv()? else {
            return Err("reshape refresh".into());
        };
        assert_eq!(panel(&app)?.feedback, Some(HINT));
        let reply = wheel::encode_wheel_reply(&wheel::WheelAllocationReply {
            refused: false,
            revision: 2,
            points: [0; 36],
            vessels: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        let live = atelier::v2::encode_reply(&atelier::v2::AtelierReply {
            refused: false,
            revision: 3,
            wheel_revision: 2,
            in_temple: true,
            premium: true,
            gems: vec![atelier::v2::GemView {
                id: [17; 16],
                quality: 2,
                locked: false,
                slot: None,
                modifiers: vec![31, 0, 5],
            }],
            grades: vec![],
            quality_quotes: vec![],
            grade_quotes: vec![],
            vessels: vec![],
            vessel_nodes: vec![3],
            vessel_node_bonus: 2,
            resistance_capped: false,
        })
        .map_err(|error| format!("{error:?}"))?;
        outbox.bevy_wheel_result(&WheelResponse {
            kind: refresh.kind,
            status,
            payload: reply.clone(),
            wheel: Some(reply),
            atelier: Some(Ok(live)),
            gift_activation: None,
            resources: None,
        });
        let feedback = panel(&app)?.feedback;
        assert_eq!(feedback == Some(HINT), kept, "{status:?}: {feedback:?}");
        if !kept {
            assert_eq!(feedback, Some("The server refused the request"));
        }
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        // The Atelier window asks this in every frame.
        assert!(link.gem_control_bound(&link.wheel_panel(), None));
        let after = link.wheel_panel();
        let review = after.gems.review.map(|review| review.text);
        assert_eq!(
            review.is_some_and(|text| text.starts_with("Reshape mod 1 of the selected gem?")),
            kept
        );
        assert_eq!(after.feedback, feedback.filter(|_| !kept));
        assert!(commands.try_recv().is_err(), "nothing is paid for yet");
    }
    Ok(())
}
