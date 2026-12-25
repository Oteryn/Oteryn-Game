//! Capability 483: the Wheel panel runs on the v2 Atelier reply and Replace Vessel.
use super::*;
use atelier::v2;

fn v2_reply(revision: u64, in_temple: bool, premium: bool) -> v2::AtelierReply {
    v2::AtelierReply {
        refused: false,
        revision,
        wheel_revision: revision,
        in_temple,
        premium,
        gems: vec![v2::GemView {
            id: [17; 16],
            quality: 2,
            locked: false,
            slot: None,
            modifiers: vec![31, 0, 5],
        }],
        grades: vec![],
        quality_quotes: vec![],
        grade_quotes: vec![],
        vessels: (0..12u8)
            .map(|slot| v2::VesselSlotView {
                quality: slot / 4,
                open: true,
                gem: None,
            })
            .collect(),
        vessel_nodes: vec![3],
        vessel_node_bonus: 2,
        resistance_capped: true,
    }
}

fn synced(in_temple: bool, premium: bool) -> Result<WheelPanel, Error> {
    let mut panel = WheelPanel {
        selected: true,
        atelier_v2: true,
        ..WheelPanel::default()
    };
    let (wheel, _) = current(4);
    request(&mut panel, Intent::Refresh, occurrence(1)).ok_or("refresh")?;
    let response = WheelResponse {
        kind: 161,
        status: CommandStatus::Accepted,
        payload: wire(wheel::encode_wheel_reply(&wheel))?,
        wheel: Some(wire(wheel::encode_wheel_reply(&wheel))?),
        atelier: Some(Ok(wire(v2::encode_reply(&v2_reply(
            4, in_temple, premium,
        )))?)),
        gift_activation: None,
        resources: None,
    };
    assert!(apply_result(&mut panel, &response));
    Ok(panel)
}

#[test]
fn a_v2_reply_enables_reshape_only_in_the_temple_with_premium() -> Result<(), Error> {
    for (in_temple, premium, blocked) in [
        (true, true, false),
        (false, true, true),
        (true, false, true),
    ] {
        let mut panel = synced(in_temple, premium)?;
        panel.modifier = Some((0, 31));
        assert_eq!(panel.in_temple, Some(in_temple));
        assert_eq!(panel.premium, Some(premium));
        let gem = panel.selected_gem().ok_or("gem")?;
        assert_eq!(reshape_block(&panel, gem).is_some(), blocked);
        assert_eq!(panel.can_reshape(), !blocked);
    }
    Ok(())
}

#[test]
fn replace_vessel_sends_the_slot_gem_and_wheel_revision_and_checks_the_quality() -> Result<(), Error>
{
    let mut panel = synced(true, true)?;
    // The gem is Greater (quality 2); slots 8-11 are Greater.
    panel.vessel_slot = 0;
    assert!(request(&mut panel, Intent::ReplaceVessel, occurrence(2)).is_none());
    assert!(panel.feedback.is_some());
    panel.vessel_slot = 9;
    let command = request(&mut panel, Intent::ReplaceVessel, occurrence(3)).ok_or("replace")?;
    assert_eq!((command.kind, command.mutation), (6213, true));
    let decoded = wire(v2::decode_replace_vessel(&command.payload))?;
    assert_eq!(
        (
            decoded.occurrence,
            decoded.expected_wheel_revision,
            decoded.slot,
            decoded.gem
        ),
        (occurrence(3), 4, 9, Some([17; 16]))
    );
    Ok(())
}

#[test]
fn v2_commands_use_the_6210_family_and_save_keeps_the_vessels_unsent() -> Result<(), Error> {
    let mut panel = synced(true, true)?;
    let lock = request(&mut panel, Intent::ToggleLock, occurrence(4)).ok_or("lock")?;
    assert_eq!(lock.kind, 6211);
    panel.pending = None;
    panel.retry = None;
    panel.set_points(14, 1);
    let save = request(&mut panel, Intent::Save, occurrence(5)).ok_or("save")?;
    assert_eq!(save.kind, 161);
    assert_eq!(
        wire(wheel::decode_wheel_request(&save.payload))?.vessels,
        None
    );
    Ok(())
}

