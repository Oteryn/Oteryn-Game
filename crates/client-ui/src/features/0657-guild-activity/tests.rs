use super::*;
use crate::guild::{Intent, apply_result, panel_text, request};
use oteryn_client_runtime::guild::{GuildReply, guild};

fn panel() -> GuildPanel {
    GuildPanel {
        selected: true,
        own: Some(guild::GuildSummary {
            guild: [1; 16],
            name: "Knights".into(),
            state: 1,
            revision: 3,
            own_rank: 3,
            title: String::new(),
            message: String::new(),
            ranks: vec!["Leader".into(), "Vice Leader".into(), "Member".into()],
        }),
        activity: GuildActivity {
            selected: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn entry(kind: ActivityKind) -> ActivityEntry {
    ActivityEntry {
        occurred_at_ms: 86_400_000,
        event: [2; 16],
        kind,
        actor: "Ada".into(),
        target: "Bryn".into(),
        previous_rank: Some(3),
        rank: Some(2),
    }
}

fn cursor(at: u64) -> ActivityCursor {
    ActivityCursor {
        guild: [1; 16],
        occurred_at_ms: at,
        event: [2; 16],
    }
}

fn reply(before: Option<ActivityCursor>, page: Option<ActivityPage>) -> GuildReply {
    GuildReply::Activity {
        before,
        result: page,
    }
}

fn page(kind: ActivityKind, next: Option<ActivityCursor>) -> ActivityPage {
    ActivityPage {
        guild: [1; 16],
        entries: vec![entry(kind)],
        next,
    }
}

#[test]
fn activity_needs_the_capability_a_guild_and_a_following_page() {
    let mut legacy = panel();
    legacy.activity.selected = false;
    assert_eq!(request(&mut legacy, Intent::Activity), None);
    assert_eq!(
        legacy.feedback.as_deref(),
        Some("Guild activity is unavailable in this session")
    );
    let mut guildless = panel();
    guildless.own = None;
    assert_eq!(request(&mut guildless, Intent::Activity), None);
    assert_eq!(
        guildless.feedback.as_deref(),
        Some("You are not in a guild")
    );
    let mut panel = panel();
    assert_eq!(request(&mut panel, Intent::MoreActivity), None);
    assert_eq!(
        panel.feedback.as_deref(),
        Some("There is no older guild activity to show")
    );
    assert!(!panel.pending);
    assert_eq!(
        request(&mut panel, Intent::Activity),
        Some(GuildCommand::Activity(ActivityQuery {
            guild: [1; 16],
            before: None
        }))
    );
    assert!(panel.pending);
    assert_eq!(request(&mut panel, Intent::Activity), None);
}

#[test]
fn pages_extend_in_order_and_a_new_first_page_starts_over() {
    let mut panel = panel();
    apply_result(
        &mut panel,
        &reply(None, Some(page(ActivityKind::Joined, Some(cursor(5))))),
    );
    // A page that continues another cursor is not mixed in.
    apply_result(
        &mut panel,
        &reply(Some(cursor(9)), Some(page(ActivityKind::Disbanded, None))),
    );
    assert_eq!(panel.activity.next, Some(cursor(5)));
    apply_result(
        &mut panel,
        &reply(Some(cursor(5)), Some(page(ActivityKind::Founded, None))),
    );
    let text = panel_text(&panel);
    let joined = text.find("1970-01-02 00:00:00 UTC — Bryn joined the guild");
    let founded = text.find("Ada founded the guild");
    assert!(joined.is_some() && joined < founded, "{text}");
    assert!(!text.contains("Disbanded"));
    apply_result(
        &mut panel,
        &reply(None, Some(page(ActivityKind::Left, None))),
    );
    assert_eq!(panel.activity.entries.as_ref().map(Vec::len), Some(1));
    // A refusal keeps the list and says so.
    apply_result(&mut panel, &reply(None, None));
    assert!(panel.feedback.is_some());
    assert_eq!(panel.activity.entries.as_ref().map(Vec::len), Some(1));
}

#[test]
fn another_guild_drops_the_history() {
    let mut panel = panel();
    apply_result(
        &mut panel,
        &reply(None, Some(page(ActivityKind::Joined, Some(cursor(5))))),
    );
    apply_result(
        &mut panel,
        &GuildReply::Query {
            status: oteryn_client_runtime::guild::CommandStatus::Accepted,
            result: Some(guild::GuildQueryResult::Own(None)),
        },
    );
    assert_eq!(panel.activity.entries, None);
    assert_eq!(panel.activity.next, None);
    // A late page of the former guild changes nothing.
    apply_result(
        &mut panel,
        &reply(None, Some(page(ActivityKind::Joined, None))),
    );
    assert_eq!(panel.activity.entries, None);
}

#[test]
fn every_kind_names_who_did_what() {
    let ranks = ["Leader".to_owned(), "Vice".to_owned()];
    for (kind, expected) in [
        (ActivityKind::Invited, "Ada invited Bryn"),
        (
            ActivityKind::RevokedInvitation,
            "Ada withdrew the invitation of Bryn",
        ),
        (ActivityKind::Joined, "Bryn joined the guild"),
        (ActivityKind::Left, "Bryn left the guild"),
        (ActivityKind::Excluded, "Ada excluded Bryn"),
        (ActivityKind::Founded, "Ada founded the guild"),
        // A level the guild no longer names shows its number.
        (
            ActivityKind::RankChanged,
            "Ada changed the rank of Bryn from 3 to Vice",
        ),
        (
            ActivityKind::LeadershipTransferred,
            "Ada passed the leadership to Bryn",
        ),
        (
            ActivityKind::DeclinedInvitation,
            "Bryn declined the invitation",
        ),
        (ActivityKind::Disbanded, "Ada disbanded the guild"),
    ] {
        assert_eq!(entry_text(&entry(kind), &ranks), expected);
    }
}

#[test]
fn the_kept_history_is_bounded() {
    let mut panel = panel();
    let full = |next| ActivityPage {
        entries: vec![entry(ActivityKind::Joined); 30],
        ..page(ActivityKind::Joined, Some(cursor(next)))
    };
    apply_result(&mut panel, &reply(None, Some(full(100))));
    let mut pages = 1;
    while let Some(before) = panel.activity.next {
        pages += 1;
        assert!(pages <= 10, "the history grows without a bound");
        let next = full(before.occurred_at_ms - 1);
        apply_result(&mut panel, &reply(Some(before), Some(next)));
    }
    assert_eq!(pages, 10);
    assert_eq!(panel.activity.entries.as_ref().map(Vec::len), Some(300));
    assert_eq!(request(&mut panel, Intent::MoreActivity), None);
    assert!(!panel_text(&panel).contains("Older guild activity"));
}
