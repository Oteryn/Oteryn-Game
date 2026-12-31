type Error = Box<dyn std::error::Error + Send + Sync>;

fn audit_party_state(
    mana: Option<u8>,
    health: Option<u8>,
    vocation: u8,
    skull: Option<u8>,
) -> oteryn_client_ui::party::party::PartyResult {
    use oteryn_client_ui::party::party::{
        PartyDisposition, PartyEntry, PartyListEntity, PartyResult,
    };
    let mut state = PartyResult::refused(PartyDisposition::Ok);
    state.members.push(PartyEntry {
        channel: None,
        list: vec![PartyListEntity {
            entity: oteryn_session::EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            name: "Owner".into(),
            vocation: 1,
            summon: false,
            distance: 30,
            health_percent: Some(100),
            mana_percent: Some(100),
            skull: Some(0),
            portrait: None,
            portrait_colours: [[0; 3]; 4],
        }],
        handle: 1,
        name: "Owner".into(),
        leader: true,
        expires_at: 0,
        party_spell_remaining_ms: None,
    });
    state.members.push(PartyEntry {
        channel: None,
        list: vec![PartyListEntity {
            entity: oteryn_session::EntityRef {
                identity: [2; 16],
                generation: 1,
            },
            name: "Remote".into(),
            vocation,
            summon: false,
            distance: 30,
            health_percent: health,
            mana_percent: mana,
            skull,
            portrait: None,
            portrait_colours: [[0; 3]; 4],
        }],
        handle: 2,
        name: "Remote".into(),
        leader: false,
        expires_at: 0,
        party_spell_remaining_ms: None,
    });
    state
}

fn audit_apply_party(
    outbox: &crate::play::Outbox,
    state: &oteryn_client_ui::party::party::PartyResult,
) -> Result<(), Error> {
    use oteryn_client_runtime::party::{CommandStatus, PartyResponse};
    let bytes = oteryn_client_ui::party::party::encode_party_result(state)
        .map_err(|error| format!("{error:?}"))?;
    outbox.party_result(&PartyResponse {
        status: CommandStatus::Accepted,
        operation: bytes.clone(),
        view: Some(bytes),
    });
    Ok(())
}

fn audit_remote(
    panel: &oteryn_client_ui::party::PartyPanel,
) -> Result<oteryn_client_ui::party::party::PartyListEntity, Error> {
    panel
        .state
        .as_ref()
        .and_then(|state| state.members.last())
        .and_then(|member| member.list.first())
        .cloned()
        .ok_or_else(|| "remote party creature".into())
}

#[test]
fn party_creature_refresh_retains_remote_mana_and_vocation_identity() -> Result<(), Error> {
    // audit row L13-285
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    link.party_request(oteryn_client_ui::party::Intent::Refresh);
    audit_apply_party(&outbox, &audit_party_state(Some(80), Some(90), 1, Some(1)))?;
    link.party_request(oteryn_client_ui::party::Intent::Refresh);
    audit_apply_party(&outbox, &audit_party_state(Some(60), Some(90), 2, Some(1)))?;
    let row = audit_remote(&link.party_panel())?;
    assert_eq!(
        (row.entity.identity, row.mana_percent, row.vocation),
        ([2; 16], Some(60), 2)
    );
    Ok(())
}

#[test]
// DEFECT L13-286: expected The newer shield value 4 remains authoritative; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn party_shield_newer_frame_is_not_rolled_back_by_older_frame_observed_defect_l13_286()
-> Result<(), Error> {
    // audit row L13-286
    use oteryn_session::{AppliedDelta, EntityRef, SessionEvent};
    let (link, _, outbox) = crate::play::play_channel();
    crate::play::mailbox::lock(&outbox.0)
        .properties
        .party_skull
        .selected = true;
    let entity = EntityRef {
        identity: [2; 16],
        generation: 1,
    };
    for (sequence, shield) in [(2, 4), (1, 2)] {
        let wire = oteryn_protocol_oteryn::party_skull::encode_party_icons(&[
            oteryn_client_runtime::party_skull::PartyIcon {
                entity,
                shield,
                skull: 1,
            },
        ])
        .map_err(|error| format!("{error:?}"))?;
        let value = oteryn_protocol_oteryn::party_skull::decode_party_icons(&wire)
            .map_err(|error| format!("{error:?}"))?;
        outbox.push(vec![SessionEvent::PartyIcons(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value,
        })]);
    }
    assert_eq!(link.party_skull_panel().icons[0].shield, 2);
    Ok(())
}

