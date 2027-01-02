//! The skills widget over an admitted session: every number comes from the server's answers.
use super::*;
use crate::bevy_shell::game_ui::hud::wire_tests::{self, TestResult};
use oteryn_session::{
    cyclopedia_character::{
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, GeneralStats, MovementSpeed, TabView,
    },
    rest_status::RestStatus,
    skill_display::SkillDisplay,
    skill_progress::{SkillProgress, SkillProgressSnapshot},
    test_support::wire::{self, CommandStatus},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::io::DuplexStream;

const SKILL_DISPLAY: u32 = 640;
const REST_STATUS: u32 = 493;
/// `resources` rows of the widget.
const SPEED: usize = 6;
const FOOD: usize = 7;
const STAMINA: usize = 8;
const OFFLINE_TRAINING: usize = 9;
/// The families of the wire order used below.
const MAGIC: usize = 0;
const FIST: usize = 1;
const SWORD: usize = 3;

/// What the server answers to a read of this command type now. It refuses any other command.
type Answers = Arc<Mutex<BTreeMap<u32, Vec<u8>>>>;

fn answer(answers: &Answers, kind: u32, payload: Vec<u8>) -> TestResult {
    answers.lock().map_err(|_| "answers")?.insert(kind, payload);
    Ok(())
}

async fn serve(mut peer: DuplexStream, answers: Answers) -> Result<(), String> {
    for sequence in 1.. {
        let frame = oteryn_session::read_frame(&mut peer)
            .await
            .map_err(|error| format!("{error:?}"))?;
        let (id, kind) = {
            let envelope =
                wire::decode_wire_envelope(&frame).map_err(|error| format!("{error:?}"))?;
            let command = envelope
                .client_command(1)
                .map_err(|error| format!("{error:?}"))?;
            (command.command_id, command.command_type)
        };
        let known = answers.lock().map_err(|_| "answers")?.get(&kind).cloned();
        let status = if known.is_some() {
            CommandStatus::Accepted
        } else {
            CommandStatus::Rejected
        };
        let reply =
            wire::encode_command_result(1, sequence, id, status, &known.unwrap_or_default())
                .map_err(|error| format!("{error:?}"))?;
        oteryn_session::write_frame(&mut peer, &reply)
            .await
            .map_err(|error| format!("{error:?}"))?;
    }
    Ok(())
}

/// Admits a session with these capabilities, plays it in the HUD and answers its reads.
async fn joined(
    capabilities: &[u32],
    answers: &Answers,
) -> Result<App, Box<dyn std::error::Error>> {
    let (session, peer) = wire_tests::admit(capabilities, &[]).await?;
    let (app, commands, outbox) = super::super::super::tests::app()?;
    tokio::spawn(crate::play::run_session(session, commands, outbox));
    tokio::spawn(serve(peer, Arc::clone(answers)));
    Ok(app)
}

fn on_session<F: Future<Output = TestResult> + 'static>(
    test: impl FnOnce() -> F + Send + 'static,
) -> TestResult {
    wire_tests::run(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(test())
    })
}

/// The number of a skill and its colour.
fn value(world: &mut World, family: usize) -> Option<(String, Color)> {
    world
        .query::<(&Value, &Text, &TextColor)>()
        .iter(world)
        .find_map(|(row, text, tint)| (row.0 == family).then(|| (text.0.clone(), tint.0)))
}

/// The width of a skill's bar and its colour.
fn bar(world: &mut World, family: usize) -> Option<(Val, Color)> {
    world
        .query::<(&Fill, &Node, &BackgroundColor)>()
        .iter(world)
        .find_map(|(row, node, tint)| (row.0 == family).then_some((node.width, tint.0)))
}

fn base(world: &mut World, wanted: usize) -> Option<String> {
    world
        .query::<(&Base, &Text)>()
        .iter(world)
        .find_map(|(row, text)| (row.0 == wanted).then(|| text.0.clone()))
}

