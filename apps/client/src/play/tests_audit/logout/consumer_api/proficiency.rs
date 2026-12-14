use super::*;
use oteryn_client_runtime::{
    weapon_proficiency::ProficiencyCataloguePage, weapon_proficiency_state::State,
};
use oteryn_client_ui::weapon_proficiency::Intent;
use oteryn_protocol_oteryn::weapon_proficiency_receipt::Reply;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProficiencyKind {
    Read,
    Mutation,
    Lookup,
}

fn registry_case(row: StashRowCase, kind: ProficiencyKind) -> Result<(), WireError> {
    wire_test(async move {
        const WORLD: &str = "01890a5d-ac96-774b-bcce-b302099a8058";
        let (link, mut commands, outbox) =
            PlayLink::admitted_play_channel(WORLD, &format!("matrix-prof-{row:?}-{kind:?}"));
        let mut source = [0; 16];
        source[6] = 0x70;
        source[8] = 0x80;
        source[15] = 1;
        {
            let mut mailbox = lock(&outbox.0);
            mailbox.scope_session = Some(source);
            mailbox.weapon_proficiency.selected = true;
            mailbox.weapon_proficiency.state_selected = true;
            mailbox.weapon_proficiency.weapon = 258;
            mailbox.connection.proficiency_receipts_selected = kind == ProficiencyKind::Lookup;
        }
        link.weapon_proficiency_request(if kind == ProficiencyKind::Read {
            Intent::Catalogue
        } else {
            Intent::SelectPerk
        });
        let marker = commands.try_recv()?;
        assert!(
            matches!(marker, PlayCommand::RegisteredExchange { .. }),
            "proficiency {row:?}/{kind:?} must reserve the registry at submission"
        );
        let mut attempt = outbox
            .take_fifo_feature(marker)
            .ok_or("proficiency marker")?;
        assert!(link.weapon_proficiency_panel().pending);
        if kind == ProficiencyKind::Lookup {
            assert_eq!(attempt.command.kind, 732);
            let mut placement = State {
                definition: 258,
                revision: 11,
                slots: [None, None],
                modify_dust: [250, 1000],
                rank_dust: [25; 10],
                reshape_dust: 100,
                clear_dust: 10,
                orbs: 1,
            }
            .encode()
            .ok_or("state")?;
            placement.extend([42; 16]);
            assert!(attempt.progress.fixture_first_write(732, 1));
            let probe = oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 41,
                status: CommandStatus::Accepted,
                payload: placement,
            };
            let key = probe
                .next_proficiency_receipt_key([42; 16], source, 378)
                .ok_or("original mutation identity")?;
            outbox.hold_exchange_reply(attempt.id, Ok(probe))?;
            let (ended, child) = outbox.publish_exchange_reply_and_next(attempt.id);
            assert!(!ended);
            let child = child.ok_or("adjacent mutation")?;
            assert!(child.progress.fixture_first_write(378, 2));
            link.request_logout();
            outbox.logout_refused(None);
            attempt = outbox.next_exchange().ok_or("receipt recovery")?;
            assert_eq!(attempt.command.payload, key.to_vec());
        }
        let expects_kind = match kind {
            ProficiencyKind::Read => 660,
            ProficiencyKind::Mutation => 378,
            ProficiencyKind::Lookup => 6476,
        };
        assert_eq!(attempt.command.kind, expects_kind);
        if row == StashRowCase::A0 {
            link.request_logout();
            assert!(!attempt.progress.fixture_first_write(expects_kind, 4));
            assert_eq!(
                link.weapon_proficiency_panel().pending,
                kind != ProficiencyKind::Mutation
            );
            outbox.accepted_logout_request();
        } else if kind == ProficiencyKind::Lookup
            && matches!(row, StashRowCase::H0 | StashRowCase::H1)
        {
            if row == StashRowCase::H1 {
                link.request_logout();
            }
            let mut destination = source;
            destination[15] = 2;
            {
                let mut mailbox = lock(&outbox.0);
                assert!(mailbox.commit_exchange_handoff(Some(destination)));
                assert!(mailbox.weapon_proficiency.pending);
                mailbox.present_exchange_destination(Some(destination));
            }
            outbox.weapon_proficiency_initialize(true);
            outbox.scope_initialized();
            assert!(!attempt.progress.fixture_first_write(expects_kind, 4));
            let new = outbox.next_exchange().ok_or("transferred receipt")?;
            assert_ne!(new.id, attempt.id);
            assert_eq!(new.command, attempt.command);
            outbox.accepted_logout_request();
        } else {
            assert!(attempt.progress.fixture_first_write(expects_kind, 4));
            if row == StashRowCase::A1 {
                link.request_logout();
                assert!(link.weapon_proficiency_panel().pending);
            }
            let payload = match kind {
                ProficiencyKind::Read => ProficiencyCataloguePage {
                    offset: 0,
                    total: 0,
                    entries: vec![],
                }
                .encode()
                .ok_or("catalogue reply")?,
                ProficiencyKind::Mutation => vec![0, 3, 0, 255, 2],
                ProficiencyKind::Lookup => Reply::NotFound.encode().ok_or("receipt reply")?,
            };
            outbox.hold_exchange_reply(
                attempt.id,
                Ok(oteryn_session::GatedCommandResult {
                    command_id: 4,
                    server_sequence: 44,
                    status: CommandStatus::Accepted,
                    payload,
                }),
            )?;
            if matches!(
                row,
                StashRowCase::A2 | StashRowCase::F | StashRowCase::E | StashRowCase::H1
            ) {
                link.request_logout();
                assert!(link.weapon_proficiency_panel().pending);
            }
            match row {
                StashRowCase::A1 | StashRowCase::A2 | StashRowCase::F => {
                    assert!(!outbox.publish_exchange_reply(attempt.id));
                    assert!(link.weapon_proficiency_panel().pending);
                    outbox.logout_refused(None);
                    let panel = link.weapon_proficiency_panel();
                    assert!(!panel.pending);
                    match kind {
                        ProficiencyKind::Read => assert!(panel.catalogue.is_some()),
                        ProficiencyKind::Mutation => assert!(panel.result.is_some()),
                        ProficiencyKind::Lookup => {
                            assert!(link.weapon_proficiency_recovery_notice_pending())
                        }
                    }
                }
                StashRowCase::E => outbox.accepted_logout_request(),
                StashRowCase::H0 | StashRowCase::H1 => {
                    let mut mailbox = lock(&outbox.0);
                    assert!(mailbox.commit_exchange_handoff(Some([8; 16])));
                    assert_eq!(
                        mailbox.weapon_proficiency.result.is_some(),
                        kind == ProficiencyKind::Mutation
                    );
                    assert!(mailbox.weapon_proficiency.catalogue.is_none());
                }
                StashRowCase::A0 => return Err("unsent projection already retired".into()),
            }
        }
        assert!(!outbox.owns_exchange_slot(ExchangeSlot::Proficiency));
        Ok(())
    })
}

