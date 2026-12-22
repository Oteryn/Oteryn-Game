use super::*;
use crate::team_finder_leader::{LeaderListing, TeamTarget};
fn listing() -> LeaderListing {
    LeaderListing {
        min_level: 10,
        max_level: 100,
        vocation_mask: 3,
        slots: 4,
        free_slots: 3,
        party_members_join: false,
        timestamp: 77,
        target: TeamTarget::Hunt { kind: 1, area: 2 },
    }
}
fn browse(next: Option<u64>) -> Panel {
    Panel {
        selected: true,
        result: Some(TeamFinderResult::Browse {
            listings: vec![
                BrowseListing {
                    leader_handle: 5,
                    name: "Full team".into(),
                    listing: listing(),
                    occupied_slots: 4,
                    status: MemberStatus::None,
                },
                BrowseListing {
                    leader_handle: 9,
                    name: "River scouts".into(),
                    listing: listing(),
                    occupied_slots: 2,
                    status: MemberStatus::Pending,
                },
            ],
            next,
        }),
        ..Panel::default()
    }
}

#[test]
fn t029_team_finder_list_layout_shows_every_row_with_level_range_free_slots_and_status() {
    let panel = browse(Some(9));
    let text = panel_text(&panel);
    assert!(text.starts_with("Social — Join team"));
    assert!(text.contains("2 of 2 teams on this page; more teams available"));
    assert!(text.contains("Full team: level 10–100, 0 free, No application"));
    assert!(text.contains("River scouts: level 10–100, 2 free, Application pending"));
    let names = panel.visible_names();
    assert_eq!(names.len(), 2);
    assert!(names[1].starts_with("River scouts — 10–100; 2 free;"));
    assert!(!panel_text(&browse(None)).contains("more teams available"));
    let empty = Panel {
        filter: TeamFilter {
            only_open: true,
            name: "zzz".into(),
            ..TeamFilter::default()
        },
        ..browse(None)
    };
    assert!(panel_text(&empty).contains("No teams match."));
    assert!(
        panel_text(&Panel::default()).contains("unavailable"),
        "an unselected panel never lists teams"
    );
}

#[test]
fn t029_social_composition_assemble_tab_lists_advertisement_occupancy_and_applicants() {
    let panel = Panel {
        selected: true,
        applicants: true,
        result: Some(TeamFinderResult::Applicants {
            listing: Some(listing()),
            occupied_slots: 1,
            members: vec![Applicant {
                handle: 3,
                name: "Mira".into(),
                level: 55,
                vocation: 2,
                status: MemberStatus::Invited,
            }],
            next: None,
        }),
        ..Panel::default()
    };
    let text = panel_text(&panel);
    assert!(text.starts_with("Social — Assemble team"));
    assert!(text.contains("Advertisement: level 10–100, vocations 3, 4 slots"));
    assert!(text.contains("Occupied: 1"));
    assert!(text.contains("Mira: level 55, vocation 2, Invited to join"));
    assert_eq!(panel.visible_names().len(), 1);
    assert_eq!(panel.handle(), Some(3));
    let none = Panel {
        result: Some(TeamFinderResult::Applicants {
            listing: None,
            occupied_slots: 0,
            members: Vec::new(),
            next: None,
        }),
        ..panel
    };
    assert!(panel_text(&none).contains("No active advertisement."));
}

fn browse_reply_feedback(status: oteryn_client_runtime::CommandStatus, payload: Vec<u8>) -> String {
    let mut panel = browse(None);
    assert!(query(&mut panel, false, false).is_some());
    assert!(!apply_result(
        &mut panel,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            status,
            server_sequence: 1,
            payload,
        }
    ));
    assert!(panel.pending.is_none() && panel.result.is_none());
    panel_text(&panel)
}

#[test]
fn team_finder_members_refusal_is_visible() {
    use oteryn_client_runtime::CommandStatus;

    assert!(
        browse_reply_feedback(CommandStatus::Rejected, vec![])
            .contains("The server refused to show team listings")
    );
}

#[test]
fn team_finder_members_distinguishes_malformed_and_wrong_pages() -> Result<(), TeamFinderWireError>
{
    use oteryn_client_runtime::CommandStatus;

    let wrong_page = encode_result(&TeamFinderResult::Applicants {
        listing: None,
        occupied_slots: 0,
        members: vec![],
        next: None,
    })?;
    assert!(
        browse_reply_feedback(CommandStatus::Accepted, vec![255])
            .contains("Invalid Team Finder page")
    );
    assert!(
        browse_reply_feedback(CommandStatus::DuplicateReplay, wrong_page)
            .contains("The server returned the wrong Team Finder list")
    );
    Ok(())
}