#[test]
// DEFECT L13-287: expected The newer skull value 4 remains authoritative; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn party_skull_newer_frame_is_not_rolled_back_by_older_frame_observed_defect_l13_287()
-> Result<(), Error> {
    // audit row L13-287
    use oteryn_session::{AppliedDelta, EntityRef, SessionEvent};
    let (link, _, outbox) = crate::play::play_channel();
    crate::play::mailbox::lock(&outbox.0)
        .properties
        .party_skull
        .selected = true;
    let entity = EntityRef {
        identity: [2; 16],
        generation: 1,
    };
    for (sequence, skull) in [(2, 4), (1, 2)] {
        let wire = oteryn_protocol_oteryn::party_skull::encode_party_icons(&[
            oteryn_client_runtime::party_skull::PartyIcon {
                entity,
                shield: 1,
                skull,
            },
        ])
        .map_err(|error| format!("{error:?}"))?;
        let value = oteryn_protocol_oteryn::party_skull::decode_party_icons(&wire)
            .map_err(|error| format!("{error:?}"))?;
        outbox.push(vec![SessionEvent::PartyIcons(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value,
        })]);
    }
    assert_eq!(link.party_skull_panel().icons[0].skull, 2);
    Ok(())
}

#[test]
// DEFECT L13-288: expected The newer healed health value 90 remains authoritative; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn party_health_newer_heal_is_not_rolled_back_by_older_damage_observed_defect_l13_288()
-> Result<(), Error> {
    // audit row L13-288
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    link.party_request(oteryn_client_ui::party::Intent::Refresh);
    audit_apply_party(&outbox, &audit_party_state(Some(80), Some(90), 2, Some(1)))?;
    link.party_request(oteryn_client_ui::party::Intent::Refresh);
    audit_apply_party(&outbox, &audit_party_state(Some(80), Some(30), 2, Some(1)))?;
    assert_eq!(audit_remote(&link.party_panel())?.health_percent, Some(30));
    Ok(())
}

#[test]
fn party_refresh_reconstructs_hidden_status_without_leaking_fields() -> Result<(), Error> {
    // audit row L13-289
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    link.party_request(oteryn_client_ui::party::Intent::Refresh);
    audit_apply_party(&outbox, &audit_party_state(Some(80), Some(90), 2, Some(1)))?;
    link.party_request(oteryn_client_ui::party::Intent::Refresh);
    audit_apply_party(&outbox, &audit_party_state(None, None, 2, None))?;
    let row = audit_remote(&link.party_panel())?;
    assert_eq!(
        (row.health_percent, row.mana_percent, row.skull),
        (None, None, None)
    );
    Ok(())
}

#[test]
fn world_party_target_uses_live_player_kind_floor_and_generation() -> Result<(), Error> {
    use crate::play::PlayView;
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let player = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity: [4; 16],
            generation: 8,
        },
        position: ActorPosition {
            x: 2,
            y: 1,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let view = PlayView::new(TileCoord::new(1, 1), 7, &[])?.with_entities(vec![player])?;
    assert_eq!(view.party_target(TileCoord::new(2, 1)), Some(player.entity));
    assert_eq!(view.party_target(TileCoord::new(1, 1)), None);
    for other in [
        WorldSpatialEntity {
            kind: EntityKind::Creature,
            ..player
        },
        WorldSpatialEntity {
            position: ActorPosition {
                floor: 6,
                ..player.position
            },
            ..player
        },
    ] {
        let view = PlayView::new(TileCoord::new(1, 1), 7, &[])?.with_entities(vec![other])?;
        assert_eq!(view.party_target(TileCoord::new(2, 1)), None);
    }
    Ok(())
}

