//! The Raid schedule window: the last raid, a refusal and the switch of the announcements.
use super::{super::services::picks::tab, captioned, press, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::raid_schedule::{
    CAPABILITY_RAID_SCHEDULE_V1, COMMAND_TYPE_RAID_SCHEDULE_QUERY, COMMAND_TYPE_RAID_SUBSCRIBE,
    RaidScheduleState, decode_raid_subscribe, encode_raid_schedule_state,
};
use oteryn_session::test_support::wire::{DomainSnapshot, zones_nologout};

const DISABLE: &str = "Disable raid announcements";
const ENABLE: &str = "Enable raid announcements";
const REFUSED: &str = "The server refused the request";

#[test]
fn the_raid_window_refreshes_and_switches_the_announcements() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let messages = DomainSnapshot {
                domain_id: zones_nologout::STATE_DOMAIN_SERVER_MESSAGES,
                revision: 0,
                snapshot_type: 1,
                payload: zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
            };
            let capabilities = [92, CAPABILITY_RAID_SCHEDULE_V1];
            // `raid_schedule::dispatch` (`gameplay/dispatch`) rejects a command without a lease,
            // which the first command of each kind meets here.
            let mut met = Vec::new();
            let mut played =
                Played::new(size, &capabilities, &[messages], move |kind, payload| {
                    if !met.contains(&kind) {
                        met.push(kind);
                        return Ok(Answer::reject(Vec::new()));
                    }
                    match kind {
                        COMMAND_TYPE_RAID_SCHEDULE_QUERY => {
                            encode_raid_schedule_state(&RaidScheduleState {
                                raid_key: "raid:badger".into(),
                                running: true,
                                committed_steps: 1,
                                active_creatures: 2,
                            })
                            .map(Answer::accept)
                            .map_err(fault)
                        }
                        COMMAND_TYPE_RAID_SUBSCRIBE => decode_raid_subscribe(payload)
                            .map(|enabled| Answer::accept(vec![u8::from(enabled)]))
                            .map_err(fault),
                        _ => Err("no raid command".into()),
                    }
                })?;
            played.client.wait("the raids of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.raid_schedule_panel().selected)
            })?;
            played.client.press_chord("Ctrl+Alt+K")?;
            reads(&mut played.client, "Raid schedule")?;

            press(&mut played.client, "Refresh")?;
            let none: [u8; 0] = [];
            assert_eq!(played.sent(COMMAND_TYPE_RAID_SCHEDULE_QUERY)?, none);
            reads(&mut played.client, REFUSED)?;
            press(&mut played.client, "Refresh")?;
            assert_eq!(played.sent(COMMAND_TYPE_RAID_SCHEDULE_QUERY)?, none);
            for line in [
                "raid:badger | Running",
                "Committed steps: 1 | Active creatures: 2",
                "Raid schedule updated",
            ] {
                reads(&mut played.client, line)?;
            }

            // A refused switch leaves the announcements on.
            press(&mut played.client, DISABLE)?;
            assert_eq!(played.sent(COMMAND_TYPE_RAID_SUBSCRIBE)?, [0]);
            reads(&mut played.client, REFUSED)?;
            for (button, asked, next) in [(DISABLE, 0, ENABLE), (ENABLE, 1, DISABLE)] {
                press(&mut played.client, button)?;
                assert_eq!(played.sent(COMMAND_TYPE_RAID_SUBSCRIBE)?, [asked]);
                played.client.wait(next, |app| {
                    captioned(app, next).is_some() && captioned(app, button).is_none()
                })?;
            }
            for kind in [
                COMMAND_TYPE_RAID_SCHEDULE_QUERY,
                COMMAND_TYPE_RAID_SUBSCRIBE,
            ] {
                assert!(played.unread(kind).is_empty(), "{kind}");
            }
            // The other events stand on their own tabs, also where the session has none.
            tab(&mut played.client, "World events")?;
            reads(
                &mut played.client,
                "World events unavailable in this session",
            )?;
            tab(&mut played.client, "Daily boost")?;
            reads(&mut played.client, "Unavailable")?;
            tab(&mut played.client, "Raid schedule")?;
            reads(&mut played.client, "raid:badger | Running")?;
        }
        Ok(())
    })
}