#[test]
fn an_announced_change_reads_the_open_list_again_and_keeps_the_selection() {
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
    let reply = |result: &TeamFinderResult| ServerMechanicResponse {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: encode_result(result).unwrap_or_default(),
    };
    let mut panel = browse(Some(9));
    panel.selected_row = 1;
    panel.open = true;
    assert_eq!(refresh(&mut panel), None);
    panel.refresh_due = true;
    panel.pending = Some(445);
    assert_eq!(refresh(&mut panel), None);
    panel.pending = None;
    panel.open = false;
    assert_eq!(refresh(&mut panel), None);
    panel.open = true;
    let shown = panel.result.clone();
    let first = encode_query(TeamFinderQuery::Browse { after: None }).ok();
    assert_eq!(refresh(&mut panel).map(|command| command.payload), first);
    assert_eq!((&panel.result, panel.selected_row), (&shown, 1));
    assert!(!panel.refresh_due);
    // The first team has gone; the selected leader moves up and stays selected.
    let mut listings = match shown {
        Some(TeamFinderResult::Browse { listings, .. }) => listings,
        _ => Vec::new(),
    };
    assert_eq!(listings.len(), 2);
    listings.remove(0);
    let page = TeamFinderResult::Browse {
        listings: listings.clone(),
        next: None,
    };
    assert!(apply_result(&mut panel, &reply(&page)));
    assert_eq!((panel.selected_row, panel.handle()), (0, Some(9)));
    // A selected leader who left falls back to the first row.
    panel.refresh_due = true;
    assert!(refresh(&mut panel).is_some());
    listings[0].leader_handle = 11;
    let page = TeamFinderResult::Browse {
        listings,
        next: None,
    };
    assert!(apply_result(&mut panel, &reply(&page)));
    assert_eq!((panel.selected_row, panel.handle()), (0, Some(11)));
}

#[test]
fn an_announced_change_leaves_a_later_page_and_its_selection_in_place() {
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
    let reply = |payload| ServerMechanicResponse {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload,
    };
    for applicants in [false, true] {
        let page = if applicants {
            let member = |handle| Applicant {
                handle,
                name: format!("Applicant {handle}"),
                level: 55,
                vocation: 2,
                status: MemberStatus::Pending,
            };
            Some(TeamFinderResult::Applicants {
                listing: Some(listing()),
                occupied_slots: 1,
                members: vec![member(5), member(9)],
                next: Some(9),
            })
        } else {
            browse(Some(9)).result
        };
        let payload = page.as_ref().and_then(|page| encode_result(page).ok());
        let payload = payload.unwrap_or_default();
        let mut panel = Panel {
            applicants,
            result: page.clone(),
            open: true,
            ..browse(None)
        };
        assert!(query(&mut panel, applicants, true).is_some());
        assert!(apply_result(&mut panel, &reply(payload.clone())));
        panel.selected_row = 1;
        panel.refresh_due = true;
        assert_eq!(refresh(&mut panel), None);
        assert_eq!((&panel.result, panel.handle()), (&page, Some(9)));
        assert!(panel_text(&panel).contains(outdated_text()));
        // Going back to the first page reads the change and ends the hint.
        assert!(query(&mut panel, applicants, false).is_some());
        assert!(apply_result(&mut panel, &reply(payload)));
        assert!(!panel.refresh_due && !panel_text(&panel).contains(outdated_text()));
        panel.refresh_due = true;
        assert!(refresh(&mut panel).is_some());
    }
}

#[test]
fn a_failed_reading_again_leaves_no_rows_to_act_on() {
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
    for (status, payload) in [
        (CommandStatus::Rejected, vec![]),
        (CommandStatus::DuplicateOutcomeExpired, vec![]),
        (CommandStatus::Accepted, vec![255]),
    ] {
        let mut panel = Panel {
            open: true,
            refresh_due: true,
            ..browse(None)
        };
        assert!(refresh(&mut panel).is_some() && panel.handle().is_some());
        let reply = ServerMechanicResponse {
            command_id: 1,
            status,
            server_sequence: 1,
            payload,
        };
        assert!(!apply_result(&mut panel, &reply));
        assert_eq!(panel.result, None, "{status:?}");
        assert_eq!(member(&mut panel, false), None);
        assert!(!panel.feedback.is_empty());
    }
}
