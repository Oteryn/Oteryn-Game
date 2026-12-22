//! S14b replay: the browse, request and cancel commands and replies recorded from a node, applied
//! by the production member panel, the leader's applicants view and the leader panel.
//!
//! The replay machinery is shared with the S14c replay.
use super::*;
use crate::team_finder_leader::{self as advert, LeaderListing, TeamTarget};
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};

pub(super) type Error = Box<dyn std::error::Error>;

/// Actor, operation, whether the server accepts it, text the panel must then show and text it
/// must not show (empty: nothing excluded).
pub(super) type Step = (&'static str, &'static str, bool, &'static str, &'static str);

const NAME: &str = "Leader";

pub(super) fn listing() -> LeaderListing {
    LeaderListing {
        min_level: 3,
        max_level: 4_321,
        vocation_mask: 0x3f,
        slots: 7,
        free_slots: 7,
        party_members_join: false,
        timestamp: 1,
        target: TeamTarget::Boss(1),
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "-".to_owned();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn unhex(text: &str) -> Result<Vec<u8>, Error> {
    if text == "-" {
        return Ok(Vec::new());
    }
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("malformed capture hex".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|at| Ok(u8::from_str_radix(&text[at..at + 2], 16)?))
        .collect()
}

pub(super) struct Team {
    advert: advert::Panel,
    lead: Panel,
    member: Panel,
}

impl Team {
    pub(super) fn new() -> Self {
        let finder = || Panel {
            selected: true,
            ..Panel::default()
        };
        Self {
            advert: advert::Panel {
                selected: true,
                ..advert::Panel::default()
            },
            lead: finder(),
            member: finder(),
        }
    }

    fn command(
        &mut self,
        actor: &str,
        op: &str,
        row: usize,
    ) -> Result<oteryn_client_runtime::server_mechanic::ServerMechanicCommand, Error> {
        let panel = if actor == "lead" {
            &mut self.lead
        } else {
            &mut self.member
        };
        match op {
            "remove" => advert::protocol::request(&mut self.advert, None),
            "upsert" => advert::protocol::request(&mut self.advert, Some(listing())),
            "browse" => query(panel, false, false),
            "applicants" => query(panel, true, false),
            _ => {
                panel.selected_row = row;
                match op {
                    "request" => member(panel, false),
                    "cancel" | "cancel-cleanup" => member(panel, true),
                    "invite" => leader(panel, 2),
                    "accept" => leader(panel, 3),
                    "deny" => leader(panel, 4),
                    _ => None,
                }
            }
        }
        .ok_or_else(|| format!("no command for {actor} {op}").into())
    }

    fn apply(&mut self, actor: &str, response: &ServerMechanicResponse) -> String {
        match actor {
            "advert" => {
                advert::protocol::apply_result(&mut self.advert, response);
                advert::view::panel_text(&self.advert)
            }
            "lead" => {
                apply_result(&mut self.lead, response);
                panel_text(&self.lead)
            }
            _ => {
                apply_result(&mut self.member, response);
                panel_text(&self.member)
            }
        }
    }

    /// One recorded Team Finder line against its expected step.
    pub(super) fn line(&mut self, line: &str, step: &Step, captured: bool) -> Result<(), Error> {
        let [actor, op, row, capability, kind, sent, status, reply, shown] =
            line.split(' ').collect::<Vec<_>>()[..]
        else {
            return Err(format!("malformed capture line: {line}").into());
        };
        let &(want_actor, want_op, accepted, visible, absent) = step;
        assert_eq!((actor, op), (want_actor, want_op));
        let command = self.command(actor, op, row.parse()?)?;
        assert_eq!(command.capability, capability.parse::<u32>()?, "{op}");
        assert_eq!(command.command_type, kind.parse::<u32>()?, "{op}");
        assert_eq!(hex(&command.payload), sent, "{op}");
        // The answer to the cleanup cancel after an accept is recorded, not judged.
        if op != "cancel-cleanup" {
            assert_eq!(
                status,
                if accepted { "Accepted" } else { "Rejected" },
                "{op}"
            );
        }
        let response = ServerMechanicResponse {
            command_id: 1,
            status: match status {
                "Accepted" => CommandStatus::Accepted,
                "Rejected" => CommandStatus::Rejected,
                other => return Err(format!("unexpected status {other}").into()),
            },
            server_sequence: 1,
            payload: unhex(reply)?,
        };
        let now = self.apply(actor, &response);
        assert!(now.contains(visible), "{actor} {op}: {now}");
        assert!(
            absent.is_empty() || !now.contains(absent),
            "{actor} {op}: {now}"
        );
        if captured {
            assert_eq!(hex(now.as_bytes()), shown, "{actor} {op}");
        }
        Ok(())
    }

    /// A fixture line in the recorded format with `reply` as the server's answer.
    pub(super) fn fixture_line(
        &mut self,
        step: &Step,
        reply: Option<&TeamFinderResult>,
    ) -> Result<String, Error> {
        let &(actor, op, accepted, _, _) = step;
        let row = usize::from(matches!(op, "invite" | "accept" | "deny"));
        let command = self.command(actor, op, row)?;
        let reply = match reply {
            Some(result) => encode_result(result).map_err(|error| format!("{error:?}"))?,
            None => Vec::new(),
        };
        let response = ServerMechanicResponse {
            command_id: 1,
            status: if accepted {
                CommandStatus::Accepted
            } else {
                CommandStatus::Rejected
            },
            server_sequence: 1,
            payload: reply.clone(),
        };
        self.apply(actor, &response);
        Ok(format!(
            "{actor} {op} {row} {} {} {} {:?} {} *\n",
            command.capability,
            command.command_type,
            hex(&command.payload),
            response.status,
            hex(&reply)
        ))
    }
}

/// The member's browse page: the leader's listing with this status, or an empty page.
pub(super) fn browse_page(status: Option<MemberStatus>) -> TeamFinderResult {
    TeamFinderResult::Browse {
        listings: status
            .map(|status| BrowseListing {
                leader_handle: 1,
                name: NAME.into(),
                listing: listing(),
                occupied_slots: 0,
                status,
            })
            .into_iter()
            .collect(),
        next: None,
    }
}

/// The leader's applicants page: the leader first, then the applicant when there is one.
pub(super) fn applicants_page(status: Option<MemberStatus>) -> TeamFinderResult {
    let row = |handle, name: &str, status| Applicant {
        handle,
        name: name.into(),
        level: 8,
        vocation: 0,
        status,
    };
    let mut members = vec![row(2, NAME, MemberStatus::Accepted)];
    members.extend(status.map(|status| row(3, "Applicant", status)));
    TeamFinderResult::Applicants {
        listing: Some(listing()),
        occupied_slots: 0,
        members,
        next: None,
    }
}

const STEPS: [Step; 11] = [
    ("advert", "remove", true, "No advertisement confirmed", ""),
    ("advert", "upsert", true, "Level 3–4321", ""),
    ("member", "browse", true, "No application", ""),
    ("member", "request", true, "Decision confirmed", ""),
    ("member", "browse", true, "Application pending", ""),
    ("lead", "applicants", true, "Application pending", ""),
    ("member", "cancel", true, "Decision confirmed", ""),
    (
        "member",
        "browse",
        true,
        "No application",
        "Application pending",
    ),
    (
        "lead",
        "applicants",
        true,
        "Accepted into the team",
        "Application pending",
    ),
    ("advert", "remove", true, "No advertisement confirmed", ""),
    ("member", "browse", true, "Join team", "level 3–4321"),
];

fn fixture() -> Result<String, Error> {
    let mut team = Team::new();
    let pages = [
        None,
        None,
        Some(browse_page(Some(MemberStatus::None))),
        None,
        Some(browse_page(Some(MemberStatus::Pending))),
        Some(applicants_page(Some(MemberStatus::Pending))),
        None,
        Some(browse_page(Some(MemberStatus::None))),
        Some(applicants_page(None)),
        None,
        Some(browse_page(None)),
    ];
    STEPS
        .iter()
        .zip(&pages)
        .map(|(step, page)| team.fixture_line(step, page.as_ref()))
        .collect()
}

fn replay(text: &str, captured: bool) -> Result<(), Error> {
    let mut team = Team::new();
    let mut steps = STEPS.iter();
    for line in text.lines() {
        team.line(line, steps.next().ok_or("extra step")?, captured)?;
    }
    assert!(steps.next().is_none(), "incomplete journey");
    Ok(())
}

#[test]
fn e2e_s14b_client_replays_browse_request_cancel() -> Result<(), Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => replay(
            &std::fs::read_to_string(std::path::Path::new(&path).join("s14b-exchanges.txt"))?,
            true,
        ),
        None => replay(&fixture()?, false),
    }
}
