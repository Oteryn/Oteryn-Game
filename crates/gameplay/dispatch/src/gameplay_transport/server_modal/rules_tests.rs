use super::*;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::server_modal::ModalHub;
use oteryn_protocol_oteryn::server_modal::{
    COMMAND_TYPE_SERVER_MODAL_ANSWER, COMMAND_TYPE_SERVER_MODAL_QUERY, Reply,
};

fn root() -> Result<Root, String> {
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    Ok((GameSessionId::decode(&id).map_err(|e| format!("{e:?}"))?, 1))
}

fn bed(placement_key: u64) -> Result<Selection, String> {
    bed_for(root()?, placement_key, placement_key)
}

fn bed_for(root: Root, placement_key: u64, target: u64) -> Result<Selection, String> {
    use crate::durability::bed_sleep::BedUsePart;
    use crate::foundation::{
        ChannelId, ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
    };
    let session = root.0;
    let scope_fixture = self::root()?.0;
    let world = WorldId::decode(scope_fixture.as_bytes()).map_err(|e| format!("{e:?}"))?;
    let channel = ChannelId::decode(scope_fixture.as_bytes()).map_err(|e| format!("{e:?}"))?;
    Ok(Selection::Bed(BedSelection {
        target: ItemKey::MapBase {
            bundle_digest: [7; 32],
            placement_key: target,
            reset_epoch: 1,
        },
        placement: BedUsePlacement {
            bundle_digest: [7; 32],
            head: BedUsePart {
                placement_key,
                revision: 0,
            },
            foot: BedUsePart {
                placement_key: placement_key + (1 << 32),
                revision: 0,
            },
        },
        access: BedAccessEvidence {
            acl_revision: 1,
            guild_revisions: None,
        },
        actor: ExactActorRef::transport_fixture(world, channel),
        fence: CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(*session.as_bytes())
                .map_err(|e| format!("{e:?}"))?,
            game_session_id: session,
            connection_generation: ConnectionGeneration::new(1).map_err(|e| format!("{e:?}"))?,
            character_lease_generation: 1,
            runtime_scope: RuntimeScopeRefV1::channel(world, channel),
            scope_ownership_generation: ScopeOwnershipGeneration::new(1)
                .map_err(|e| format!("{e:?}"))?,
        },
    }))
}

fn offered(hub: &ModalHub, root: Root, selection: Selection) -> Result<Dialog, String> {
    hub.execute(
        root,
        COMMAND_TYPE_SERVER_MODAL_QUERY,
        oteryn_protocol_oteryn::server_modal::QUERY_WITH_TERMINAL_REPLY,
        None,
    )
    .ok_or("terminal opt-in")?;
    let bytes = hub
        .offer_rule(root, bed_dialog(), selection)
        .ok_or("offer refused")?;
    let Reply::Dialog(dialog) = Reply::decode(&bytes)? else {
        return Err("missing dialog".into());
    };
    Ok(dialog)
}

#[tokio::test(start_paused = true)]
async fn vacant_bed_modal_reserves_pair_for_one_session() -> Result<(), String> {
    let hub = ModalHub::default();
    let first = root()?;
    let mut guest = *first.0.as_bytes();
    guest[15] = 2;
    let second = (
        GameSessionId::decode(&guest).map_err(|err| format!("{err:?}"))?,
        1,
    );
    let head = bed_for(first, 1, 1)?;
    let foot = bed_for(second, 1, 1 + (1 << 32))?;
    let dialog = offered(&hub, first, head.clone())?;
    hub.execute(
        second,
        COMMAND_TYPE_SERVER_MODAL_QUERY,
        oteryn_protocol_oteryn::server_modal::QUERY_WITH_TERMINAL_REPLY,
        None,
    )
    .ok_or("guest terminal opt-in")?;
    assert!(
        hub.offer_rule(second, bed_dialog(), foot.clone()).is_none(),
        "a second session must not receive a skill choice for a reserved bed"
    );
    hub.finish_rule(
        first,
        Answer {
            dialog_id: dialog.id,
            button_id: 2,
            choice_id: None,
        },
    )
    .ok_or("cancel reservation")?;
    let dialog = offered(&hub, second, foot.clone())?;
    tokio::time::advance(std::time::Duration::from_secs(59)).await;
    assert_eq!(offered(&hub, second, foot.clone())?, dialog);
    assert!(hub.offer_rule(first, bed_dialog(), head.clone()).is_none());
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    assert!(
        hub.rule_selection(
            second,
            Answer {
                dialog_id: dialog.id,
                button_id: 1,
                choice_id: Some(6)
            }
        )
        .is_none(),
        "the original deadline is unchanged by a repeated offer"
    );
    offered(&hub, first, head.clone())?;
    hub.leave(first);
    assert!(hub.offer_rule(second, bed_dialog(), foot).is_some());
    Ok(())
}

