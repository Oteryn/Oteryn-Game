//! S14c replay: the deny, invite and accept commands and replies recorded from a node, applied by
//! the production Team Finder panels, then the accept's party effect applied by the party panel.
use super::e2e_s14b::{Error, Step, Team, applicants_page, browse_page, hex, unhex};
use super::*;
use crate::party::{self as party_ui, PartyResponse, party as wire};
use oteryn_client_runtime::server_mechanic::CommandStatus;

const CONFIRMED: &str = "Decision confirmed";

/// Every step up to and including the accept's applicants read.
const STEPS: [Step; 18] = [
    ("advert", "remove", true, "No advertisement confirmed", ""),
    ("advert", "upsert", true, "Level 3–4321", ""),
    ("member", "browse", true, "No application", ""),
    ("member", "request", true, CONFIRMED, ""),
    ("lead", "applicants", true, "Application pending", ""),
    ("lead", "deny", true, CONFIRMED, ""),
    ("lead", "applicants", true, "Application declined", ""),
    ("member", "browse", true, "Application declined", ""),
    ("member", "cancel", true, CONFIRMED, ""),
    ("member", "browse", true, "No application", ""),
    ("member", "request", true, CONFIRMED, ""),
    ("lead", "applicants", true, "Application pending", ""),
    ("lead", "invite", true, CONFIRMED, ""),
    ("lead", "applicants", true, "Invited to join", ""),
    ("member", "browse", true, "Invited to join", ""),
    ("lead", "applicants", true, "Invited to join", ""),
    ("lead", "accept", true, CONFIRMED, ""),
    (
        "lead",
        "applicants",
        true,
        "Accepted into the team",
        "Invited to join",
    ),
];

/// Actor, operation and text the party panel must then show.
const PARTY_STEPS: [(&str, &str, &str); 3] = [
    ("member", "party-refresh", "Invitation: "),
    ("member", "party-join", "Member: "),
    ("lead", "party-refresh", "Member: "),
];

struct Parties {
    lead: party_ui::PartyPanel,
    member: party_ui::PartyPanel,
}

impl Parties {
    fn new() -> Self {
        let panel = || party_ui::PartyPanel {
            selected: true,
            ..Default::default()
        };
        Self {
            lead: panel(),
            member: panel(),
        }
    }

    fn line(&mut self, line: &str, step: (&str, &str, &str), captured: bool) -> Result<(), Error> {
        let [
            actor,
            op,
            _,
            capability,
            kind,
            sent,
            status,
            operation,
            view,
            shown,
        ] = line.split(' ').collect::<Vec<_>>()[..]
        else {
            return Err(format!("malformed capture line: {line}").into());
        };
        let (want_actor, want_op, visible) = step;
        assert_eq!((actor, op), (want_actor, want_op));
        assert_eq!(capability.parse::<u32>()?, wire::CAPABILITY_PARTY_V1);
        let panel = if actor == "lead" {
            &mut self.lead
        } else {
            &mut self.member
        };
        let intent = if op == "party-join" {
            panel.selected_invitation = panel
                .state
                .as_ref()
                .and_then(|state| state.invitations.first())
                .map(|invitation| invitation.handle);
            party_ui::Intent::Join
        } else {
            party_ui::Intent::Refresh
        };
        let command = party_ui::request(panel, intent).ok_or("party command")?;
        assert_eq!(command.kind, kind.parse::<u32>()?, "{op}");
        assert_eq!(hex(&command.payload), sent, "{op}");
        assert_eq!(status, "Accepted", "{op}");
        let response = PartyResponse {
            status: CommandStatus::Accepted,
            operation: unhex(operation)?,
            view: (view != "-").then(|| unhex(view)).transpose()?,
        };
        assert!(party_ui::apply_result(panel, &response), "{op}");
        let now = party_ui::panel_text_at(panel, 0);
        assert!(now.contains(visible), "{actor} {op}: {now}");
        if actor == "lead" {
            let members = panel.state.as_ref().map_or(0, |state| state.members.len());
            assert_eq!(members, 2, "{now}");
        }
        if captured {
            assert_eq!(hex(now.as_bytes()), shown, "{actor} {op}");
        }
        Ok(())
    }
}

