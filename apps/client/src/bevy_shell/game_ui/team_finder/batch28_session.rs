//! The Team Finder on a real session: a filtered list is applied to and left by the mouse, and a
//! leader publishes a team, accepts the second applicant and takes the listing back.
use super::super::{Control, Field};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::{prelude::*, text::EditableText};
use oteryn_protocol_oteryn::{
    team_finder::{
        COMMAND_TYPE_TEAM_FINDER_LEADER_REMOVE as REMOVE,
        COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT as UPSERT, LeaderListing, TeamTarget, decode_upsert,
    },
    team_finder_members::{
        Applicant, BrowseListing, COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION as DECIDE,
        COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION as MEMBER, COMMAND_TYPE_TEAM_FINDER_QUERY as QUERY,
        LeaderAction, MAX_PAGE_ENTRIES, MemberAction, MemberStatus, TeamFinderQuery,
        TeamFinderResult, decode_leader_action, decode_member_action, decode_query, encode_result,
    },
};

/// The Team Finder members stand on the chat, the party and the leader listings.
const CAPABILITIES: [u32; 5] = [6, 7, 42, 200, 232];
const ALVA: u64 = 1_001;
const BERO: u64 = 1_002;
const PEER: u64 = 2_002;
const PENDING: u64 = 2_001;
const LEADER: u64 = 2_000;
const CONFIRMED: &str = "Decision confirmed; refresh to see current membership";

fn field(app: &mut App, wanted: Field) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (*field == wanted).then_some(entity))
}

/// Clicks the shown button or row of this window; other windows also have a "Refresh".
fn press(played: &mut Played, caption: &str) -> TestResult {
    let name = format!("Team Finder: {caption}");
    played.client.option_press(caption, |app| {
        let world = app.world_mut();
        world
            .query_filtered::<(Entity, &Name, &ComputedNode, &InheritedVisibility), With<Control>>()
            .iter(world)
            .find_map(|(entity, shown, node, visibility)| {
                (shown.as_str() == name && visibility.get() && node.size().cmpgt(Vec2::ZERO).all())
                    .then_some(entity)
            })
    })
}

fn fill(played: &mut Played, wanted: Field, text: &str) -> TestResult {
    played
        .client
        .option_type("the Team Finder field", |app| field(app, wanted), text)
}

fn holds(played: &mut Played, wanted: Field, text: &str) -> TestResult {
    played
        .client
        .wait(&format!("the field with {text:?}"), |app| {
            field(app, wanted)
                .and_then(|field| app.world().get::<EditableText>(field))
                .is_some_and(|field| field.value() == text)
        })
}

/// The list shows exactly these rows, in any order; `part` is in the name of every row, which
/// holds all its columns, and nowhere else.
fn lists(played: &mut Played, part: &str, rows: &[&str]) -> TestResult {
    played.client.wait(&format!("the rows {rows:?}"), |app| {
        let world = app.world_mut();
        let shown: Vec<String> = world
            .query_filtered::<(&Name, &ComputedNode, &InheritedVisibility), With<Control>>()
            .iter(world)
            .filter(|(name, node, visibility)| {
                name.contains(part) && visibility.get() && node.size().cmpgt(Vec2::ZERO).all()
            })
            .map(|(name, ..)| name.trim_start_matches("Team Finder: ").to_owned())
            .collect();
        shown.len() == rows.len() && rows.iter().all(|row| shown.iter().any(|name| name == row))
    })
}

fn open(played: &mut Played) -> TestResult {
    played.client.wait("the teams of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.discovery_panel().teams.selected)
    })?;
    played.client.press_chord("Ctrl+Alt+T")?;
    // The window asks by itself; the player presses nothing for the first page.
    asked(played, TeamFinderQuery::Browse { after: None })?;
    played.reads("Page received")
}

fn asked(played: &mut Played, query: TeamFinderQuery) -> TestResult {
    assert_eq!(decode_query(&played.sent(QUERY)?).map_err(fault)?, query);
    Ok(())
}

fn row(
    leader_handle: u64,
    name: &str,
    levels: [u16; 2],
    occupied_slots: u16,
    target: TeamTarget,
) -> BrowseListing {
    BrowseListing {
        leader_handle,
        name: name.into(),
        listing: LeaderListing {
            min_level: levels[0],
            max_level: levels[1],
            vocation_mask: 15,
            slots: 5,
            free_slots: 5 - occupied_slots,
            party_members_join: false,
            timestamp: 0,
            target,
        },
        occupied_slots,
        status: MemberStatus::None,
    }
}