#[test]
fn server_modal_terminal_rules_require_connection_opt_in_and_replay_exactly() -> Result<(), String>
{
    let hub = ModalHub::default();
    let root = root()?;
    assert!(!hub.accepts_terminal_reply(root));
    assert_eq!(
        hub.execute(root, COMMAND_TYPE_SERVER_MODAL_QUERY, &[], None),
        Some(Reply::None.encode()?)
    );
    assert!(!hub.accepts_terminal_reply(root));
    assert!(
        hub.offer_rule(root, bed_dialog(), bed(1)?).is_none(),
        "legacy query cannot expose a terminal rule"
    );
    assert!(
        hub.execute(root, COMMAND_TYPE_SERVER_MODAL_QUERY, &[1, 0], None)
            .is_none()
    );
    assert!(!hub.accepts_terminal_reply(root));
    let dialog = offered(&hub, root, bed(1)?)?;
    assert!(hub.accepts_terminal_reply(root));
    assert!(!hub.accepts_terminal_reply((root.0, root.1 + 1)));
    assert!(
        hub.execute(root, COMMAND_TYPE_SERVER_MODAL_QUERY, &[], None)
            .is_some()
    );
    assert!(
        hub.accepts_terminal_reply(root),
        "opt-in persists for this connection"
    );
    let answer = Answer {
        dialog_id: dialog.id,
        button_id: 1,
        choice_id: Some(6),
    };
    assert!(hub.rule_selection(root, answer).is_some());
    let bytes = hub
        .finish_terminal_rule(root, answer)
        .ok_or("terminal acknowledgement")?;
    assert_eq!(Reply::decode(&bytes)?, Reply::AnsweredAndLoggedOut(answer));
    assert_eq!(
        hub.execute(
            root,
            COMMAND_TYPE_SERVER_MODAL_ANSWER,
            &answer.encode()?,
            None
        ),
        Some(bytes)
    );
    assert!(hub.rule_selection(root, answer).is_none());
    hub.leave(root);
    assert!(!hub.accepts_terminal_reply(root));
    assert!(hub.offer_rule(root, bed_dialog(), bed(1)?).is_none());
    Ok(())
}

#[test]
fn server_modal_bed_rules_keep_exact_source_and_require_listed_skill() -> Result<(), String> {
    let hub = ModalHub::default();
    let root = root()?;
    let dialog = offered(&hub, root, bed(1)?)?;
    assert_eq!(
        dialog.choices.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [4, 2, 5, 1, 6, 3]
    );
    assert_eq!(offered(&hub, root, bed(1)?)?, dialog);
    assert!(hub.offer_rule(root, bed_dialog(), bed(2)?).is_none());
    let Selection::Bed(mut changed) = bed(1)? else {
        return Err("bed selection".into());
    };
    changed.fence.character_lease_generation += 1;
    assert!(
        hub.offer_rule(root, bed_dialog(), Selection::Bed(changed.clone()))
            .is_none()
    );
    changed.fence.character_lease_generation -= 1;
    changed.placement.head.revision += 1;
    assert!(
        hub.offer_rule(root, bed_dialog(), Selection::Bed(changed))
            .is_none()
    );
    let answer = Answer {
        dialog_id: dialog.id,
        button_id: 1,
        choice_id: Some(6),
    };
    assert!(
        hub.rule_selection(
            root,
            Answer {
                choice_id: None,
                ..answer
            }
        )
        .is_none()
    );
    assert!(
        hub.rule_selection(
            root,
            Answer {
                choice_id: Some(99),
                ..answer
            }
        )
        .is_none()
    );
    assert!(hub.rule_selection(root, answer).is_some());
    assert!(
        hub.execute(
            root,
            COMMAND_TYPE_SERVER_MODAL_ANSWER,
            &answer.encode()?,
            None
        )
        .is_none(),
        "a gameplay choice cannot fall through to an informational ACK"
    );
    assert!(
        hub.rule_selection(
            root,
            Answer {
                choice_id: Some(1),
                ..answer
            }
        )
        .is_none()
    );
    assert!(
        hub.rule_selection(root, answer).is_some(),
        "an uncertain callback retains its exact answer"
    );
    Ok(())
}