fn replay(text: &str, captured: bool) -> Result<(), Error> {
    let mut team = Team::new();
    let mut parties = Parties::new();
    let mut steps = STEPS.iter();
    let mut party_steps = PARTY_STEPS.iter();
    let mut last = "";
    for line in text.lines() {
        if line
            .split(' ')
            .nth(1)
            .is_some_and(|op| op.starts_with("party-"))
        {
            assert!(steps.next().is_none(), "party before the accept was read");
            let step = *party_steps.next().ok_or("extra party step")?;
            parties.line(line, step, captured)?;
        } else if let Some(step) = steps.next() {
            team.line(line, step, captured)?;
        } else {
            // Cleanup after the party proof.
            assert!(party_steps.len() == 0, "cleanup before the party proof");
            let mut fields = line.split(' ');
            let (actor, op) = (
                fields.next().ok_or("actor")?,
                fields.next().ok_or("operation")?,
            );
            let step: Step = match (actor, op) {
                ("member", "browse") => ("member", "browse", true, "Join team", ""),
                ("member", "cancel-cleanup") => ("member", "cancel-cleanup", true, "", ""),
                ("advert", "remove") => {
                    ("advert", "remove", true, "No advertisement confirmed", "")
                }
                _ => return Err(format!("unexpected cleanup {actor} {op}").into()),
            };
            team.line(line, &step, captured)?;
            last = step.0;
        }
    }
    assert!(
        steps.next().is_none() && party_steps.len() == 0 && last == "advert",
        "incomplete journey"
    );
    Ok(())
}

fn party_bytes(members: &[(u64, &str, bool)], invitation: bool) -> Result<String, Error> {
    let entry = |handle, name: &str, leader| wire::PartyEntry {
        channel: None,
        list: Vec::new(),
        handle,
        name: name.into(),
        leader,
        expires_at: 0,
        party_spell_remaining_ms: None,
    };
    let bytes = wire::encode_party_result(&wire::PartyResult {
        disposition: wire::PartyDisposition::Ok,
        shared_xp_enabled: false,
        members: members
            .iter()
            .map(|(handle, name, leader)| entry(*handle, name, *leader))
            .collect(),
        invitations: invitation
            .then(|| wire::PartyEntry {
                // The wire refuses an invitation without an expiry.
                expires_at: 60,
                ..entry(9, "Leader", false)
            })
            .into_iter()
            .collect(),
    })
    .map_err(|error| format!("{error:?}"))?;
    Ok(hex(&bytes))
}

fn fixture() -> Result<String, Error> {
    let mut team = Team::new();
    let status = |status| Some(browse_page(Some(status)));
    let applicant = |status| Some(applicants_page(Some(status)));
    let pages = [
        None,
        None,
        status(MemberStatus::None),
        None,
        applicant(MemberStatus::Pending),
        None,
        applicant(MemberStatus::Denied),
        status(MemberStatus::Denied),
        None,
        status(MemberStatus::None),
        None,
        applicant(MemberStatus::Pending),
        None,
        applicant(MemberStatus::Invited),
        status(MemberStatus::Invited),
        applicant(MemberStatus::Invited),
        None,
        applicant(MemberStatus::Accepted),
    ];
    let mut text = String::new();
    for (step, page) in STEPS.iter().zip(&pages) {
        text.push_str(&team.fixture_line(step, page.as_ref())?);
    }
    let invited = party_bytes(&[], true)?;
    let joined = party_bytes(&[(1, "Leader", true), (2, "Applicant", false)], false)?;
    let query = wire::COMMAND_TYPE_PARTY_QUERY;
    text.push_str(&format!(
        "member party-refresh 0 {} {query} - Accepted {invited} {invited} *\n",
        wire::CAPABILITY_PARTY_V1
    ));
    let accept = wire::encode_party_intent(wire::PartyIntent::Accept(9))
        .map_err(|error| format!("{error:?}"))?;
    text.push_str(&format!(
        "member party-join 0 {} {} {} Accepted {joined} {joined} *\n",
        wire::CAPABILITY_PARTY_V1,
        wire::COMMAND_TYPE_PARTY_INTENT,
        hex(&accept)
    ));
    text.push_str(&format!(
        "lead party-refresh 0 {} {query} - Accepted {joined} {joined} *\n",
        wire::CAPABILITY_PARTY_V1
    ));
    for step in [
        ("member", "browse", true, "", ""),
        ("advert", "remove", true, "", ""),
    ] {
        let page = (step.0 == "member").then(|| browse_page(None));
        text.push_str(&team.fixture_line(&step, page.as_ref())?);
    }
    Ok(text)
}

#[test]
fn e2e_s14c_client_replays_deny_invite_accept() -> Result<(), Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => replay(
            &std::fs::read_to_string(std::path::Path::new(&path).join("s14c-exchanges.txt"))?,
            true,
        ),
        None => replay(&fixture()?, false),
    }
}