/// `project` (`dispatch-social`, `team_finder_members/projection.rs`): a full page of 100 rows
/// carries its last handle on, the last page none.
fn browse(after: Option<u64>, bero: MemberStatus) -> Result<Vec<u8>, String> {
    let high = [100, 200];
    let hunt = TeamTarget::Hunt { kind: 3, area: 7 };
    let (listings, next) = match after {
        None => {
            let mut listings = vec![
                row(1_000, "Knight Low", [8, 50], 1, TeamTarget::Boss(1)),
                row(ALVA, "Knight Alva", high, 1, TeamTarget::Boss(1)),
                BrowseListing {
                    status: bero,
                    ..row(BERO, "Knight Bero", high, 2, hunt)
                },
            ];
            for handle in (1..).take(MAX_PAGE_ENTRIES - listings.len()) {
                let name = format!("Mage {handle}");
                listings.push(row(handle, &name, high, 1, TeamTarget::Quest(9)));
            }
            let last = listings.last().map(|row| row.leader_handle);
            (listings, last)
        }
        Some(97) => (
            vec![
                row(3_000, "Mage Dana", high, 1, hunt),
                row(3_001, "Knight Cora", high, 1, hunt),
                row(3_002, "Knight Enno", high, 5, hunt),
            ],
            None,
        ),
        other => return Err(fault(other)),
    };
    encode_result(&TeamFinderResult::Browse { listings, next }).map_err(fault)
}

#[test]
fn a_filtered_team_is_applied_to_and_left_and_the_next_page_keeps_the_filter() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut bero = MemberStatus::None;
            let mut refused = false;
            let mut played = Played::new(size, &CAPABILITIES, &[], move |kind, payload| {
                match kind {
                    QUERY => match decode_query(payload).map_err(fault)? {
                        TeamFinderQuery::Browse { after } => {
                            browse(after, bero).map(Answer::accept)
                        }
                        other => Err(fault(other)),
                    },
                    // `apply_member_in_transaction` refuses, for one, a team without a slot.
                    MEMBER if !refused => {
                        refused = true;
                        Ok(Answer::reject(Vec::new()))
                    }
                    MEMBER => {
                        bero = match decode_member_action(payload).map_err(fault)? {
                            MemberAction::Request { .. } => MemberStatus::Pending,
                            MemberAction::Cancel { .. } => MemberStatus::None,
                        };
                        Ok(Answer::accept(Vec::new()))
                    }
                    other => Err(fault(other)),
                }
            })?;
            open(&mut played)?;

            fill(&mut played, Field::Name, "knight")?;
            fill(&mut played, Field::Level, "120")?;
            press(&mut played, "Search")?;
            let alva = "> Knight Alva — 100–200; 4 free; Boss #1; No application";
            let none = "Knight Bero — 100–200; 3 free; Hunt #3 in area #7; No application";
            lists(&mut played, " free; ", &[alva, none])?;

            let request = MemberAction::Request { leader: BERO };
            for answer in ["The server refused the request", CONFIRMED] {
                if answer != CONFIRMED {
                    press(&mut played, none)?;
                }
                press(&mut played, "Apply to team")?;
                let sent = decode_member_action(&played.sent(MEMBER)?).map_err(fault)?;
                assert_eq!(sent, request);
                played.reads(answer)?;
            }
            press(&mut played, "Refresh")?;
            asked(&mut played, TeamFinderQuery::Browse { after: None })?;
            let pending = "Knight Bero — 100–200; 3 free; Hunt #3 in area #7; Application pending";
            lists(&mut played, " free; ", &[alva, pending])?;
            press(&mut played, pending)?;
            press(&mut played, "Cancel application")?;
            let sent = decode_member_action(&played.sent(MEMBER)?).map_err(fault)?;
            assert_eq!(sent, MemberAction::Cancel { leader: BERO });
            played.reads(CONFIRMED)?;

            press(&mut played, "Refresh")?;
            asked(&mut played, TeamFinderQuery::Browse { after: None })?;
            lists(&mut played, " free; ", &[alva, none])?;
            press(&mut played, "Next page")?;
            asked(&mut played, TeamFinderQuery::Browse { after: Some(97) })?;
            let cora = "> Knight Cora — 100–200; 4 free; Hunt #3 in area #7; No application";
            let full = "Knight Enno — 100–200; 0 free; Hunt #3 in area #7; No application";
            lists(&mut played, " free; ", &[cora, full])?;
            holds(&mut played, Field::Name, "knight")?;
            holds(&mut played, Field::Level, "120")?;

            // Each press ticks or unticks one box.
            press(&mut played, "Open slots only")?;
            lists(&mut played, " free; ", &[cora])?;
            press(&mut played, "Boss")?;
            lists(&mut played, " free; ", &[cora])?;
            press(&mut played, "Hunt")?;
            played.reads("No teams match on this page. Adjust filters or browse the next page.")?;
            lists(&mut played, " free; ", &[])?;
            press(&mut played, "Hunt")?;
            lists(&mut played, " free; ", &[cora])?;
            assert!(played.unread(QUERY).is_empty(), "a filter asked the server");
            assert!(played.unread(MEMBER).is_empty());
        }
        Ok(())
    })
}

/// The listing typed below.
const LISTING: LeaderListing = LeaderListing {
    min_level: 100,
    max_level: 200,
    vocation_mask: 15,
    slots: 5,
    free_slots: 4,
    party_members_join: true,
    timestamp: 0,
    target: TeamTarget::Hunt { kind: 3, area: 7 },
};

