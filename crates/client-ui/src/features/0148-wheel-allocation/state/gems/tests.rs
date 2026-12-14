use super::*;
fn current() -> WheelPanel {
    let a = atelier::AtelierReply {
        refused: false,
        revision: 4,
        gems: vec![atelier::GemView {
            id: [1; 16],
            quality: 2,
            domain: 0,
            locked: false,
            vessel: false,
            modifiers: vec![48, 0, 5],
        }],
        grades: vec![],
        quality_quotes: vec![atelier::QualityQuote {
            quality: 0,
            reveal_gold: 123,
            switch_gold: 148,
            fragment_kind: 0,
            fragment_min: 9,
            fragment_max: 11,
        }],
        grade_quotes: vec![],
    };
    WheelPanel {
        selected: true,
        synchronized: true,
        confirmed_wheel: Some(wheel::WheelAllocationReply {
            refused: false,
            revision: 3,
            points: [0; 36],
            vessels: Some([None; 4]),
        }),
        confirmed_atelier: Some(a),
        gem: Some([1; 16]),
        ..Default::default()
    }
}
#[test]
fn gem_review_requires_confirmation_and_refuses_changed_expired_or_scope_state()
-> Result<(), &'static str> {
    let mut p = current();
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    assert!(stage(&mut p, Intent::Reveal, id));
    assert!(p.pending.is_none());
    assert!(
        p.gems
            .review
            .as_ref()
            .ok_or("review")?
            .text
            .contains("123 gold")
    );
    assert!(
        p.gems
            .review
            .as_ref()
            .ok_or("review")?
            .text
            .contains("unavailable")
    );
    p.quality = 1;
    assert!(confirm(&mut p).is_none());
    assert!(p.pending.is_none());
    p.quality = 0;
    assert!(stage(&mut p, Intent::Reveal, id));
    p.gems.review.as_mut().ok_or("review")?.expires = std::time::Instant::now();
    assert!(confirm(&mut p).is_none());
    assert!(stage(&mut p, Intent::Reveal, id));
    p.gems.invalidate();
    assert!(confirm(&mut p).is_none());
    assert!(stage(&mut p, Intent::Reveal, id));
    let exact = p.gems.review.as_ref().ok_or("review")?.command.clone();
    assert_eq!(confirm(&mut p), Some(exact));
    assert!(confirm(&mut p).is_none());
    Ok(())
}
#[test]
fn gem_reply_is_bound_to_current_revision_and_nonce() -> Result<(), &'static str> {
    let mut p = current();
    p.gems.selected = true;
    let command = query(&mut p).ok_or("query")?;
    let request = wire::Request::decode(&command.payload).ok_or("request")?;
    let reply = wire::Reply {
        grades_current: true,
        qualified_gems: Vec::new(),
        request,
        catalogue: "catalogue".into(),
        vocation: "monk".into(),
        modifiers: vec![wire::Modifier {
            kind: 0,
            id: 48,
            name: "Capacity".into(),
            effects: vec![wire::Effect {
                name: "Capacity".into(),
                target: String::new(),
                unit: 1,
                values: [500000, 550000, 600000, 750000],
            }],
        }],
    };
    let r = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: reply.encode().ok_or("encode")?,
    };
    p.confirmed_atelier.as_mut().ok_or("atelier")?.revision += 1;
    apply(&mut p, &command, &r);
    assert!(p.gems.reply.is_none());
    p.gems.invalidate();
    apply(&mut p, &command, &r);
    assert!(p.gems.reply.is_none());
    Ok(())
}

#[test]
fn gem_current_catalogue_qualification_does_not_claim_old_values_are_active()
-> Result<(), &'static str> {
    let mut p = current();
    p.confirmed_atelier
        .as_mut()
        .ok_or("atelier")?
        .grades
        .push(atelier::GradeView {
            kind: 0,
            mod_id: 48,
            grade: 3,
        });
    p.modifier = Some((0, 48));
    p.gems.reply = Some(wire::Reply {
        request: wire::Request {
            nonce: 1,
            revision: 4,
        },
        catalogue: "current-source".into(),
        vocation: "monk".into(),
        grades_current: false,
        qualified_gems: Vec::new(),
        modifiers: vec![wire::Modifier {
            kind: 0,
            id: 48,
            name: "Capacity".into(),
            effects: vec![wire::Effect {
                name: "Capacity".into(),
                target: String::new(),
                unit: 1,
                values: [500000, 550000, 600000, 750000],
            }],
        }],
    });
    let text = view::details(&p);
    assert!(text.contains("earlier catalogue"));
    assert!(text.contains("current rules use Grade I"));
    assert!(text.contains("Grade 1: +500 ← current"));
    assert!(!text.contains("Grade 4: +750 ← current"));
    Ok(())
}

