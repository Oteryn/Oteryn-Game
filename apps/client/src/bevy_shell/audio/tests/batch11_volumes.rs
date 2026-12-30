//! The volume sliders of the Options window, up to the settings of the output.
use super::*;
use crate::{
    bevy_shell::{
        audio::Playback,
        click_harness::{Client, SIZES, TestResult, scenario},
        owner::HostOwner,
    },
    play::{BattleClass, SoundChannel},
};

/// The gains of a sound of each kind: music, ambient, item, event, interface and spell.
type Gains = [f32; 6];
/// The sliders of the first five, in that order.
const SLIDERS: [&str; 5] = [
    "sound.music",
    "sound.ambient",
    "sound.item",
    "sound.event",
    "sound.ui",
];

/// What the output is told to play with, after this frame's settings reached it.
fn gains(
    client: &mut Client,
    player: &mut Player<Recording>,
    events: &Rc<RefCell<Vec<Event>>>,
) -> Option<Gains> {
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut()?;
    player.poll(Some((1, &mut play.view)), true, |_| {
        Ok(Recording(events.clone()))
    });
    let settings = events.borrow().iter().rev().find_map(|event| match event {
        Event::Render(settings, ..) => Some(*settings),
        _ => None,
    })?;
    let global = |channel| settings.channel_gain(PresentationSource::Global, channel);
    Some([
        global(SoundChannel::Music),
        settings.ambient_gain(),
        settings.channel_gain(PresentationSource::Own, SoundChannel::MoveItem),
        global(SoundChannel::Events),
        global(SoundChannel::Ui),
        settings.classified_gain(
            PresentationSource::Own,
            SoundChannel::Battle,
            Some(BattleClass::Attack),
        ),
    ])
}

/// Applies the page and waits until the output has exactly these gains.
fn apply(
    client: &mut Client,
    player: &mut Player<Recording>,
    events: &Rc<RefCell<Vec<Event>>>,
    (slider, expected): (&str, Gains),
) -> TestResult {
    client.option_click("options.apply")?;
    let mut last = None;
    for _ in 0..20 {
        client.app.update();
        last = gains(client, player, events);
        if last.is_some_and(|last| {
            last.iter()
                .zip(expected)
                .all(|(gain, expected)| (gain - expected).abs() < 1e-4)
        }) {
            return Ok(());
        }
    }
    Err(format!("{slider}: expected {expected:?}, got {last:?}").into())
}

/// OTClient sets the gain of one channel to its own volume times the master volume
/// (`client_options/data_options.lua`), so a slider silences its own sounds only.
#[test]
fn each_volume_slider_turns_down_its_own_sounds_only() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut player = Player::default();
        client.open_options(&["options.advanced", "options.page.Sound"])?;
        assert_eq!(gains(&mut client, &mut player, &events), Some([1.; 6]));

        // The master slider goes to about a half; the number beside it says to how much.
        client.option_slide("sound.master", 0.5)?;
        let master = client.option_number("sound.master")?;
        let device = client.app.world().non_send::<Playback>().status();
        assert!(
            (1..100).contains(&master),
            "master volume {master}, device {device:?}"
        );
        let mut expected = [f32::from(master) / 100.; 6];
        let step = ("sound.master", expected);
        apply(&mut client, &mut player, &events, step)?;

        for (index, slider) in SLIDERS.into_iter().enumerate() {
            if slider == "sound.ui" {
                client.option_click("options.page.UiSounds")?;
            }
            client.option_slide(slider, 1.)?;
            assert_eq!(client.option_number(slider)?, 0, "{slider}");
            expected[index] = 0.;
            apply(&mut client, &mut player, &events, (slider, expected))?;
        }

        client.option_click("options.page.Sound")?;
        client.option_slide("sound.master", 1.)?;
        apply(&mut client, &mut player, &events, ("sound.master", [0.; 6]))
    })
}