#[test]
fn the_panel_text_lists_twelve_vessels_the_node_bonus_and_the_resistance_cap() -> Result<(), Error>
{
    let panel = synced(true, true)?;
    let text = panel_text(&panel);
    assert!(text.contains("Gem Vessel 12"));
    assert!(text.contains("+2 Damage / Healing"));
    assert!(text.contains("capped at 30%"));
    Ok(())
}

#[test]
fn without_483_the_four_draft_vessels_and_old_bytes_remain() -> Result<(), Error> {
    let mut panel = panel();
    assert!(!panel.atelier_v2);
    assert_eq!(panel.vessel_slot_count(), 4);
    let command = request(&mut panel, Intent::ToggleLock, occurrence(6)).ok_or("lock")?;
    assert_eq!(command.kind, 309);
    panel.pending = None;
    assert!(request(&mut panel, Intent::ReplaceVessel, occurrence(7)).is_none());
    Ok(())
}

#[test]
fn reshape_intent_encodes_6214_and_applies_the_live_result() -> Result<(), Error> {
    let mut panel = synced(true, true)?;
    panel.modifier = Some((0, 31));
    let command = request(&mut panel, Intent::Reshape, occurrence(8)).ok_or("reshape")?;
    assert_eq!((command.kind, command.mutation), (6214, true));
    let decoded = wire(v2::decode_reshape(&command.payload))?;
    assert_eq!(
        (
            decoded.occurrence,
            decoded.expected_revision,
            decoded.gem,
            decoded.position
        ),
        (occurrence(8), 4, [17; 16], 1)
    );
    let mut live = v2_reply(5, true, true);
    live.gems[0].modifiers[0] = 7;
    let (wheel, _) = current(5);
    assert!(apply_result(
        &mut panel,
        &WheelResponse {
            kind: 6214,
            status: CommandStatus::Accepted,
            payload: wire(v2::encode_reply(&live))?,
            wheel: Some(wire(wheel::encode_wheel_reply(&wheel))?),
            atelier: Some(Ok(wire(v2::encode_reply(&live))?)),
            gift_activation: None,
            resources: None,
        }
    ));
    assert_eq!(panel.selected_gem().ok_or("gem")?.modifiers, [7, 0, 5]);
    assert!(panel.pending.is_none());
    assert!(panel.retry.is_none());
    assert_eq!(panel.feedback, Some("The server confirmed the request"));
    panel.atelier_v2 = false;
    panel.modifier = Some((0, 7));
    assert!(request(&mut panel, Intent::Reshape, occurrence(9)).is_none());
    Ok(())
}

#[test]
fn locked_revealed_gem_cannot_stage_or_confirm_reshape() -> Result<(), Error> {
    let mut panel = synced(true, true)?;
    panel.modifier = Some((0, 31));
    assert!(panel.can_reshape());
    assert!(gems::stage(&mut panel, Intent::Reshape, occurrence(10)));
    assert_eq!(
        gems::confirm(&mut panel).ok_or("unlocked reshape")?.kind,
        6214
    );
    panel.pending = None;
    panel.retry = None;
    panel.confirmed_atelier.as_mut().ok_or("atelier")?.gems[0].locked = true;
    assert!(!gems::stage(&mut panel, Intent::Reshape, occurrence(11)));
    assert!(!panel.can_reshape());
    assert!(panel.gems.review.is_none());
    assert!(gems::confirm(&mut panel).is_none());
    assert!(request(&mut panel, Intent::Reshape, occurrence(12)).is_none());
    assert_eq!(panel.feedback, Some("The gem must be unlocked first"));
    Ok(())
}

#[test]
fn old_twelve_slot_preset_moves_a_greater_gem_to_the_current_board() -> Result<(), Error> {
    let mut panel = synced(true, true)?;
    let board = panel.vessel_board.as_mut().ok_or("board")?;
    for row in &mut board.slots {
        row.gem = None;
    }
    board.slots[8].gem = Some([17; 16]);
    let old = panel.named_build_code();
    let board = panel.vessel_board.as_mut().ok_or("board")?;
    board.slots.truncate(8);
    for (row, quality) in board.slots.iter_mut().zip([0, 1, 2, 0, 2, 1, 2, 2]) {
        row.quality = quality;
        row.gem = None;
    }
    panel.load_named_build(&old)?;
    let target = panel.preset_vessels.as_ref().ok_or("targets")?;
    assert_eq!(target.len(), 8);
    assert_eq!(target[2], Some([17; 16]));
    assert!(panel.named_build_code().contains("#v3:"));
    Ok(())
}