fn level_width(world: &mut World) -> Option<Val> {
    world
        .query_filtered::<&Node, With<LevelFill>>()
        .iter(world)
        .next()
        .map(|node| node.width)
}

/// The text of a resource row that is on screen.
fn resource(world: &mut World, wanted: usize) -> Option<String> {
    world
        .query::<(&ResourceRow, &Node)>()
        .iter(world)
        .any(|(row, node)| row.0 == wanted && node.display == Display::Flex)
        .then_some(())?;
    world
        .query::<(&ResourceValue, &Text)>()
        .iter(world)
        .find_map(|(row, text)| (row.0 == wanted).then(|| text.0.clone()))
}

fn stamina_bar(world: &mut World) -> Option<(Val, Color)> {
    world
        .query_filtered::<(&Node, &BackgroundColor), With<StaminaFill>>()
        .iter(world)
        .next()
        .map(|(node, tint)| (node.width, tint.0))
}

/// Magic at this level and percent; a sword a curse lowers; the other skills are plain.
fn display(magic: u16, percent: u16, current: u32) -> Result<Vec<u8>, &'static str> {
    let levels = [magic, 10, 11, 60, 12, 13, 14, 15];
    let mut now = levels.map(u32::from);
    now[MAGIC] = current;
    now[SWORD] = 55;
    SkillDisplay {
        trained: SkillProgressSnapshot {
            skills: std::array::from_fn(|family| SkillProgress {
                level: levels[family],
                progress: 0,
                required: 100,
                percent: if family == MAGIC { percent } else { 1_000 },
            }),
        },
        level: 42,
        experience: 1_234_567,
        level_percent: 6_250,
        loyalty_bonus_percent: 0,
        loyalty_levels: levels,
        current_levels: Some(now),
    }
    .encode()
    .ok_or("skill display payload")
}

#[test]
fn skill_answers_set_value_bar_and_bonus_colour() -> TestResult {
    on_session(|| async {
        let answers = Answers::default();
        answer(&answers, SKILL_DISPLAY, display(20, 4_500, 25)?)?;
        let mut app = joined(&[6, 370], &answers).await?;
        wire_tests::until(&mut app, "the skills", |world| {
            base(world, 0).is_some_and(|level| level == "42")
        })
        .await?;
        let world = app.world_mut();
        // Trained, with loyalty and current; the bonus is #44ad25 in the reference.
        assert_eq!(
            value(world, MAGIC),
            Some(("20 / 20 / 25".into(), Color::srgb_u8(0x44, 0xad, 0x25)))
        );
        assert_eq!(
            bar(world, MAGIC),
            Some((percent(45.), Color::srgb_u8(255, 0, 0)))
        );
        // A lowered skill is #ff9854.
        assert_eq!(
            value(world, SWORD),
            Some(("60 / 60 / 55".into(), Color::srgb_u8(0xff, 0x98, 0x54)))
        );
        assert_eq!(value(world, FIST), Some(("10".into(), source::TEXT_COLOR)));
        assert_eq!(
            bar(world, FIST),
            Some((percent(10.), Color::srgb_u8(0, 255, 0)))
        );
        assert_eq!(base(world, 1), Some("1,234,567".into()));
        assert_eq!(level_width(world), Some(percent(62.5)));

        // The level went up and the bonus ended: the next read shows it.
        answer(&answers, SKILL_DISPLAY, display(21, 200, 21)?)?;
        // The panel reads every five seconds, as long as this test would wait.
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .poll_skill_progress(std::time::Duration::ZERO);
        wire_tests::until(&mut app, "the new magic level", |world| {
            value(world, MAGIC).is_some_and(|(text, _)| text == "21")
        })
        .await?;
        let world = app.world_mut();
        assert_eq!(value(world, MAGIC), Some(("21".into(), source::TEXT_COLOR)));
        assert_eq!(
            bar(world, MAGIC),
            Some((percent(2.), Color::srgb_u8(255, 0, 0)))
        );
        Ok(())
    })
}

