//! The Guild window's second roster page and its member activity, page by page.
use super::{
    guild::{GUILD, KNIGHT, REVISION},
    id, press, reads, window,
};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
        texts,
    },
};
use oteryn_protocol_oteryn::guild::{
    CAPABILITY_GUILD_V1, COMMAND_TYPE_GUILD_QUERY, GuildMember, GuildQuery, GuildQueryResult,
    GuildRosterCursor, GuildSummary,
    activity::{
        self, ACTIVITY_PAGE_ENTRIES, ActivityCursor, ActivityEntry, ActivityKind, ActivityPage,
        ActivityQuery, CAPABILITY_GUILD_ACTIVITY_V1,
    },
    decode_guild_query, encode_guild_query, encode_guild_query_result,
};

/// The rank of every member but the leader.
const MEMBER: u8 = 3;
/// 16 November 2025, 08:00 UTC.
const LAST_EVENT_MS: u64 = 1_763_280_000_000;

/// A name of its own for each number up to 675.
fn rider(number: u8) -> String {
    let letter = |value: u8| char::from(b'a' + value % 26);
    format!("Rider {}{}", letter(number / 26), letter(number))
}

fn member(character: [u8; 16], name: String, level: u8) -> GuildMember {
    GuildMember {
        character,
        name,
        level,
        title: String::new(),
        channel: None,
    }
}

/// The leader and 99 members: a full page, which ends at the member with this id.
const PAGE_END: GuildRosterCursor = GuildRosterCursor {
    guild: GUILD,
    level: MEMBER,
    character: id(110),
};

fn roster(after: Option<GuildRosterCursor>) -> Result<GuildQueryResult, String> {
    let (members, next) = match after {
        None => (
            std::iter::once(member(KNIGHT, "Knight".into(), 1))
                .chain((12..=110).map(|number| member(id(number), rider(number), MEMBER)))
                .collect(),
            Some(PAGE_END),
        ),
        Some(PAGE_END) => (
            vec![
                member(id(111), "Yvette".into(), MEMBER),
                member(id(112), "Zora".into(), MEMBER),
            ],
            None,
        ),
        Some(other) => return Err(fault(other)),
    };
    Ok(GuildQueryResult::Roster {
        guild: GUILD,
        revision: REVISION,
        members,
        next,
    })
}

/// One event a minute, the newest first; event 32 is the last one of the guild's 32.
fn event(number: u8) -> ActivityEntry {
    ActivityEntry {
        occurred_at_ms: LAST_EVENT_MS - u64::from(32 - number) * 60_000,
        event: id(number),
        kind: ActivityKind::Joined,
        actor: rider(number),
        target: rider(number),
        previous_rank: None,
        rank: None,
    }
}

fn activity_page(query: &ActivityQuery) -> Result<ActivityPage, String> {
    // A full page: only that one names a next page.
    let first: Vec<_> = (3..=32)
        .rev()
        .map(event)
        .take(ACTIVITY_PAGE_ENTRIES)
        .collect();
    let end = cursor(&event(3));
    let (entries, next) = match query.before {
        None => (first, Some(end)),
        Some(before) if before == end => (vec![event(2), event(1)], None),
        Some(other) => return Err(fault(other)),
    };
    Ok(ActivityPage {
        guild: GUILD,
        entries,
        next,
    })
}

fn cursor(entry: &ActivityEntry) -> ActivityCursor {
    ActivityCursor {
        guild: GUILD,
        occurred_at_ms: entry.occurred_at_ms,
        event: entry.event,
    }
}

/// `query_guild` and its activity section (`dispatch-social`, `guild_intent.rs`). It refuses the
/// first query for a following page of each kind, without a payload.
fn opened(size: [u32; 2]) -> TestResult<Played> {
    let mut refused = [false; 2];
    let mut played = Played::new(
        size,
        &[6, CAPABILITY_GUILD_V1, CAPABILITY_GUILD_ACTIVITY_V1],
        &[],
        move |kind, payload| {
            if kind != COMMAND_TYPE_GUILD_QUERY {
                return Err("no guild query".into());
            }
            if activity::is_activity(payload) {
                let query = activity::decode_activity_query(payload).map_err(fault)?;
                if query.before.is_some() && !std::mem::replace(&mut refused[1], true) {
                    return Ok(Answer::reject(Vec::new()));
                }
                return activity::encode_activity_page(&activity_page(&query)?)
                    .map(Answer::accept)
                    .map_err(fault);
            }
            let result = match decode_guild_query(payload).map_err(fault)? {
                GuildQuery::Own => GuildQueryResult::Own(Some(GuildSummary {
                    guild: GUILD,
                    name: "Red Rose".into(),
                    state: 1,
                    revision: REVISION,
                    own_rank: 1,
                    title: String::new(),
                    message: String::new(),
                    ranks: vec!["Leader".into(), "Vice".into(), "Member".into()],
                })),
                GuildQuery::Invitations => GuildQueryResult::Invitations(Vec::new()),
                GuildQuery::Roster { after, .. } => {
                    if after.is_some() && !std::mem::replace(&mut refused[0], true) {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    roster(after)?
                }
            };
            encode_guild_query_result(&result)
                .map(Answer::accept)
                .map_err(fault)
        },
    )?;
    played.client.wait("the guild of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.guild_panel().selected)
    })?;
    played.client.press_own_key("0040-guild-open")?;
    reads(&mut played.client, "Roster (100):")?;
    Ok(played)
}