#[test]
fn load_preset_while_target_vessel_is_closed() -> Result<(), Error> {
    let mut panel = synced(true, true)?;
    let board = panel.vessel_board.as_mut().ok_or("board")?;
    board.slots[8].gem = Some([17; 16]);
    let code = panel.named_build_code();
    let slot = &mut panel.vessel_board.as_mut().ok_or("board")?.slots[8];
    slot.open = false;
    slot.gem = None;
    panel.load_named_build(&code)?;
    assert_eq!(
        panel.preset_vessels.as_ref().ok_or("targets")?[8],
        Some([17; 16])
    );
    Ok(())
}

#[test]
fn reshape_choice_recovers_from_live_query_and_keeps_original_modifier() -> Result<(), Error> {
    let mut panel = synced(true, true)?;
    panel.reshape_choice_selected = true;
    let live = v2_reply(5, true, true);
    let offer = v2::ReshapeOffer {
        id: occurrence(44),
        gem: live.gems[0].id,
        position: 1,
        current: live.gems[0].modifiers[0],
        draw: 7,
    };
    let (wheel, _) = current(5);
    let mut response = WheelResponse {
        kind: request(&mut panel, Intent::Refresh, occurrence(45))
            .ok_or("refresh")?
            .kind,
        status: CommandStatus::Accepted,
        payload: wire(wheel::encode_wheel_reply(&wheel))?,
        wheel: Some(wire(wheel::encode_wheel_reply(&wheel))?),
        atelier: Some(Ok(wire(v2::encode_choice_reply(&live, Some(&offer)))?)),
        gift_activation: None,
        resources: None,
    };
    assert!(apply_result(&mut panel, &response));
    assert_eq!(panel.reshape_offer, Some(offer));
    assert!(!panel.can_reshape());
    let command =
        request(&mut panel, Intent::ResolveReshape(false), occurrence(46)).ok_or("Keep")?;
    assert_eq!(command.kind, v2::COMMAND_TYPE_RESOLVE_RESHAPE);
    assert_eq!(
        wire(v2::decode_resolve(&command.payload))?,
        v2::ResolveReshape {
            offer: offer.id,
            take: false
        }
    );
    response.kind = command.kind;
    response.payload = vec![0];
    response.atelier = Some(Ok(wire(v2::encode_choice_reply(&live, None))?));
    assert!(apply_result(&mut panel, &response));
    assert_eq!(panel.reshape_offer, None);
    assert_eq!(
        panel.selected_gem().ok_or("gem")?.modifiers[0],
        offer.current
    );
    Ok(())
}

#[test]
fn atelier_reshape_offer_is_actionable_without_a_wheel_reply() -> Result<(), Error> {
    let mut live = v2_reply(5, true, true);
    let offer = v2::ReshapeOffer {
        id: occurrence(44),
        gem: live.gems[0].id,
        position: 1,
        current: live.gems[0].modifiers[0],
        draw: 7,
    };
    live.grades = vec![
        atelier::GradeView {
            kind: 0,
            mod_id: offer.draw,
            grade: 1,
        },
        atelier::GradeView {
            kind: 0,
            mod_id: offer.current,
            grade: 2,
        },
    ];
    let (mut refused, _) = current(5);
    refused.refused = true;
    let fresh = WheelPanel {
        selected: true,
        atelier_v2: true,
        ..WheelPanel::default()
    };
    for (wheel, mut panel) in [
        (None, fresh),
        (
            Some(wire(wheel::encode_wheel_reply(&refused))?),
            synced(true, true)?,
        ),
    ] {
        panel.reshape_choice_selected = true;
        let response = WheelResponse {
            kind: request(&mut panel, Intent::Refresh, occurrence(45))
                .ok_or("refresh")?
                .kind,
            status: CommandStatus::Rejected,
            payload: Vec::new(),
            wheel,
            atelier: Some(Ok(wire(v2::encode_choice_reply(&live, Some(&offer)))?)),
            gift_activation: None,
            resources: None,
        };
        assert!(!apply_result(&mut panel, &response));
        assert!(!panel.synchronized);
        assert_eq!(panel.reshape_offer, Some(offer));
        assert_eq!(panel.grade(0, offer.current), 2);
        assert_eq!(panel.grade(0, offer.draw), 1);
        assert!(modifier_label(&panel, 0, offer.current).ends_with("(stored Grade III)"));
        assert!(modifier_label(&panel, 0, offer.draw).ends_with("(stored Grade II)"));
        for (take, mut choice) in [(false, panel.clone()), (true, panel)] {
            let command = request(&mut choice, Intent::ResolveReshape(take), occurrence(46))
                .ok_or("reshape choice")?;
            assert_eq!(
                wire(v2::decode_resolve(&command.payload))?,
                v2::ResolveReshape {
                    offer: offer.id,
                    take
                }
            );
        }
    }
    Ok(())
}