#[test]
fn server_modal_rule_cancel_replay_and_connection_generation_are_isolated() -> Result<(), String> {
    let hub = ModalHub::default();
    let root = root()?;
    let dialog = offered(&hub, root, bed(1)?)?;
    let cancel = Answer {
        dialog_id: dialog.id,
        button_id: 2,
        choice_id: None,
    };
    assert!(hub.rule_selection(root, cancel).is_some());
    assert!(
        hub.finish_terminal_rule(root, cancel).is_none(),
        "cancellation never emits terminal acceptance"
    );
    let receipt = hub.finish_rule(root, cancel).ok_or("cancel")?;
    assert_eq!(Reply::decode(&receipt)?, Reply::Answered(cancel));
    assert!(
        hub.rule_selection(root, cancel).is_none(),
        "completed rule cannot run twice"
    );
    assert_eq!(
        hub.execute(
            root,
            COMMAND_TYPE_SERVER_MODAL_ANSWER,
            &cancel.encode()?,
            None
        ),
        Some(receipt)
    );
    assert_eq!(
        hub.execute(root, COMMAND_TYPE_SERVER_MODAL_QUERY, &[], None),
        Some(Reply::None.encode()?)
    );
    let next = offered(&hub, root, bed(2)?)?;
    assert_ne!(next.id, dialog.id);
    assert!(hub.rule_selection(root, cancel).is_none());
    assert!(
        hub.rule_selection(
            (root.0, root.1 + 1),
            Answer {
                dialog_id: next.id,
                ..cancel
            }
        )
        .is_none()
    );
    hub.leave(root);
    assert!(
        hub.rule_selection(
            root,
            Answer {
                dialog_id: next.id,
                ..cancel
            }
        )
        .is_none()
    );
    Ok(())
}

#[test]
fn server_modal_proved_bed_refusal_allows_cancel_without_abandoning_uncertain_answer()
-> Result<(), String> {
    let hub = ModalHub::default();
    let root = root()?;
    let dialog = offered(&hub, root, bed(1)?)?;
    let answer = Answer {
        dialog_id: dialog.id,
        button_id: 1,
        choice_id: Some(6),
    };
    let cancel = Answer {
        button_id: 2,
        choice_id: None,
        ..answer
    };
    assert!(hub.rule_selection(root, answer).is_some());
    assert!(hub.rule_selection(root, cancel).is_none());
    assert!(hub.refused_rule(root, answer).is_some());
    assert!(hub.rule_selection(root, cancel).is_some());
    assert!(hub.finish_rule(root, cancel).is_some());
    Ok(())
}