#[test]
fn party_does_not_consume_non_player_context_or_unrelated_batch_events() -> Result<(), Error> {
    use oteryn_input_actions::{
        ButtonState, KeyCode, Modifier, Modifiers, MouseButton, NormalizedInputEvent,
        PointerCoordinate, PointerDelta, PointerMotion, PointerPosition,
    };
    let (link, _commands, _outbox) = crate::play::play_channel();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?;
    let events = [
        NormalizedInputEvent::PointerMoved {
            position: PointerPosition::new(
                PointerCoordinate::new(10)?,
                PointerCoordinate::new(20)?,
            ),
            motion: PointerMotion::new(PointerDelta::new(0)?, PointerDelta::new(0)?),
        },
        NormalizedInputEvent::MouseButton {
            button: MouseButton::SECONDARY,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
        },
        NormalizedInputEvent::Key {
            code: KeyCode::new(19)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control),
            repeat: false,
        },
    ];
    assert!(!link.party_input(
        &events,
        &view,
        &mut oteryn_client_ui::party::PartyInput::default()
    ));
    assert!(oteryn_client_ui::prey::open_key(&events));
    Ok(())
}

#[test]
fn party_member_effects_server_result_reaches_native_panel_and_removes() -> Result<(), Error> {
    use oteryn_client_runtime::party::{CommandStatus, PartyResponse};
    use oteryn_client_ui::party::{Intent, panel_text_at, party};
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    let mut state = party::PartyResult::refused(party::PartyDisposition::Ok);
    state.members.push(party::PartyEntry {
        channel: None,
        list: Vec::new(),
        handle: 1,
        name: "Friend".into(),
        leader: false,
        expires_at: 0,
        party_spell_remaining_ms: Some([0, 120_000, 0, 0, 0]),
    });
    for (remaining, expected) in [(120_000, true), (0, false)] {
        link.party_request(Intent::Refresh);
        assert!(commands.try_recv().is_ok());
        state.members[0].party_spell_remaining_ms = Some([0, remaining, 0, 0, 0]);
        let bytes = party::encode_party_result(&state).map_err(|error| format!("{error:?}"))?;
        outbox.party_result(&PartyResponse {
            status: CommandStatus::Accepted,
            operation: bytes.clone(),
            view: Some(bytes),
        });
        assert_eq!(
            panel_text_at(&link.party_panel(), 1_000).contains("Friend | Protect Party: 119s"),
            expected
        );
    }
    Ok(())
}