#[test]
fn round3_paid_reshape_survives_rejected_atelier_query() -> Result<(), Error> {
    for (status, receipt_id, live_offer) in [
        (CommandStatus::Accepted, Some(occurrence(44)), true),
        (CommandStatus::Accepted, None, false),
        (CommandStatus::Accepted, Some(occurrence(46)), false),
        (CommandStatus::DuplicateReplay, Some(occurrence(44)), false),
    ] {
        let mut panel = synced(true, true)?;
        panel.reshape_choice_selected = true;
        panel.modifier = Some((0, 31));
        let command = request(&mut panel, Intent::Reshape, occurrence(44)).ok_or("paid reshape")?;
        let reply = v2_reply(5, true, true);
        let offer = v2::ReshapeOffer {
            id: occurrence(44),
            gem: reply.gems[0].id,
            position: 1,
            current: reply.gems[0].modifiers[0],
            draw: 7,
        };
        let included = receipt_id.map(|id| v2::ReshapeOffer { id, ..offer });
        let response = WheelResponse {
            kind: command.kind,
            status,
            payload: wire(v2::encode_choice_reply(&reply, included.as_ref()))?,
            wheel: Some(wire(wheel::encode_wheel_reply(&current(5).0))?),
            atelier: None,
            gift_activation: None,
            resources: None,
        };
        assert!(!apply_result(&mut panel, &response));
        assert!(panel.retry.is_none());
        assert_eq!(panel.reshape_offer, live_offer.then_some(offer));
        for take in [false, true] {
            let command = request(
                &mut panel.clone(),
                Intent::ResolveReshape(take),
                occurrence(45),
            );
            assert_eq!(
                wire(
                    command
                        .map(|command| v2::decode_resolve(&command.payload))
                        .transpose()
                )?,
                live_offer.then_some(v2::ResolveReshape {
                    offer: offer.id,
                    take
                })
            );
        }
    }
    Ok(())
}

#[test]
fn round3_resolved_paid_receipt_dismisses_an_obsolete_choice() -> Result<(), Error> {
    let mut panel = synced(true, true)?;
    panel.reshape_choice_selected = true;
    panel.modifier = Some((0, 31));
    let occurrence = occurrence(44);
    let command = request(&mut panel, Intent::Reshape, occurrence).ok_or("paid reshape")?;
    let reply = v2_reply(5, true, true);
    let offer = v2::ReshapeOffer {
        id: occurrence,
        gem: reply.gems[0].id,
        position: 1,
        current: reply.gems[0].modifiers[0],
        draw: 7,
    };
    // The earlier observation can survive while the client waits on a receipt retry.
    panel.reshape_offer = Some(offer);
    panel.reshape_offer_grades = Some((reply.revision, [0; 2]));
    let response = WheelResponse {
        kind: command.kind,
        status: CommandStatus::Accepted,
        payload: wire(v2::encode_choice_reply(&reply, None))?,
        wheel: Some(wire(wheel::encode_wheel_reply(&current(5).0))?),
        atelier: None,
        gift_activation: None,
        resources: None,
    };
    assert!(!apply_result(&mut panel, &response));
    assert!(panel.retry.is_none());
    assert_eq!(panel.reshape_offer, None);
    Ok(())
}