/// `applicants_in_transaction` (`durability/team_finder/query.rs`): nothing without a listing,
/// else the leader first and the applicants after.
fn applicants(
    listing: Option<LeaderListing>,
    [first, second]: [MemberStatus; 2],
) -> Result<Vec<u8>, String> {
    let member = |handle, name: &str, status| Applicant {
        handle,
        name: name.into(),
        level: 120,
        vocation: 1,
        status,
    };
    let accepted = [first, second].map(|status| u16::from(status == MemberStatus::Accepted));
    encode_result(&TeamFinderResult::Applicants {
        listing,
        occupied_slots: listing.map_or(0, |_| accepted.iter().sum::<u16>().max(1)),
        members: listing.map_or_else(Vec::new, |_| {
            vec![
                member(LEADER, "Knight", MemberStatus::Accepted),
                member(PENDING, "Alva", first),
                member(PEER, "Bero", second),
            ]
        }),
        next: None,
    })
    .map_err(fault)
}

/// Reads the applicants again; the list then shows exactly these rows.
fn refresh(played: &mut Played, rows: &[&str]) -> TestResult {
    press(played, "Refresh")?;
    asked(played, TeamFinderQuery::Applicants { after: None })?;
    lists(played, " — level ", rows)
}

fn decides(played: &mut Played, button: &str, action: LeaderAction) -> TestResult {
    press(played, button)?;
    let sent = decode_leader_action(&played.sent(DECIDE)?).map_err(fault)?;
    assert_eq!(sent, action);
    played.reads(CONFIRMED)
}

#[test]
fn a_leader_publishes_the_typed_team_and_accepts_the_second_applicant() -> TestResult {
    scenario(|| {
        let mut listing = None;
        let mut status = [MemberStatus::Pending; 2];
        let mut premium = false;
        let mut played = Played::new(SIZES[1], &CAPABILITIES, &[], move |kind, payload| {
            match kind {
                QUERY => {
                    return match decode_query(payload).map_err(fault)? {
                        TeamFinderQuery::Browse { after } => browse(after, MemberStatus::None),
                        TeamFinderQuery::Applicants { .. } => applicants(listing, status),
                    }
                    .map(Answer::accept);
                }
                // `team_finder_leader.rs` (`dispatch-social`) refuses a leader without Premium.
                UPSERT if !premium => {
                    premium = true;
                    return Ok(Answer::reject(Vec::new()));
                }
                UPSERT => listing = Some(decode_upsert(payload).map_err(fault)?),
                REMOVE => listing = None,
                DECIDE => match decode_leader_action(payload).map_err(fault)? {
                    LeaderAction::Accept { member: PEER } => status[1] = MemberStatus::Accepted,
                    LeaderAction::Deny { member: PENDING } => status[0] = MemberStatus::Denied,
                    other => return Err(fault(other)),
                },
                other => return Err(fault(other)),
            }
            Ok(Answer::accept(Vec::new()))
        })?;
        open(&mut played)?;
        press(&mut played, "Manage Team")?;
        asked(&mut played, TeamFinderQuery::Applicants { after: None })?;
        played.reads("No applicants on this page.")?;

        let typed = ["100", "200", "15", "5", "4", "1", "2", "3", "7"];
        for (index, text) in typed.into_iter().enumerate() {
            fill(&mut played, Field::Listing(index), text)?;
        }
        for answer in ["The server refused the request", "Advertisement confirmed"] {
            press(&mut played, "Publish listing")?;
            let sent = decode_upsert(&played.sent(UPSERT)?).map_err(fault)?;
            assert_eq!(sent, LISTING);
            played.reads(answer)?;
            for (index, text) in typed.into_iter().enumerate() {
                holds(&mut played, Field::Listing(index), text)?;
            }
        }

        let leader = "> Knight — level 120; Accepted into the team";
        let alva = "Alva — level 120; Application pending";
        let bero = "Bero — level 120; Application pending";
        refresh(&mut played, &[leader, alva, bero])?;
        press(&mut played, bero)?;
        decides(&mut played, "Accept", LeaderAction::Accept { member: PEER })?;
        lists(&mut played, " — level ", &[])?;

        let bero = "Bero — level 120; Accepted into the team";
        refresh(&mut played, &[leader, alva, bero])?;
        press(&mut played, alva)?;
        decides(
            &mut played,
            "Decline",
            LeaderAction::Deny { member: PENDING },
        )?;
        let alva = "Alva — level 120; Application declined";
        refresh(&mut played, &[leader, alva, bero])?;

        press(&mut played, "Remove listing")?;
        assert_eq!(played.sent(REMOVE)?, Vec::<u8>::new());
        for index in 0..typed.len() {
            holds(&mut played, Field::Listing(index), "")?;
        }
        refresh(&mut played, &[])?;
        played.reads("No applicants on this page.")?;
        assert!(
            played.unread(DECIDE).is_empty(),
            "a decision went out twice"
        );
        assert!(played.unread(UPSERT).is_empty(), "a listing went out twice");
        Ok(())
    })
}
