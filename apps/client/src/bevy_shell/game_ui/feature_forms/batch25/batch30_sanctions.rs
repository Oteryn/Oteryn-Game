//! The Rule Violation Record: what the server recorded, over a real session.
use super::{fits, pick, press, reads, shows};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch23_answers::{join, toolbar},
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

const BAN: &str =
    "Account ban | Account | Active | 2023-11-14 22:13:20 UTC | 2100-01-01 00:00:00 UTC";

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
            SanctionEntry {
                reason: "Shouting".into(),
                ..entry(
                    SanctionKind::Mute,
                    1_500_000_000_000,
                    Some(1_500_086_400_000),
                )
            },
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
            shows(
                &mut played.client,
                &[
                    "Reason: Spamming",
                    BAN,
                    "Character ban | This character | Revoked | 2020-09-13 12:26:40 UTC | \
                     Permanent",
                    "Mute | This character | Expired | 2017-07-14 02:40:00 UTC | \
                     2017-07-15 02:40:00 UTC",
                ],
            )?;
            fits(&mut played.client, 640.)?;
            pick(&mut played.client, "Mute")?;
            reads(&mut played.client, "Reason: Shouting")?;

            // A refused refresh says so and keeps the record that was read.
            press(&mut played.client, "Refresh")?;
            reads(&mut played.client, "The server refused the sanction record")?;
            shows(&mut played.client, &[BAN])?;
            press(&mut played.client, "Refresh")?;
            reads(&mut played.client, "No sanctions on record")?;
            // The query names nobody: the server answers for the session's own character.
            assert_eq!(
                played.sent(COMMAND_TYPE_SANCTION_RECORD_QUERY),
                vec![Vec::<u8>::new(); 3]
            );
        }
        Ok(())
    })
}