macro_rules! proficiency_rows {
    ($($test:ident: $row:ident, $kind:ident;)*) => {$(
        #[test]
        fn $test() -> Result<(), WireError> {
            registry_case(StashRowCase::$row, ProficiencyKind::$kind)
        }
    )*};
}

proficiency_rows! {
    prof_a0_read: A0, Read;
    prof_a1_read: A1, Read;
    prof_a2_read: A2, Read;
    prof_f_read: F, Read;
    prof_e_read: E, Read;
    prof_h0_read: H0, Read;
    prof_h1_read: H1, Read;
    prof_a0_mutation: A0, Mutation;
    prof_a1_mutation: A1, Mutation;
    prof_a2_mutation: A2, Mutation;
    prof_f_mutation: F, Mutation;
    prof_e_mutation: E, Mutation;
    prof_h0_mutation: H0, Mutation;
    prof_h1_mutation: H1, Mutation;
    prof_a0_receipt_lookup: A0, Lookup;
    prof_a1_receipt_lookup: A1, Lookup;
    prof_a2_receipt_lookup: A2, Lookup;
    prof_f_receipt_lookup: F, Lookup;
    prof_e_receipt_lookup: E, Lookup;
    prof_h0_receipt_lookup: H0, Lookup;
    prof_h1_receipt_lookup: H1, Lookup;
}