/// The statistics answer with this stamina and speed.
fn statistics(stamina_minutes: u16, speed: u16) -> Result<Vec<u8>, String> {
    let mut payload = TabView::GeneralStats(GeneralStats {
        level: 42,
        stamina_minutes,
        offline_training_minutes: 6 * 60 + 5,
        ..default()
    })
    .encode()
    .map_err(|error| format!("{error:?}"))?;
    MovementSpeed::encode_suffix(
        Some(MovementSpeed {
            current: speed,
            base: 220,
        }),
        &mut payload,
    );
    Ok(payload)
}

/// Lets the server answer statistics reads with this stamina and waits until it is shown.
async fn show_stamina(app: &mut App, answers: &Answers, minutes: u16, text: &str) -> TestResult {
    answer(
        answers,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
        statistics(minutes, 234)?,
    )?;
    wire_tests::until(app, text, |world| {
        if resource(world, STAMINA).is_some_and(|shown| shown == text) {
            return true;
        }
        // The widget reads by itself every 30 seconds; the hovered header asks at once.
        if let Some(play) = &world.non_send::<HostOwner>().play {
            play.link.refresh_skills_character();
        }
        false
    })
    .await
}

#[test]
fn stamina_speed_and_food_answers_fill_their_rows() -> TestResult {
    on_session(|| async {
        let answers = Answers::default();
        let food = |food_remaining_ms| {
            RestStatus {
                food_remaining_ms,
                ..default()
            }
            .encode()
            .ok_or("rest payload")
        };
        answer(&answers, REST_STATUS, food(90_000)?)?;
        let mut app = joined(&[6, 199, 277, 603], &answers).await?;
        show_stamina(&mut app, &answers, 42 * 60, "42:00").await?;
        wire_tests::until(&mut app, "food", |world| {
            resource(world, FOOD).is_some_and(|text| text == "1:30")
        })
        .await?;
        let world = app.world_mut();
        assert_eq!(resource(world, SPEED), Some("234".into()));
        assert_eq!(stamina_bar(world).map(|bar| bar.0), Some(percent(100.)));
        assert_eq!(resource(world, OFFLINE_TRAINING), Some("6:05".into()));

        show_stamina(&mut app, &answers, 125, "2:05").await?;
        // 125 of 2520 minutes.
        let width = stamina_bar(app.world_mut()).map(|bar| bar.0);
        assert!(
            matches!(width, Some(Val::Percent(width)) if (width - 4.96).abs() < 0.01),
            "{width:?}"
        );
        answer(&answers, REST_STATUS, food(0)?)?;
        wire_tests::until(&mut app, "no food", |world| {
            resource(world, FOOD).is_some_and(|text| text == "0:00")
        })
        .await
    })
}

/// `onStaminaChange` of the reference, with our bonus: over 2340 minutes green, to 840 orange, then red, black
/// at zero.
#[test]
fn stamina_bar_colour_follows_the_reference_bands() -> TestResult {
    on_session(|| async {
        let answers = Answers::default();
        let mut app = joined(&[6, 199, 603], &answers).await?;
        show_stamina(&mut app, &answers, 42 * 60, "42:00").await?;
        let full = stamina_bar(app.world_mut()).ok_or("stamina bar")?.1;
        let parts = full.to_srgba();
        assert!(parts.green > parts.red && parts.green > parts.blue);
        for (minutes, text, colour) in [
            (2340, "39:00", Color::srgb_u8(255, 140, 0)),
            (2341, "39:01", full),
            (841, "14:01", Color::srgb_u8(255, 140, 0)),
            (840, "14:00", Color::srgb_u8(255, 0, 0)),
            (125, "2:05", Color::srgb_u8(255, 0, 0)),
            (0, "0:00", Color::BLACK),
        ] {
            show_stamina(&mut app, &answers, minutes, text).await?;
            let shown = stamina_bar(app.world_mut()).ok_or("stamina bar")?.1;
            assert_eq!(shown, colour, "{text}");
        }
        Ok(())
    })
}