#[test]
fn round3_reshape_labels_distinguish_stored_and_active_grades() -> Result<(), &'static str> {
    let mut p = current();
    let atelier = p.confirmed_atelier.as_ref().ok_or("atelier")?;
    let gem = &atelier.gems[0];
    let offer = atelier::v2::ReshapeOffer {
        id: [2; 16],
        gem: gem.id,
        position: 1,
        current: gem.modifiers[0],
        draw: 31,
    };
    p.reshape_offer = Some(offer);
    p.reshape_offer_grades = Some((atelier.revision, [3, 2]));
    let label = super::super::view::modifier_label;
    assert!(label(&p, 0, offer.draw).ends_with("(stored Grade III)"));
    p.gems.selected = true;
    for grades_current in [false, true] {
        let command = query(&mut p).ok_or("query")?;
        let reply = wire::Reply {
            request: wire::Request::decode(&command.payload).ok_or("request")?,
            catalogue: "current-source".into(),
            vocation: "monk".into(),
            grades_current,
            qualified_gems: Vec::new(),
            modifiers: vec![wire::Modifier {
                kind: 0,
                id: offer.draw,
                name: "Capacity".into(),
                effects: vec![wire::Effect {
                    name: "Capacity".into(),
                    target: String::new(),
                    unit: 1,
                    values: [500000, 550000, 600000, 750000],
                }],
            }],
        };
        apply(
            &mut p,
            &command,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: reply.encode().ok_or("encode")?,
            },
        );
        assert_eq!(super::current(&p), Some(&reply));
        if grades_current {
            assert!(label(&p, 0, offer.current).ends_with("Grade IV"));
            assert!(label(&p, 0, offer.draw).ends_with("Grade III"));
        } else {
            assert!(label(&p, 0, offer.current).ends_with("Grade I (stored Grade IV)"));
            assert!(label(&p, 0, offer.draw).ends_with("Grade I (stored Grade III)"));
        }
    }
    Ok(())
}

#[test]
fn gem_review_and_wheel_preview_requests_are_serialized() -> Result<(), &'static str> {
    let mut p = current();
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    p.diagram.selected = true;
    assert!(super::super::diagram::query(&mut p).is_some());
    assert!(!stage(&mut p, Intent::Reveal, id));
    p.diagram.pending = None;
    assert!(stage(&mut p, Intent::Reveal, id));
    assert!(super::super::diagram::query(&mut p).is_none());
    assert!(confirm(&mut p).is_some());
    Ok(())
}

#[test]
fn inactive_workshop_grades_do_not_contribute_active_totals() -> Result<(), &'static str> {
    let mut p = current();
    p.confirmed_atelier.as_mut().ok_or("atelier")?.grades = vec![atelier::GradeView {
        kind: 0,
        mod_id: 48,
        grade: 3,
    }];
    p.gems.reply = Some(wire::Reply {
        request: wire::Request {
            nonce: 1,
            revision: 4,
        },
        catalogue: "current".into(),
        vocation: "monk".into(),
        grades_current: false,
        qualified_gems: vec![],
        modifiers: vec![wire::Modifier {
            kind: 0,
            id: 48,
            name: "Capacity".into(),
            effects: vec![],
        }],
    });
    let totals = super::super::workshop_lines(&p).join("\n");
    assert!(totals.contains("+0 Health"));
    assert!(totals.contains("Promotion Points: 0"));
    let label = super::super::modifier_label(&p, 0, 48);
    assert!(label.contains("Grade I"));
    assert!(label.contains("stored Grade IV"));
    let detail = view::modifier(&p, 0, 48);
    assert!(detail.contains("Workshop grade 1"));
    assert!(detail.contains("stored Grade IV"));
    Ok(())
}

#[test]
fn vessel_graphic_reads_every_v2_board_slot() -> Result<(), &'static str> {
    let mut p = current();
    p.atelier_v2 = true;
    p.gem = None;
    let gem = p
        .confirmed_atelier
        .as_mut()
        .ok_or("atelier")?
        .gems
        .first_mut()
        .ok_or("gem")?;
    gem.vessel = true;
    let id = gem.id;
    p.vessel_board = Some(crate::gem_atelier::VesselBoard {
        slots: vec![
            atelier::v2::VesselSlotView {
                quality: 0,
                open: true,
                gem: None
            };
            12
        ],
        ..Default::default()
    });
    let empty = atlas::panel_glyphs(&p);
    for slot in 0..12 {
        p.vessel_board.as_mut().ok_or("board")?.slots[slot].gem = Some(id);
        let occupied = atlas::panel_glyphs(&p);
        assert_eq!(
            occupied.len(),
            empty.len(),
            "preserve the native atlas dimensions"
        );
        assert!(occupied != empty, "slot {slot} must be visible");
        p.vessel_board.as_mut().ok_or("board")?.slots[slot].gem = None;
    }
    Ok(())
}
