//! Two banner frames that the server sends at once.
use super::*;
use crate::bevy_shell::{
    click_harness::{TestResult, scenario},
    game_ui::live_client_tests::Server,
};
use oteryn_session::{
    achievement_notices::{
        AchievementEarned, AchievementWatermark, CAPABILITY_ACHIEVEMENT_NOTICES_V1,
        DELTA_TYPE_ACHIEVEMENT_EARNED_V1, SNAPSHOT_TYPE_ACHIEVEMENT_NOTICES_V1,
        STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, encode_achievement_earned,
    },
    test_support::wire::DomainSnapshot,
};
use std::time::Instant;

/// The text, the opacity and whether it is laid out, of every banner on the screen.
fn banners(app: &mut App) -> Vec<(String, f32, bool)> {
    let (text, alpha) = (tests::text(app), tests::alpha(app));
    let world = app.world_mut();
    world
        .query_filtered::<&Node, With<Banner>>()
        .iter(world)
        .map(|node| (text.clone(), alpha, node.display != Display::None))
        .collect()
}

/// OTClient's `infobanner.lua`: the paper opens in 360 ms, the words fade in for 400 ms, stay for
/// 3000 ms and fade out for 300 ms, the paper closes, and the next one in the queue starts then.
#[test]
fn two_banner_frames_at_once_are_shown_one_after_the_other() -> TestResult {
    scenario(|| {
        let (play, mut server) = Server::admit(
            &[6, CAPABILITY_ACHIEVEMENT_NOTICES_V1],
            &[DomainSnapshot {
                domain_id: STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
                revision: 0,
                snapshot_type: SNAPSHOT_TYPE_ACHIEVEMENT_NOTICES_V1,
                payload: &[],
            }],
        )?;
        let (mut app, _) = tests::app()?;
        app.world_mut().non_send_mut::<HostOwner>().play = Some(play);
        app.update();
        assert_eq!(banners(&mut app), [(String::new(), 0., false)]);

        for (base, (slug, name)) in
            (0_u64..).zip([("first", "First Steps"), ("second", "Second Wind")])
        {
            let count = u32::try_from(base)? + 1;
            let earned = encode_achievement_earned(&AchievementEarned {
                key: format!("oteryn:achievement/{slug}"),
                name: name.into(),
                watermark: AchievementWatermark {
                    fact_count: count,
                    total_points: count,
                },
            })
            .map_err(|error| format!("{error:?}"))?;
            server.push(
                STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
                base,
                DELTA_TYPE_ACHIEVEMENT_EARNED_V1,
                &earned,
            )?;
        }
        // Both have come in, while the clock of the game stands still.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            app.update();
            let queue = app.world().resource::<Queue>();
            let [current, waiting] = [usize::from(queue.current.is_some()), queue.pending.len()];
            if current + waiting == 2 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "only {current} shown and {waiting} waiting"
            );
            std::thread::yield_now();
        }

        for name in ["First Steps", "Second Wind"] {
            let text = format!("New Achievement: You have earned '{name}'");
            assert_eq!(banners(&mut app), [(text.clone(), 0., true)], "{name}");
            tests::advance(&mut app, 360);
            assert_eq!(banners(&mut app), [(text.clone(), 0., true)], "{name}");
            tests::advance(&mut app, 400);
            assert_eq!(banners(&mut app), [(text.clone(), 1., true)], "{name}");
            tests::advance(&mut app, 3000);
            assert_eq!(banners(&mut app), [(text.clone(), 1., true)], "{name}");
            tests::advance(&mut app, 299);
            let last = banners(&mut app);
            let [(shown, alpha, true)] = last.as_slice() else {
                return Err(format!("{name}: {last:?}").into());
            };
            assert_eq!(*shown, text);
            assert!((0. ..0.1).contains(alpha), "{name} fades out: {alpha}");
            tests::advance(&mut app, 361);
        }
        assert_eq!(banners(&mut app), [(String::new(), 0., false)]);
        Ok(())
    })
}
