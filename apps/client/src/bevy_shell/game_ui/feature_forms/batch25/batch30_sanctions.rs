//! The Rule Violation Record: what the server recorded, over a real session.
use super::{press, window};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        batch23_answers::{join, toolbar},
        texts,
    },
};
use oteryn_session::sanction_record::{
    CAPABILITY_SANCTION_RECORD_V1, COMMAND_TYPE_SANCTION_RECORD_QUERY, SanctionEntry, SanctionKind,
    SanctionRecord, encode_reply,
};
use std::collections::VecDeque;

/// 2100-01-01 00:00:00 UTC.
const FAR_END: i64 = 4_102_444_800_000;

fn entry(kind: SanctionKind, starts_at_ms: i64, ends_at_ms: Option<i64>) -> SanctionEntry {
    SanctionEntry {
        kind,
        character_scope: kind != SanctionKind::AccountBan,
        revoked: false,
        reason_code: 3,
        starts_at_ms,
        ends_at_ms,
        reason: "Spamming".into(),
    }
}

/// Waits until the window reads these lines one after another.
fn reads_lines(client: &mut Client, lines: &[&str]) -> TestResult {
    let wanted = lines.join("\n");
    let mut last = String::new();
    client
        .wait("the record in the window", |app| {
            last = window(app)
                .map(|root| texts(app.world(), root).replace("\r\n", "\n"))
                .unwrap_or_default();
            last.contains(&wanted)
        })
        .map_err(|error| format!("{error}: {wanted:?} is not in\n{last}").into())
}

const BAN: [&str; 4] = [
    "Account ban — Account — Active",
    "Reason: Spamming",
    "Start: 2023-11-14 22:13:20 UTC",
    "End: 2100-01-01 00:00:00 UTC",
];

#[test]
fn the_record_shows_an_active_ban_with_its_end_and_what_is_over() -> TestResult {
    // `encode_own_record` in `durability/sanction_record.rs`: the newest decision first.
    let record = encode_reply(&SanctionRecord {
        more: false,
        entries: vec![
            entry(SanctionKind::AccountBan, 1_700_000_000_000, Some(FAR_END)),
            SanctionEntry {
                revoked: true,
                ..entry(SanctionKind::CharacterBan, 1_600_000_000_000, None)
            },
            entry(
                SanctionKind::Mute,
                1_500_000_000_000,
                Some(1_500_086_400_000),
            ),
        ],
    })
    .ok_or("the record")?;
    scenario(move || {
        for size in SIZES {
            // The first read is answered, the second refused, the third finds nothing.
            let nothing = encode_reply(&SanctionRecord {
                more: false,
                entries: Vec::new(),
            })
            .ok_or("the empty record")?;
            let mut replies = VecDeque::from([Some(record.clone()), None, Some(nothing)]);
            let mut played = join(size, &[6, CAPABILITY_SANCTION_RECORD_V1], &[], "sanctions")?
                .answered(move |kind, _| {
                    (kind == COMMAND_TYPE_SANCTION_RECORD_QUERY)
                        .then(|| replies.pop_front().flatten())
                        .flatten()
                });
            played
                .client
                .click("Rule Violation Record", |app| toolbar(app, "sanctions"))?;
            reads_lines(&mut played.client, &BAN)?;
            reads_lines(
                &mut played.client,
                &[
                    "Character ban — This character — Revoked",
                    "Reason: Spamming",
                    "Start: 2020-09-13 12:26:40 UTC",
                    "End: Permanent",
                ],
            )?;
            reads_lines(
                &mut played.client,
                &[
                    "Mute — This character — Expired",
                    "Reason: Spamming",
                    "Start: 2017-07-14 02:40:00 UTC",
                    "End: 2017-07-15 02:40:00 UTC",
                ],
            )?;

            // A refused refresh says so and keeps the record that was read.
            press(&mut played.client, "Refresh")?;
            reads_lines(
                &mut played.client,
                &["The server refused the sanction record"],
            )?;
            reads_lines(&mut played.client, &BAN)?;
            press(&mut played.client, "Refresh")?;
            reads_lines(&mut played.client, &["No sanctions on record"])?;
            // The query names nobody: the server answers for the session's own character.
            assert_eq!(
                played.sent(COMMAND_TYPE_SANCTION_RECORD_QUERY),
                vec![Vec::<u8>::new(); 3]
            );
        }
        Ok(())
    })
}