/// The window sent exactly this query since its last answer, and no second one.
fn sent(played: &mut Played, expected: &[u8]) -> TestResult {
    assert_eq!(played.sent(COMMAND_TYPE_GUILD_QUERY)?, expected);
    assert!(played.unread(COMMAND_TYPE_GUILD_QUERY).is_empty());
    Ok(())
}

/// Leaves the queries that opened the window behind.
fn opening_queries_read(played: &mut Played) -> TestResult {
    while !played.unread(COMMAND_TYPE_GUILD_QUERY).is_empty() {
        played.sent(COMMAND_TYPE_GUILD_QUERY)?;
    }
    Ok(())
}

fn shown(client: &mut Client) -> TestResult<String> {
    let root = window(&mut client.app).ok_or("the guild window")?;
    Ok(texts(client.app.world(), root))
}

#[test]
fn more_asks_for_the_page_after_the_last_member_and_shows_its_rows() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            // The list draws the rows in view; the first of the riders is one of them.
            let first = format!("{}\nMember", rider(12));
            reads(&mut played.client, &first)?;
            opening_queries_read(&mut played)?;
            let more = encode_guild_query(&GuildQuery::Roster {
                guild: GUILD,
                after: Some(PAGE_END),
            })
            .map_err(fault)?;

            press(&mut played.client, "More")?;
            sent(&mut played, &more)?;
            reads(&mut played.client, "Guild request refused by the server")?;
            assert!(shown(&mut played.client)?.contains(&first));

            press(&mut played.client, "More")?;
            sent(&mut played, &more)?;
            reads(&mut played.client, "Yvette\nMember\nZora\nMember")?;
            reads(&mut played.client, "Roster (2):")?;
            assert!(!shown(&mut played.client)?.contains("Rider"));
            assert!(!shown(&mut played.client)?.contains("refused"));
        }
        Ok(())
    })
}

#[test]
fn more_activity_adds_the_older_page_below_the_newest_one() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            opening_queries_read(&mut played)?;
            let query = |before| {
                activity::encode_activity_query(&ActivityQuery {
                    guild: GUILD,
                    before,
                })
                .map_err(fault)
            };
            let older = query(Some(cursor(&event(3))))?;
            let line = |number| format!("{} joined the guild", rider(number));

            press(&mut played.client, "Activity")?;
            sent(&mut played, &query(None)?)?;
            reads(&mut played.client, "Guild activity (30):")?;
            reads(&mut played.client, &line(32))?;
            reads(&mut played.client, "Older guild activity is available")?;
            assert!(!shown(&mut played.client)?.contains(&line(2)));

            press(&mut played.client, "More activity")?;
            sent(&mut played, &older)?;
            reads(&mut played.client, "Guild request refused by the server")?;
            reads(&mut played.client, "Guild activity (30):")?;

            press(&mut played.client, "More activity")?;
            sent(&mut played, &older)?;
            reads(&mut played.client, "Guild activity (32):")?;
            let text = shown(&mut played.client)?;
            let at = |number| {
                text.find(&line(number))
                    .ok_or_else(|| format!("event {number}"))
            };
            assert!(at(32)? < at(3)? && at(3)? < at(2)? && at(2)? < at(1)?);
            assert!(!text.contains("Older guild activity is available"));

            // The history is complete: the button says so and asks nothing.
            press(&mut played.client, "More activity")?;
            reads(
                &mut played.client,
                "There is no older guild activity to show",
            )?;
            assert!(played.unread(COMMAND_TYPE_GUILD_QUERY).is_empty());
        }
        Ok(())
    })
}