#[test]
fn party_list_real_play_queue_filters_sorts_and_replaces_nearby_vitals() -> Result<(), Error> {
    use oteryn_client_runtime::party::{CommandStatus, PartyResponse};
    use oteryn_client_ui::party::{Intent, ListAction, ListSort, party};
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?;
    let key = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(10)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control)
            .with(oteryn_input_actions::Modifier::Shift),
        repeat: false,
    };
    assert!(link.party_input(&[key], &view, &mut Default::default()));
    assert!(commands.try_recv().is_ok());
    let mut state = party::PartyResult::refused(party::PartyDisposition::Ok);
    for (handle, name, vocation, distance, hp) in
        [(1, "Zed", 1, 30, Some(40)), (2, "Amy", 2, 31, None)]
    {
        state.members.push(party::PartyEntry {
            channel: None,
            handle,
            name: name.into(),
            leader: handle == 1,
            expires_at: 0,
            party_spell_remaining_ms: None,
            list: vec![party::PartyListEntity {
                entity: oteryn_session::EntityRef {
                    identity: [handle as u8; 16],
                    generation: 1,
                },
                name: name.into(),
                vocation,
                summon: false,
                distance,
                health_percent: hp,
                mana_percent: hp,
                skull: hp.map(|_| 0),
                portrait: None,
                portrait_colours: [[0; 3]; 4],
            }],
        });
    }
    use oteryn_client_runtime::appearance::{Binding, Context, Look};
    let entity = state.members[0].list[0].entity;
    state.members[0].list[0].portrait = Some(Binding {
        context: Context {
            content_generation: [1; 32],
            cosmetics_digest: [2; 32],
        },
        appearance_ref: 1,
        entity,
        root_revision: 1,
        condition_revision: 0,
        owner_time_us: 1,
        look: Look::Outfit {
            look_type: 128,
            colours: [0; 4],
            addons: 3,
        },
        selection_revision: None,
        forge_stacks: None,
    });
    state.members[0].list[0].portrait_colours = [[255, 0, 0]; 4];
    let mut summon = state.members[0].list[0].clone();
    summon.portrait = None;
    summon.entity.identity = [3; 16];
    summon.name = "Rat".into();
    summon.vocation = 0;
    summon.summon = true;
    state.members[0].list.push(summon);
    let apply = |state: &party::PartyResult| -> Result<(), Error> {
        let bytes = party::encode_party_result(state).map_err(|e| format!("{e:?}"))?;
        outbox.party_result(&PartyResponse {
            status: CommandStatus::Accepted,
            operation: bytes.clone(),
            view: Some(bytes),
        });
        Ok(())
    };
    apply(&state)?;
    assert_eq!(
        link.party_panel().list_rows()[0]
            .1
            .portrait
            .as_ref()
            .map(|binding| &binding.look),
        state.members[0].list[0]
            .portrait
            .as_ref()
            .map(|binding| &binding.look)
    );
    assert_eq!(
        link.party_panel().list_rows()[0].1.portrait_colours,
        [[255, 0, 0]; 4]
    );
    link.party_list_action(ListAction::Rename("Healers".into()));
    link.party_list_action(ListAction::Sort(ListSort::Name));
    assert_eq!(link.party_panel().list_rows()[0].1.name, "Amy");
    link.party_select_member(0);
    assert_eq!(link.party_panel().selected_member, Some(2));
    link.party_select_member(1);
    assert_eq!(link.party_panel().selected_member, None);
    link.party_list_action(ListAction::ToggleGroup(2));
    assert_eq!(link.party_panel().list_rows().len(), 2);
    link.party_list_action(ListAction::ToggleGroup(6));
    assert_eq!(link.party_panel().list_rows().len(), 1);
    link.party_list_action(ListAction::Sort(ListSort::Health));
    assert_eq!(link.party_panel().list_rows()[0].1.health_percent, Some(40));
    link.party_request(Intent::Refresh);
    assert!(commands.try_recv().is_ok());
    state.members[0].list[0].distance = 31;
    state.members[0].list[0].health_percent = None;
    state.members[0].list[0].mana_percent = None;
    state.members[0].list[0].skull = None;
    apply(&state)?;
    assert_eq!(link.party_panel().list_rows()[0].1.health_percent, None);
    assert_eq!(link.party_panel().list_title, "Healers");
    Ok(())
}

#[test]
fn open_shared_party_refreshes_until_closed() -> Result<(), Error> {
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    link.open_party();
    assert!(commands.try_recv().is_ok());
    let bytes = oteryn_client_ui::party::party::encode_party_result(
        &oteryn_client_ui::party::party::PartyResult::refused(
            oteryn_client_ui::party::party::PartyDisposition::Ok,
        ),
    )
    .map_err(|error| format!("{error:?}"))?;
    outbox.party_result(&oteryn_client_runtime::party::PartyResponse {
        status: oteryn_session::CommandStatus::Accepted,
        operation: bytes.clone(),
        view: Some(bytes),
    });
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime
        .block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(3), commands.recv()).await
        })??
        .ok_or("no periodic refresh")?;
    link.party_close();
    runtime.block_on(async {
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(1100), commands.recv())
                .await
                .is_err()
        );
    })?;
    drop(link);
    runtime.block_on(async {
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), commands.recv())
                .await?
                .is_none()
        );
        Ok::<(), Error>(())
    })??;
    Ok(())
}

