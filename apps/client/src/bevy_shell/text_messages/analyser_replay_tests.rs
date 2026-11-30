use super::*;
use oteryn_session::{
    CommandStatus, GatedCommandResult,
    analyser_catalogue::{ItemInfo, decode_request, encode_reply},
    analyser_transport::{AnalyserFact, AnalyserItemCount},
};
use std::num::{NonZeroU16, NonZeroU32};

#[test]
fn analyser_hud_keeps_bulk_replay_batches_visible_until_expiry() -> TestResult {
    let mut host = HostOwner::new(None)?;
    host.settings.preferences.game_window.loot_messages = false;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_analyser_initialize();
    link.analyser_auto_value("100");
    let rows = [
        (3031, "Gold coin", 1),
        (3035, "Platinum coin", 100),
        (3043, "Crystal coin", 10_000),
    ];
    let corpse = |(item, _, gold), race| -> Result<_, &'static str> {
        Ok(AnalyserFact::KillLoot {
            race: NonZeroU32::new(race),
            corpse_items: vec![AnalyserItemCount {
                item_type: NonZeroU32::new(item).ok_or("coin")?,
                count: NonZeroU16::MIN,
            }],
            gold,
        })
    };
    let mut facts = vec![corpse(rows[1], 1)?];
    facts.extend(vec![corpse(rows[2], 2)?; 128]);
    facts.extend(vec![corpse(rows[0], 3)?; 896]);
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: facts,
    })]);
    link.analyser_resolve_items();
    let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("catalogue command".into());
    };
    assert_eq!(decode_request(&command.payload)?, [3031, 3035, 3043]);
    outbox.bevy_analyser_catalogue_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_reply(&rows.map(|(item_type, name, coin_worth)| ItemInfo {
            item_type,
            name: name.into(),
            coin_worth,
        }))?,
    });

    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    let (mut app, _) = screen_app();
    app.insert_non_send(host).init_resource::<Time<Real>>();
    install(&mut app);
    app.update();
    let mut alerts = app
        .world_mut()
        .query_filtered::<&Text, With<TrackedDropAlert>>();
    let first = alerts.single(app.world())?.0.clone();
    assert_eq!(
        first.lines().next(),
        Some("Tracked drop: Platinum coin from Creature race #1")
    );
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_secs(1));
    app.update();
    assert_eq!(alerts.single(app.world())?.0, first);
    assert!(first.lines().count() <= 4);

    let crystal = "Tracked drop: Crystal coin from Creature race #2";
    let mut seen = first.lines().skip(1).count();
    let mut current = first;
    for _ in 0..128 {
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(visible_time(&current));
        app.update();
        current = alerts.single(app.world())?.0.clone();
        if current.is_empty() {
            break;
        }
        assert!(current.lines().all(|line| line == crystal));
        seen += current.lines().count();
    }
    assert!(current.is_empty());
    assert_eq!(seen, 128);
    Ok(())
}
