use super::*;
use bevy::ui_widgets::ValueChange;
use oteryn_client_runtime::{charm_progression as progression, raw_feature::GatedCommandResult};
#[test]
fn confirmed_bestiary_stage_changes_trigger_only_the_selected_capture()
-> Result<(), Box<dyn std::error::Error>> {
    for (id, expected) in [
        ("screenshots.bestiary-unlock", &[1, 2][..]),
        ("screenshots.bestiary-complete", &[3][..]),
        ("screenshots.bestiary-unlock", &[2][..]),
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
        let (link, mut receiver, outbox) = crate::play::play_channel();
        outbox.bevy_bestiary_initialize();
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.apply(true);
        let start = std::time::Instant::now();
        for (i, kills) in [0, 10, 20, 30, 30].into_iter().enumerate() {
            let now = start + std::time::Duration::from_secs(4 * i as u64);
            if expected == [2] && i == 1 {
                owner.settings.preferences.screenshots.automatic_disabled = true;
                owner.settings.prepare_screenshots(now, Some(&link));
                owner.settings.preferences.screenshots.automatic_disabled = false;
            }
            owner.settings.prepare_screenshots(now, Some(&link));
            let crate::combat_input::PlayCommand::Feature(query) = receiver.try_recv()? else {
                return Err("missing bestiary request".into());
            };
            link.charm_progression_edit(0, "17".into());
            assert_eq!(
                link.charm_progression_panel().fields[0],
                "17",
                "background capture must not discard a player's edit"
            );
            outbox.bevy_bestiary_result(
                &query,
                &GatedCommandResult {
                    command_id: i as u64 + 1,
                    server_sequence: i as u64 + 1,
                    status: oteryn_session::CommandStatus::Accepted,
                    payload: progression::encode_charm_progression_reply(
                        &progression::CharmProgressionReply {
                            totals: None,
                            outcome: progression::CharmProgressionOutcome::Query,
                            fee_gold: 0,
                            bestiary: if kills == 0 {
                                vec![]
                            } else {
                                vec![progression::bestiary::BestiaryRaceProgress {
                                    race: 9_u32.try_into()?,
                                    kill_count: kills,
                                    kill_thresholds: [10, 20, 30],
                                }]
                            },
                            charms: Default::default(),
                        },
                    )
                    .map_err(|e| format!("{e:?}"))?,
                },
            );
            assert_eq!(
                matches!(
                    owner.settings.prepare_screenshots(now, Some(&link)),
                    crate::play::screenshot::CaptureAction::Save
                ),
                expected.contains(&i),
                "{id} at {kills} kills"
            );
            owner.settings.cancel_screenshot();
        }
    }
    Ok(())
}