#[test]
fn server_modal_input_value_reaches_the_owner_only_when_checked() -> Result<(), String> {
    use oteryn_protocol_oteryn::server_modal::input::{
        DialogInput, InputAnswer, InputKind, InputValue, decode_reply_with_input,
    };
    let hub = ModalHub::default();
    let root = root()?;
    hub.execute(
        root,
        COMMAND_TYPE_SERVER_MODAL_QUERY,
        oteryn_protocol_oteryn::server_modal::QUERY_WITH_TERMINAL_REPLY,
        None,
    )
    .ok_or("terminal opt-in")?;
    let input = DialogInput {
        kind: InputKind::Amount,
        minimum: 1,
        maximum: 10,
        initial: Some(InputValue::Amount(1)),
    };
    assert!(
        hub.offer_rule_with_input(root, bed_dialog(), Some(input.clone()), bed(1)?)
            .is_none(),
        "a connection without 490 is never offered an input dialog"
    );
    hub.select_input(root).ok_or("select input")?;
    let bytes = hub
        .offer_rule_with_input(root, bed_dialog(), Some(input.clone()), bed(1)?)
        .ok_or("offer refused")?;
    let (Reply::Dialog(dialog), Some(shown)) = decode_reply_with_input(&bytes)? else {
        return Err("missing input dialog".into());
    };
    assert_eq!(shown, input);
    let answer = Answer {
        dialog_id: dialog.id,
        button_id: 1,
        choice_id: Some(4),
    };
    let entered = |value: Option<InputValue>, dont_show_again: bool| InputAnswer {
        answer,
        value,
        dont_show_again,
    };
    for refused in [
        entered(None, false),
        entered(Some(InputValue::Amount(11)), false),
        entered(Some(InputValue::Text("5".into())), false),
        InputAnswer {
            answer: Answer {
                dialog_id: dialog.id + 1,
                ..answer
            },
            ..entered(Some(InputValue::Amount(5)), false)
        },
    ] {
        assert!(hub.check_answer_input(root, &refused).is_none());
    }
    assert!(
        hub.rule_selection(root, answer).is_none(),
        "an unchecked answer never reaches the owner"
    );
    hub.check_answer_input(root, &entered(Some(InputValue::Amount(5)), true))
        .ok_or("checked value")?;
    let (_, value, dont_show_again) = hub.rule_selection(root, answer).ok_or("selection")?;
    assert_eq!(
        (value, dont_show_again),
        (Some(InputValue::Amount(5)), true)
    );
    assert!(
        hub.check_answer_input(root, &entered(Some(InputValue::Amount(6)), true))
            .is_none(),
        "a submitted answer keeps its value"
    );
    let cancel = InputAnswer {
        answer: Answer {
            button_id: 2,
            ..answer
        },
        value: Some(InputValue::Amount(5)),
        dont_show_again: false,
    };
    assert!(
        hub.check_answer_input(root, &cancel).is_none(),
        "cancel carries no value"
    );
    Ok(())
}

#[test]
fn modal_defaults_roundtrip_from_server_owner_to_client_keyboard_model() -> Result<(), String> {
    use oteryn_client_ui::server_modal::{Panel, apply_result, keyboard_button, query};
    use oteryn_session::{CommandStatus, GatedCommandResult};
    let hub = ModalHub::default();
    let root = root()?;
    hub.select_defaults(root).ok_or("select modal defaults")?;
    let mut dialog = bed_dialog();
    dialog.buttons = vec![
        (8, "Other".into()),
        (7, "Confirm".into()),
        (2, "Cancel".into()),
    ];
    dialog.default_button = Some(7);
    let legacy_dialog = dialog.clone();
    let mut panel = Panel {
        selected: true,
        defaults: true,
        ..Panel::default()
    };
    let request = query(&mut panel).ok_or("client query")?;
    let payload = hub
        .execute(root, request.kind, &request.payload, Some(dialog))
        .ok_or("server query")?;
    assert!(apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        }
    ));
    assert_eq!(keyboard_button(&panel, false), Some(7));
    assert_eq!(keyboard_button(&panel, true), Some(2));
    let shown = panel.active.as_ref().ok_or("client dialog")?;
    let answer = Answer {
        dialog_id: shown.id,
        button_id: 7,
        choice_id: Some(shown.choices[0].0),
    };
    let command =
        oteryn_client_ui::server_modal::answer(&mut panel, answer).ok_or("client answer")?;
    let payload = hub
        .execute(root, command.kind, &command.payload, None)
        .ok_or("server answer")?;
    assert!(apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload,
        }
    ));
    assert!(panel.active.is_none());
    let legacy_hub = ModalHub::default();
    let mut legacy_panel = Panel {
        selected: true,
        ..Default::default()
    };
    let command = query(&mut legacy_panel).ok_or("legacy query")?;
    let payload = legacy_hub
        .execute(root, command.kind, &command.payload, Some(legacy_dialog))
        .ok_or("legacy reply")?;
    assert_eq!(payload.first(), Some(&1));
    assert!(apply_result(
        &mut legacy_panel,
        &GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload
        }
    ));
    assert_eq!(keyboard_button(&legacy_panel, false), None);
    assert_eq!(keyboard_button(&legacy_panel, true), Some(2));

    Ok(())
}