#[test]
fn reshape_choice_reply_requires_its_negotiated_capability() -> Result<(), Error> {
    for (paid, choice_selected) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut panel = synced(true, true)?;
        panel.modifier = Some((0, 31));
        panel.reshape_choice_selected = choice_selected;
        let intent = if paid {
            Intent::Reshape
        } else {
            Intent::Refresh
        };
        let command = request(&mut panel, intent, occurrence(44)).ok_or("request")?;
        let live = v2_reply(5, true, true);
        let offer = v2::ReshapeOffer {
            id: occurrence(44),
            gem: live.gems[0].id,
            position: 1,
            current: live.gems[0].modifiers[0],
            draw: 7,
        };
        let bytes = wire(v2::encode_choice_reply(&live, Some(&offer)))?;
        let wheel = wire(wheel::encode_wheel_reply(&current(5).0))?;
        let response = WheelResponse {
            kind: command.kind,
            status: CommandStatus::Accepted,
            payload: if paid { bytes.clone() } else { wheel.clone() },
            wheel: Some(wheel),
            atelier: (!paid).then_some(Ok(bytes)),
            gift_activation: None,
            resources: None,
        };
        assert_eq!(apply_result(&mut panel, &response), !paid);
        assert!(panel.retry.is_none());
        assert_eq!(
            panel.reshape_offer,
            choice_selected.then_some(offer),
            "command {}",
            if paid {
                command.kind
            } else {
                v2::COMMAND_TYPE_ATELIER_V2_QUERY
            }
        );
        assert_eq!(
            request(&mut panel, Intent::ResolveReshape(false), occurrence(45))
                .map(|command| command.kind),
            choice_selected.then_some(v2::COMMAND_TYPE_RESOLVE_RESHAPE)
        );
    }
    Ok(())
}

/// The twelve vessel slots are wider than the four the draft preview carries.
#[test]
fn crv10_draft_preview_counts_gems_in_any_vessel_slot() -> Result<(), Error> {
    let second = occurrence(18);
    let mut live = v2_reply(5, true, true);
    live.gems.push(v2::GemView {
        id: second,
        ..live.gems[0].clone()
    });
    live.gems[0].slot = Some(1);
    live.gems[1].slot = Some(8);
    live.vessels[1].gem = Some([17; 16]);
    live.vessels[8].gem = Some(second);
    let mut panel = synced(true, true)?;
    let (wheel, _) = current(5);
    request(&mut panel, Intent::Refresh, occurrence(2)).ok_or("refresh")?;
    assert!(apply_result(
        &mut panel,
        &WheelResponse {
            kind: 161,
            status: CommandStatus::Accepted,
            payload: wire(wheel::encode_wheel_reply(&wheel))?,
            wheel: Some(wire(wheel::encode_wheel_reply(&wheel))?),
            atelier: Some(Ok(wire(v2::encode_reply(&live))?)),
            gift_activation: None,
            resources: None,
        }
    ));
    panel.diagram.selected = true;
    wheel_presentation_query(&mut panel).ok_or("preview")?;
    let sent = panel.diagram.pending.as_ref().ok_or("pending preview")?;
    let gems: Vec<_> = sent.vessels.iter().flatten().copied().collect();
    assert_eq!(gems, [[17; 16], second]);
    Ok(())
}

/// The reshape reply replaces the whole view, so unsaved points must be saved or dropped first.
#[test]
fn crv10_reshape_choice_does_not_discard_unsaved_points() -> Result<(), Error> {
    let mut panel = synced(true, true)?;
    panel.reshape_offer = Some(v2::ReshapeOffer {
        id: occurrence(44),
        gem: [17; 16],
        position: 1,
        current: 31,
        draw: 7,
    });
    assert!(panel.set_points(14, 50));
    for take in [false, true] {
        assert!(request(&mut panel, Intent::ResolveReshape(take), occurrence(46)).is_none());
        assert_eq!(
            panel.feedback,
            Some("Save or refresh your pending Wheel edits first")
        );
        assert_eq!(panel.points[14], 50);
        assert!(panel.pending.is_none());
    }
    assert!(panel.set_points(14, 0));
    assert!(request(&mut panel, Intent::ResolveReshape(false), occurrence(46)).is_some());
    Ok(())
}