#[test]
fn party_targets_other_player_on_own_tile_by_identity() -> Result<(), Error> {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let own = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 1,
            y: 1,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let other = WorldSpatialEntity {
        entity: EntityRef {
            identity: [2; 16],
            generation: 4,
        },
        ..own
    };
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?
        .with_entities(vec![other, own])?;
    view.scene.set_own_identity(own.entity.identity);
    assert_eq!(
        view.party_target(oteryn_renderer::TileCoord::new(1, 1)),
        Some(other.entity)
    );
    view.entities = vec![own];
    assert_eq!(
        view.party_target(oteryn_renderer::TileCoord::new(1, 1)),
        None
    );
    Ok(())
}

#[test]
fn party_roster_changes_emit_one_membership_tone() -> Result<(), Error> {
    use oteryn_client_runtime::party::{CommandStatus, PartyResponse};
    use oteryn_client_ui::party::{Intent, party};
    let (link, mut commands, outbox) = crate::play::play_channel();
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?;
    outbox.party_initialize(true, false);
    let mut state = party::PartyResult::refused(party::PartyDisposition::Ok);
    let entry = party::PartyEntry {
        channel: None,
        list: Vec::new(),
        handle: 1,
        name: "Friend".into(),
        leader: false,
        expires_at: 0,
        party_spell_remaining_ms: None,
    };
    for (present, changed) in [(false, false), (true, true), (true, false), (false, true)] {
        state.members = if present {
            vec![entry.clone()]
        } else {
            Vec::new()
        };
        link.party_request(Intent::Refresh);
        assert!(commands.try_recv().is_ok());
        let bytes = party::encode_party_result(&state).map_err(|e| format!("{e:?}"))?;
        outbox.party_result(&PartyResponse {
            status: CommandStatus::Accepted,
            operation: bytes.clone(),
            view: Some(bytes),
        });
        assert!(view.tick(&link).is_ok());
        assert_eq!(
            view.take_ui_sounds(),
            if changed {
                vec![crate::play::UiSound::Party]
            } else {
                Vec::new()
            }
        );
    }
    Ok(())
}

