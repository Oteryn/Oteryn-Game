//! The cooldown strip after two casts: each spell keeps its icon as long as its own cooldown.
use super::*;

/// The cooldowns of the two spells. The clock runs on its own, so both last several frames
/// even on a loaded machine.
const SPELLS: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(9)];
const GROUP: Duration = Duration::from_secs(5);

/// The dark share of an icon in percent, `None` without the icon.
fn time_left(app: &mut App, icon: &str) -> Option<f32> {
    let entity = named(app, icon)?;
    app.world()
        .get::<Children>(entity)?
        .iter()
        .find_map(|child| {
            let name = app.world().get::<Name>(child)?;
            if name.as_str() != "Cooldown remaining" {
                return None;
            }
            cooldown::swept(app.world().get::<BackgroundGradient>(child)?)
        })
}

fn spell(index: usize) -> String {
    format!("Cooldown spell {}", index + 1)
}

/// Each spell icon goes when its cooldown is over, not before, and does not come back.
/// `sent` is before the cooldowns were sent.
fn icons_go(client: &mut Client, sent: Instant) -> TestResult {
    // The cooldowns arrived before this, so no icon may outlast its time from here.
    let received = Instant::now();
    let mut last = [100.; 2];
    let mut gone = [false; 2];
    while gone != [true; 2] {
        let before = Instant::now();
        client.app.update();
        let after = Instant::now();
        for (index, total) in SPELLS.into_iter().enumerate() {
            let Some(width) = time_left(&mut client.app, &spell(index)) else {
                assert!(
                    after.duration_since(sent) + Duration::from_millis(5) >= total,
                    "{} went after {:?}",
                    spell(index),
                    after.duration_since(sent)
                );
                gone[index] = true;
                continue;
            };
            assert!(!gone[index], "{} is back", spell(index));
            assert!(
                before.duration_since(received) <= total + Duration::from_millis(5),
                "{} is still there after {:?}",
                spell(index),
                before.duration_since(received)
            );
            assert!(
                width <= last[index] + 0.01,
                "{} grew from {} to {width}",
                spell(index),
                last[index]
            );
            last[index] = width;
        }
        std::thread::yield_now();
    }
    // Both ran down on the way instead of standing still.
    assert!(last.iter().all(|width| *width < 100.), "{last:?}");
    Ok(())
}

#[test]
fn two_cast_spells_leave_the_cooldown_strip_when_each_one_ends() -> TestResult {
    scenario(|| {
        let mut live = join(SIZES[0])?;
        let play = Live::play(&live.client.app).ok_or("play")?;
        assert!(play.link.assign_bar_action(
            0,
            BarAction::Spell {
                name: "Light Healing".into(),
                words: "exura".into(),
                aim: SpellAim::Facing,
            }
        ));
        cast(&mut live, 1)?;
        for index in 0..2 {
            assert_eq!(time_left(&mut live.client.app, &spell(index)), None);
        }

        let until = |time: Duration| u64::try_from(time.as_millis()).map(|time| 5_000 + time);
        let running = cooldowns(
            5_000,
            vec![
                ActorCooldown {
                    kind: ActorCooldownKind::Spell,
                    id: 1,
                    expires_at_ms: until(SPELLS[0])?,
                },
                ActorCooldown {
                    kind: ActorCooldownKind::Spell,
                    id: 2,
                    expires_at_ms: until(SPELLS[1])?,
                },
                ActorCooldown {
                    kind: ActorCooldownKind::Group,
                    id: 2,
                    expires_at_ms: until(GROUP)?,
                },
            ],
        )?;
        let sent = Instant::now();
        live.server.push(
            presentation::STATE_DOMAIN_ACTOR_COOLDOWNS,
            1,
            presentation::DELTA_TYPE_ACTOR_COOLDOWNS_V1,
            &running,
        )?;
        live.server.accept(1, &[8, 1])?;
        live.server.push(
            actor_spell::STATE_DOMAIN_ACTOR_VITALS,
            1,
            actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
            &vitals(80)?,
        )?;
        live.client.wait("the icons of both spells", |app| {
            (0..2).all(|index| time_left(app, &spell(index)).is_some_and(|width| width > 0.))
        })?;
        icons_go(&mut live.client, sent)?;
        // The group has its place in the strip for good, now without time on it.
        assert!(
            time_left(&mut live.client.app, "Cooldown group 2")
                .is_some_and(|share| share.abs() < 0.01)
        );
        Ok(())
    })
}
