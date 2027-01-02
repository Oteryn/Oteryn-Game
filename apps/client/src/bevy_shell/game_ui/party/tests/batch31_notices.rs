//! An invitation and the end of the party, from the server's notice to the open Party window.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::time::TimeUpdateStrategy;
use oteryn_session::{
    party::{
        self, PartyDisposition, PartyEntry, PartyMembershipChange, PartyMembershipNotice,
        PartyResult,
    },
    test_support::wire::{DomainSnapshot, zones_nologout},
};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

type Roster = Arc<Mutex<PartyResult>>;

fn entry(handle: u64, name: &str, leader: bool, expires_at: u64) -> PartyEntry {
    PartyEntry {
        list: Vec::new(),
        handle,
        name: name.into(),
        leader,
        expires_at,
        party_spell_remaining_ms: None,
        channel: None,
    }
}

/// Changes the server's party, then tells the client only that it changed.
fn change(
    played: &mut Played,
    roster: &Roster,
    revision: u64,
    change: PartyMembershipChange,
    members: Vec<PartyEntry>,
    invitations: Vec<PartyEntry>,
) -> TestResult {
    {
        let mut roster = roster.lock().unwrap_or_else(PoisonError::into_inner);
        roster.members = members;
        roster.invitations = invitations;
    }
    let notice = party::encode_party_membership_notice(PartyMembershipNotice {
        member_handle: 9,
        change,
    })
    .map_err(fault)?;
    // `connection/serve/party_membership.rs` of the server's dispatch crate sends the notice.
    played.push(
        zones_nologout::STATE_DOMAIN_SERVER_MESSAGES,
        revision,
        party::DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1,
        notice,
    )
}

fn shows(texts: &[String], name: &str) -> bool {
    texts.iter().any(|text| text.contains(name))
}

#[test]
fn an_invitation_and_a_disbanded_party_change_the_open_window_without_its_own_poll() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let roster: Roster = Arc::new(Mutex::new(PartyResult::refused(PartyDisposition::Ok)));
            let held = Arc::clone(&roster);
            let mut played = Played::new(
                size,
                &[
                    6,
                    party::CAPABILITY_PARTY_V1,
                    zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
                    party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1,
                    party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V2,
                ],
                &[DomainSnapshot {
                    domain_id: zones_nologout::STATE_DOMAIN_SERVER_MESSAGES,
                    revision: 0,
                    snapshot_type: 1,
                    payload: zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
                }],
                move |kind, _| {
                    if kind != party::COMMAND_TYPE_PARTY_QUERY {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    let roster = held.lock().unwrap_or_else(PoisonError::into_inner);
                    party::encode_party_result(&roster)
                        .map(Answer::accept)
                        .map_err(fault)
                },
            )?;
            played.open("shell.party")?;
            played.texts("the party window", |texts| {
                shows(texts, "Shared experience")
            })?;
            // The open window asks once a second of the game's clock. With this clock stopped
            // and the last answer in, only a notice makes the client ask.
            played
                .client
                .app
                .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
            played.client.app.update();
            played.client.wait("the answer of the last poll", |app| {
                Live::play(app).is_some_and(|play| play.link.party_panel().pending.is_none())
            })?;

            let inviter = entry(9, "Muriel", false, 4_000_000_000);
            change(
                &mut played,
                &roster,
                0,
                PartyMembershipChange::Invited,
                Vec::new(),
                vec![inviter],
            )?;
            played.texts("the invitation", |texts| shows(texts, "Muriel"))?;

            let members = vec![entry(5, "Muriel", true, 0), entry(6, "Elane", false, 0)];
            change(
                &mut played,
                &roster,
                1,
                PartyMembershipChange::Joined,
                members,
                Vec::new(),
            )?;
            played.texts("the members", |texts| shows(texts, "Elane"))?;

            change(
                &mut played,
                &roster,
                2,
                PartyMembershipChange::Disbanded,
                Vec::new(),
                Vec::new(),
            )?;
            played.texts("no member after the end of the party", |texts| {
                shows(texts, "Shared experience")
                    && !shows(texts, "Muriel")
                    && !shows(texts, "Elane")
            })?;
        }
        Ok(())
    })
}