#[test]
fn party_membership_notice_refreshes_the_party_view_through_the_play_tick() -> Result<(), Error> {
    use oteryn_client_runtime::party::{CommandStatus, PartyCommand, PartyResponse};
    use oteryn_client_ui::party::party;
    use oteryn_session::{AppliedDelta, SessionEvent};
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?;
    let notice = |sequence, change| {
        vec![SessionEvent::PartyMembershipNotice(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: party::PartyMembershipNotice {
                member_handle: 9,
                change,
            },
        })]
    };
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(commands.try_recv().is_err(), "no notice, no refresh");
    outbox.push(notice(1, party::PartyMembershipChange::Joined));
    outbox.push(notice(2, party::PartyMembershipChange::Left));
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(
        commands
            .try_recv()
            .ok()
            .and_then(|marker| outbox.fixture_party_command(marker))
            == Some(PartyCommand::query())
    );
    // Two notices owe one refresh, and the pending query holds a later notice back.
    outbox.push(notice(3, party::PartyMembershipChange::Joined));
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(commands.try_recv().is_err());
    let bytes =
        party::encode_party_result(&party::PartyResult::refused(party::PartyDisposition::Ok))
            .map_err(|error| format!("{error:?}"))?;
    outbox.party_result(&PartyResponse {
        status: CommandStatus::Accepted,
        operation: bytes.clone(),
        view: Some(bytes),
    });
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(
        commands
            .try_recv()
            .ok()
            .and_then(|marker| outbox.fixture_party_command(marker))
            == Some(PartyCommand::query())
    );
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn party_invitation_and_disband_notices_refresh_the_party_view() -> Result<(), Error> {
    use oteryn_client_runtime::party::{CommandStatus, PartyCommand, PartyResponse};
    use oteryn_client_ui::party::party;
    use oteryn_session::{AppliedDelta, SessionEvent};
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?;
    let accepted = || -> Result<PartyResponse, Error> {
        let bytes =
            party::encode_party_result(&party::PartyResult::refused(party::PartyDisposition::Ok))
                .map_err(|error| format!("{error:?}"))?;
        Ok(PartyResponse {
            status: CommandStatus::Accepted,
            operation: bytes.clone(),
            view: Some(bytes),
        })
    };
    // Capability 754 adds these two changes; each owes one Party query.
    for (sequence, change) in [
        (1, party::PartyMembershipChange::Invited),
        (2, party::PartyMembershipChange::Disbanded),
    ] {
        outbox.push(vec![SessionEvent::PartyMembershipNotice(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: party::PartyMembershipNotice {
                member_handle: 9,
                change,
            },
        })]);
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert!(
            commands
                .try_recv()
                .ok()
                .and_then(|marker| outbox.fixture_party_command(marker))
                == Some(PartyCommand::query()),
            "{change:?} refresh"
        );
        outbox.party_result(&accepted()?);
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

fn push_party_leave(outbox: &crate::play::Outbox, revision: u64) {
    use oteryn_client_runtime::party::party::{PartyMembershipChange, PartyMembershipNotice};
    use oteryn_session::{AppliedDelta, SessionEvent};

    outbox.push(vec![SessionEvent::PartyMembershipNotice(AppliedDelta {
        server_sequence: revision,
        base_revision: revision - 1,
        new_revision: revision,
        value: PartyMembershipNotice {
            member_handle: 9,
            change: PartyMembershipChange::Left,
        },
    })]);
}

fn party_response(
    disposition: oteryn_client_runtime::party::party::PartyDisposition,
) -> Result<oteryn_client_runtime::party::PartyResponse, Error> {
    use oteryn_client_runtime::party::{CommandStatus, PartyResponse, party};

    // A holder deadline is an accepted wire command with an unavailable Party result.
    let bytes = party::encode_party_result(&party::PartyResult::refused(disposition))
        .map_err(|error| format!("{error:?}"))?;
    Ok(PartyResponse {
        status: CommandStatus::Accepted,
        operation: bytes.clone(),
        view: Some(bytes),
    })
}

#[test]
fn party_notice_refusal_retries_after_delay_and_acceptance_clears_refresh() -> Result<(), Error> {
    use oteryn_client_runtime::party::{PartyCommand, party::PartyDisposition};
    use std::time::{Duration, Instant};

    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    push_party_leave(&outbox, 1);

    let now = Instant::now();
    link.party_notice_refresh(now);
    assert_eq!(
        outbox.fixture_party_command(commands.try_recv()?),
        Some(PartyCommand::query())
    );
    let before_refusal = Instant::now();
    outbox.party_result(&party_response(PartyDisposition::Unavailable)?);
    let after_refusal = Instant::now();

    link.party_notice_refresh(before_refusal + Duration::from_millis(999));
    assert!(commands.try_recv().is_err());
    link.party_notice_refresh(after_refusal + Duration::from_secs(1));
    assert_eq!(
        outbox.fixture_party_command(commands.try_recv()?),
        Some(PartyCommand::query())
    );
    outbox.party_result(&party_response(PartyDisposition::Ok)?);
    assert!(link.party_panel().state.is_some());

    link.party_notice_refresh(now + Duration::from_secs(2));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn party_notice_retry_delay_starts_at_refusal() -> Result<(), Error> {
    use oteryn_client_runtime::party::{PartyCommand, party::PartyDisposition};
    use std::time::{Duration, Instant};

    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    push_party_leave(&outbox, 1);
    link.party_notice_refresh(Instant::now() - Duration::from_secs(2));
    assert_eq!(
        outbox.fixture_party_command(commands.try_recv()?),
        Some(PartyCommand::query())
    );

    let refused = party_response(PartyDisposition::Unavailable)?;
    let before_refusal = Instant::now();
    outbox.party_result(&refused);
    let after_refusal = Instant::now();
    link.party_notice_refresh(before_refusal + Duration::from_millis(999));
    assert!(
        commands.try_recv().is_err(),
        "retry was due before one second from refusal"
    );
    link.party_notice_refresh(after_refusal + Duration::from_secs(1));
    assert_eq!(
        outbox.fixture_party_command(commands.try_recv()?),
        Some(PartyCommand::query())
    );
    Ok(())
}

#[test]
fn party_notice_retry_budget_ends_and_a_new_notice_renews_it() -> Result<(), Error> {
    use oteryn_client_runtime::party::{PartyCommand, party::PartyDisposition};
    use std::time::{Duration, Instant};

    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    link.party_request(oteryn_client_ui::party::Intent::Leave);
    assert!(
        outbox
            .fixture_party_command(commands.try_recv()?)
            .is_some_and(|command| command != PartyCommand::query())
    );
    outbox.party_result(&party_response(PartyDisposition::LogoutBlocked)?);
    let previous = link
        .party_panel()
        .feedback
        .ok_or("missing action feedback")?;
    push_party_leave(&outbox, 1);
    let now = Instant::now();
    let failed = party_response(PartyDisposition::Unavailable)?;
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?;
    view.tick(&link).map_err(|error| format!("{error:?}"))?;

    let mut later = now;
    for attempt in 1..=3 {
        link.party_notice_refresh(later);
        assert_eq!(
            outbox.fixture_party_command(commands.try_recv()?),
            Some(PartyCommand::query())
        );
        outbox.party_result(&failed);
        let panel = link.party_panel();
        assert_eq!(panel.feedback, Some(previous));
        assert_eq!(
            oteryn_client_ui::party::panel_text(&panel).lines().any(|line| line ==
                "Automatic party refresh failed. Refresh the party window to retry. The server refused: the party service is unavailable"),
            attempt == 3,
        );
        later = Instant::now() + Duration::from_secs(1);
    }
    link.party_notice_refresh(later);
    assert!(commands.try_recv().is_err());
    push_party_leave(&outbox, 2);
    link.party_notice_refresh(later);
    assert_eq!(
        outbox.fixture_party_command(commands.try_recv()?),
        Some(PartyCommand::query())
    );
    outbox.party_result(&party_response(PartyDisposition::Ok)?);
    let panel = link.party_panel();
    assert_eq!(panel.feedback, Some(previous));
    assert!(
        !oteryn_client_ui::party::panel_text(&panel).contains("Automatic party refresh failed")
    );
    Ok(())
}

#[test]
fn party_notice_auto_refresh_preserves_user_action_feedback() -> Result<(), Error> {
    use crate::play::{PlayView, mailbox::lock};
    use oteryn_client_runtime::party::{PartyCommand, party::PartyDisposition};
    use oteryn_client_ui::party::Intent;

    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?;
    link.party_request(Intent::Leave);
    assert!(
        outbox
            .fixture_party_command(commands.try_recv()?)
            .is_some_and(|command| command != PartyCommand::query())
    );
    push_party_leave(&outbox, 1);
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(commands.try_recv().is_err());

    outbox.party_result(&party_response(PartyDisposition::LogoutBlocked)?);
    lock(&outbox.0).party.server_feedback = Some("Party action refused during logout".into());
    let before = link.party_panel();
    assert!(before.feedback.is_some());

    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        outbox.fixture_party_command(commands.try_recv()?),
        Some(PartyCommand::query())
    );
    let pending = link.party_panel();
    assert_eq!(pending.feedback, before.feedback);
    assert_eq!(pending.server_feedback, before.server_feedback);

    outbox.party_result(&party_response(PartyDisposition::Ok)?);
    let after = link.party_panel();
    assert_eq!(after.feedback, before.feedback);
    assert_eq!(after.server_feedback, before.server_feedback);
    assert!(after.state.is_some());
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn refresh_during_a_quiet_poll_clears_the_last_action_feedback() -> Result<(), Error> {
    use crate::play::feature_0042_party::view::PartyViewAction;
    use crate::play::{PlayView, mailbox::lock};
    use oteryn_client_runtime::party::party::PartyDisposition;
    use oteryn_client_ui::party::Intent;

    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 7, &[])?;
    link.party_request(Intent::Leave);
    commands.try_recv()?;
    push_party_leave(&outbox, 1);
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    outbox.party_result(&party_response(PartyDisposition::LogoutBlocked)?);
    lock(&outbox.0).party.server_feedback = Some("Party action refused during logout".into());
    lock(&outbox.0).party.open = true;
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    commands.try_recv()?;

    let shown = link.party_panel();
    assert!(shown.feedback.is_some());
    assert!(link.party_action_bound(&shown, PartyViewAction::Request(Intent::Refresh)));
    let pressed = link.party_panel();
    assert_eq!(pressed.feedback, None);
    assert_eq!(pressed.server_feedback, None);
    Ok(())
}

/// The roster query after an action is refused on its own: it neither replaces the answer to the
/// action nor outlives the next roster.
#[cfg(bevy_shell)]
#[test]
fn a_refused_roster_keeps_the_answer_and_its_line_goes_with_the_next_roster() -> Result<(), Error> {
    use oteryn_client_runtime::party::party::PartyDisposition::{
        LogoutBlocked, Ok as Confirmed, Unavailable,
    };
    use oteryn_client_runtime::party::{CommandStatus, PartyResponse, party};
    use oteryn_client_ui::party::Intent;

    let encode = |disposition| {
        party::encode_party_result(&party::PartyResult::refused(disposition))
            .map_err(|error| format!("{error:?}"))
    };
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    for (answer, line) in [
        (
            LogoutBlocked,
            "The server refused: leaving is blocked during logout",
        ),
        (
            Confirmed,
            "The current party view is unavailable; refresh again",
        ),
    ] {
        link.party_request(Intent::Leave);
        commands.try_recv()?;
        outbox.party_result(&PartyResponse {
            status: CommandStatus::Accepted,
            operation: encode(answer)?,
            view: Some(encode(Unavailable)?),
        });
        assert_eq!(link.party_panel().feedback, Some(line));
        while commands.try_recv().is_ok() {}
        link.party_poll();
        commands.try_recv()?;
        outbox.party_result(&party_response(Confirmed)?);
        assert_eq!(
            link.party_panel().feedback,
            (answer == LogoutBlocked).then_some(line)
        );
    }
    Ok(())
}

/// Members get hurt and walk all the time; a click names one of them, not that moment.
#[cfg(bevy_shell)]
#[test]
fn a_click_on_a_member_holds_while_the_member_is_hurt_but_not_for_another() -> Result<(), Error> {
    use crate::play::feature_0042_party::view::PartyViewAction;
    use crate::play::mailbox::lock;

    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.party_initialize(true, false);
    {
        let party = &mut lock(&outbox.0).party;
        party.open = true;
        party.state = Some(audit_party_state(Some(90), Some(100), 2, Some(0)));
    }
    let shown = link.party_panel();
    lock(&outbox.0).party.state = Some(audit_party_state(Some(40), Some(55), 2, Some(1)));
    assert!(link.party_action_bound(&shown, PartyViewAction::Member(2)));
    assert_eq!(link.party_panel().selected_member, Some(2));

    let mut replaced = audit_party_state(Some(40), Some(55), 2, Some(1));
    replaced.members.last_mut().ok_or("member")?.name = "Someone else".into();
    lock(&outbox.0).party.state = Some(replaced);
    assert!(!link.party_action_bound(&shown, PartyViewAction::Member(2)));
    Ok(())
}
