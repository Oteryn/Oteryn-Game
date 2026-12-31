
use super::*;
use bevy::ui_widgets::ValueChange;
use oteryn_client_runtime::{
    boss_encounter,
    boss_rewards::{BossRewardsReply, BossRewardsResponse, boss_rewards},
    raw_feature::GatedCommandResult,
};
use oteryn_session::CommandStatus;
#[test]
fn boss_defeat_and_reward_treasure_require_their_own_accepted_receipts()
-> Result<(), Box<dyn std::error::Error>> {
    for (id, boss) in [
        ("screenshots.boss", true),
        ("screenshots.reward_chest", false),
    ] {
        let mut app = super::super::tests::app(Page::Screenshots, None)?;
        let checkbox = app
            .world_mut()
            .spawn(Control::Check(id))
            .observe(super::super::toggle)
            .id();
        app.world_mut().trigger(ValueChange {
            source: checkbox,
            value: true,
            is_final: true,
        });
        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.bevy_bosstiary_initialize();
        let now = std::time::Instant::now();
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.apply(true);
        owner.settings.prepare_screenshots(now, Some(&link));
        use oteryn_client_runtime::cyclopedia_tracker::{
            TrackerEntry, TrackerSnapshot, encode_domain_snapshot,
        };
        let mut seen = false;
        for kills in [0, 1, 1] {
            let payload = encode_domain_snapshot(
                &TrackerSnapshot {
                    boss: false,
                    entries: vec![],
                },
                &TrackerSnapshot {
                    boss: true,
                    entries: vec![TrackerEntry {
                        creature_key: "oteryn:boss.test".into(),
                        kill_count: kills,
                        thresholds: [5, 25, 250],
                        completed: false,
                    }],
                },
            )
            .ok_or("snapshot")?;
            outbox.bevy_cyclopedia_tracker_push(payload);
            let save = matches!(
                owner.settings.prepare_screenshots(now, Some(&link)),
                crate::play::screenshot::CaptureAction::Save
            );
            assert_eq!(save, boss && kills == 1 && !seen);
            seen |= kills == 1;
            owner.settings.cancel_screenshot();
        }
        if boss {
            // Tracker pushes can arrive while the first full Bosstiary scan is in flight.
            let crate::combat_input::PlayCommand::Feature(query) = commands.try_recv()? else {
                return Err("initial Bosstiary scan".into());
            };
            assert_eq!(query.kind, boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS);
            use oteryn_protocol_oteryn::boss_encounter::{
                BosstiaryProgressEntry, encode_bosstiary_list,
            };
            outbox.bevy_bosstiary_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: encode_bosstiary_list(
                    0,
                    &[],
                    false,
                    &[BosstiaryProgressEntry {
                        boss_key: "oteryn:boss.test".into(),
                        kill_count: 1,
                    }],
                    0,
                    false,
                )
                .map_err(|e| format!("{e:?}"))?,
            });
            assert!(!matches!(
                owner.settings.prepare_screenshots(now, Some(&link)),
                crate::play::screenshot::CaptureAction::Save
            ));
        }
        link.boss_encounter_edit(0, "oteryn:boss.test".into());
        link.boss_encounter_request(oteryn_client_ui::boss_encounter::Intent::Defeated);
        assert!(
            matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Feature(command) if command.kind == boss_encounter::COMMAND_TYPE_BOSS_DEFEATED)
        );
        let mut handoff = [1; 16];
        handoff[6] = 0x70;
        handoff[8] = 0x80;
        outbox.bevy_bosstiary_result(&GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: oteryn_protocol_oteryn::boss_encounter::encode_boss_activity_reply(
                &boss_encounter::BossActivityReply::Accepted {
                    handoff,
                    deadline_unix_ms: None,
                },
            )
            .map_err(|e| format!("{e:?}"))?,
        });
        assert!(!matches!(
            owner.settings.prepare_screenshots(now, Some(&link)),
            crate::play::screenshot::CaptureAction::Save
        ));
        owner.settings.cancel_screenshot();
        for status in [CommandStatus::DuplicateReplay, CommandStatus::Accepted] {
            outbox.bevy_boss_rewards_result(&BossRewardsResponse {
                item_names: Default::default(),
                status,
                reply: Some(BossRewardsReply::Collect(boss_rewards::CollectReply {
                    status: boss_rewards::BossRewardStatus::Ok,
                    moved: 2,
                    remaining: 0,
                })),
            });
            assert_eq!(
                matches!(
                    owner.settings.prepare_screenshots(now, Some(&link)),
                    crate::play::screenshot::CaptureAction::Save
                ),
                !boss && status == CommandStatus::Accepted
            );
            owner.settings.cancel_screenshot();
        }
    }
    Ok(())
}
