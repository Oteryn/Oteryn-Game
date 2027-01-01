//! The boxes and sliders of the battle and interface sound pages, up to the recording output.
//! Chat lines come from the server's `gameplay_transport/chat`, presence from its VIP list.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        owner::HostOwner,
    },
    play::{BattleClass, SoundChannel},
};
use BattleClass::{Attack, Death, GenericSpell, Healing, Noise, Support, Weapon};
use PresentationSource::{Creatures, Others, Own};
use oteryn_session::{
    ActorPosition, ChatLine, ChatRoom, ChatSpeaker, ChatSpeechMode, GuildChatLine, ServerMessage,
    VipPresenceBatch, VipPresenceEntry, VipPresenceStatus,
};

type Battle = (PresentationSource, BattleClass);
const BATTLE: [Battle; 19] = [
    (Own, Attack),
    (Own, Healing),
    (Own, Support),
    (Own, GenericSpell),
    (Own, Weapon),
    (Own, Death),
    (Own, Noise),
    (Others, Attack),
    (Others, Healing),
    (Others, Support),
    (Others, GenericSpell),
    (Others, Weapon),
    (Creatures, Attack),
    (Creatures, Healing),
    (Creatures, Support),
    (Creatures, GenericSpell),
    (Creatures, Weapon),
    (Creatures, Death),
    (Creatures, Noise),
];
/// Each box and the sounds that it alone switches off.
const BATTLE_BOXES: [(&str, &[Battle]); 15] = [
    ("creature_death", &[(Creatures, Death)]),
    ("creature_noises", &[(Creatures, Noise)]),
    (
        "other_spells",
        &[
            (Others, Attack),
            (Others, Healing),
            (Others, Support),
            (Others, GenericSpell),
        ],
    ),
    ("other_weapons", &[(Others, Weapon)]),
    (
        "own_spells",
        &[
            (Own, Attack),
            (Own, Healing),
            (Own, Support),
            (Own, GenericSpell),
        ],
    ),
    ("own_weapons", &[(Own, Weapon)]),
    ("own_attacks", &[(Own, Attack)]),
    ("own_healing", &[(Own, Healing)]),
    ("own_support", &[(Own, Support)]),
    ("other_attacks", &[(Others, Attack)]),
    ("other_healing", &[(Others, Healing)]),
    ("other_support", &[(Others, Support)]),
    (
        "creature_attacks",
        &[(Creatures, Attack), (Creatures, Weapon)],
    ),
    ("creature_healing", &[(Creatures, Healing)]),
    ("creature_support", &[(Creatures, Support)]),
];

/// The interface sounds: the tones of the client for these events, and the cues of the server.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Heard {
    Global,
    Guild,
    Local,
    Npc,
    Party,
    Private,
    PrivateWithoutTab,
    System,
    Interaction,
    Vip,
    HelpRoom,
    Cue(SoundChannel),
}
use Heard::Cue;
const HEARD: [Heard; 17] = [
    Heard::Global,
    Heard::Guild,
    Heard::Local,
    Heard::Npc,
    Heard::Party,
    Heard::Private,
    Heard::PrivateWithoutTab,
    Heard::System,
    Heard::Interaction,
    Heard::Vip,
    Heard::HelpRoom,
    Cue(SoundChannel::Eating),
    Cue(SoundChannel::MoveItem),
    Cue(SoundChannel::Raid),
    Cue(SoundChannel::SystemMessage),
    Cue(SoundChannel::PartyNotification),
    Cue(SoundChannel::PrivateWithoutTab),
];
/// Each box and the sounds that it alone switches off.
const UI_BOXES: [(&str, &[Heard]); 15] = [
    ("eating", &[Cue(SoundChannel::Eating)]),
    ("global", &[Heard::Global]),
    ("guild", &[Heard::Guild]),
    ("local_chat", &[Heard::Local]),
    ("move_item", &[Cue(SoundChannel::MoveItem)]),
    ("npc", &[Heard::Npc]),
    ("party_messages", &[Heard::Party]),
    ("private", &[Heard::Private]),
    (
        "private_without_tab",
        &[
            Heard::PrivateWithoutTab,
            Cue(SoundChannel::PrivateWithoutTab),
        ],
    ),
    ("raid", &[Cue(SoundChannel::Raid)]),
    ("system", &[Heard::System, Cue(SoundChannel::SystemMessage)]),
    ("interaction", &[Heard::Interaction]),
    ("party", &[Cue(SoundChannel::PartyNotification)]),
    ("vip", &[Heard::Vip]),
    (
        "chat",
        &[
            Heard::Global,
            Heard::Guild,
            Heard::Local,
            Heard::Npc,
            Heard::Party,
            Heard::Private,
            Heard::PrivateWithoutTab,
            Heard::System,
            Heard::HelpRoom,
            Cue(SoundChannel::Raid),
            Cue(SoundChannel::SystemMessage),
            Cue(SoundChannel::PrivateWithoutTab),
        ],
    ),
];

/// The client with its recording output.
struct Sound {
    client: Client,
    player: Player<Recording>,
    events: Rc<RefCell<Vec<Event>>>,
    sent: u64,
    /// The sound settings of the game after the last change.
    applied: AudioSettings,
}
impl Sound {
    fn open(page: &str) -> TestResult<Self> {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        assert!(client.link()?.chat_open_conversation("Friend"));
        client.open_options(&["options.advanced", "options.page.Sound", page])?;
        let applied = client
            .app
            .world()
            .non_send::<HostOwner>()
            .settings
            .preferences
            .audio;
        Ok(Self {
            applied,
            client,
            player: Player::default(),
            events: Rc::new(RefCell::new(Vec::new())),
            sent: 0,
        })
    }

    /// Clicks Apply and waits until the game itself has other sound settings. An edit takes
    /// effect at once, so the game may have them before the click.
    fn apply(&mut self) -> TestResult {
        let before = self.applied;
        self.client.option_click("options.apply")?;
        self.client.wait("the applied sound settings", |app| {
            let owner = app.world().non_send::<HostOwner>();
            let now = owner.settings.preferences.audio;
            now != before
                && owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.view.preferences().audio == now)
        })?;
        let owner = self.client.app.world().non_send::<HostOwner>();
        self.applied = owner.settings.preferences.audio;
        Ok(())
    }

    fn toggle(&mut self, name: &str) -> TestResult {
        self.client.option_click(name)?;
        self.apply()
    }

    /// One frame of the game after this news: the settings and the tones of the output.
    fn frame(&mut self, news: Vec<SessionEvent>) -> TestResult<(AudioSettings, Vec<UiSound>)> {
        self.client.outbox.push(news);
        let mut owner = self.client.app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view
            .tick(&play.link)
            .map_err(|error| format!("{error:?}"))?;
        self.events.borrow_mut().clear();
        let events = &self.events;
        self.player.poll(Some((1, &mut play.view)), true, |_| {
            Ok(Recording(events.clone()))
        });
        let last = self.events.borrow_mut().pop();
        match last {
            Some(Event::Render(settings, _, ui)) => Ok((settings, ui)),
            other => Err(format!("the output got {other:?}").into()),
        }
    }

    fn battle(&mut self) -> TestResult<Vec<Battle>> {
        let (settings, _) = self.frame(Vec::new())?;
        Ok(BATTLE
            .into_iter()
            .filter(|(source, class)| {
                settings.classified_gain(*source, SoundChannel::Battle, Some(*class)) > 0.
            })
            .collect())
    }

    fn hears(&mut self, sound: Heard) -> TestResult<bool> {
        if let Cue(channel) = sound {
            let (settings, _) = self.frame(Vec::new())?;
            return Ok(settings.channel_gain(Own, channel) > 0.);
        }
        self.sent += 1;
        let news = event(sound, self.sent);
        let (_, tones) = self.frame(vec![news])?;
        assert!(tones.len() <= 1, "{sound:?} plays {tones:?}");
        Ok(!tones.is_empty())
    }

    fn interface(&mut self) -> TestResult<Vec<Heard>> {
        let mut heard = Vec::new();
        for sound in HEARD {
            if self.hears(sound)? {
                heard.push(sound);
            }
        }
        Ok(heard)
    }
}

fn event(sound: Heard, number: u64) -> SessionEvent {
    fn delta<T>(number: u64, value: T) -> AppliedDelta<T> {
        AppliedDelta {
            server_sequence: number,
            base_revision: number - 1,
            new_revision: number,
            value,
        }
    }
    let speaker_name = "Friend".to_owned();
    let text = "Hello".to_owned();
    let line = match sound {
        Heard::Global => ChatLine::Room {
            room: ChatRoom::World,
            speaker_name,
            text,
        },
        Heard::HelpRoom => ChatLine::Room {
            room: ChatRoom::Help,
            speaker_name,
            text,
        },
        Heard::Guild => ChatLine::Guild(GuildChatLine {
            guild_id: [1; 16],
            rank: 3,
            speaker_name,
            text,
        }),
        Heard::Local => ChatLine::Local {
            speaker: ChatSpeaker {
                identity: [1; 16],
                generation: std::num::NonZeroU64::MIN,
            },
            speaker_name,
            mode: ChatSpeechMode::Say,
            text,
            position: ActorPosition {
                x: 101,
                y: 100,
                floor: 7,
            },
        },
        Heard::Party => ChatLine::Party { speaker_name, text },
        Heard::Private => ChatLine::Private { speaker_name, text },
        // Nobody has a tab for a new name.
        Heard::PrivateWithoutTab => ChatLine::Private {
            speaker_name: format!("Stranger {number}"),
            text,
        },
        Heard::Npc => {
            let talk = oteryn_session::npc_service::NpcConversation {
                open: None,
                lines: vec!["Good bye.".into()],
            };
            return SessionEvent::NpcConversation(delta(number, talk));
        }
        Heard::Vip => {
            let entries = vec![VipPresenceEntry {
                channel: None,
                entry: number,
                name: speaker_name,
                status: VipPresenceStatus::Online,
                announce: true,
                confirmed_for_ms: 10_000,
            }];
            return SessionEvent::VipPresence(delta(number, VipPresenceBatch { entries }));
        }
        Heard::Interaction | Cue(_) => {
            return SessionEvent::OpenContainer(delta(number, Default::default()));
        }
        Heard::System => {
            return SessionEvent::ServerMessage(delta(number, ServerMessage::StatusText(text)));
        }
    };
    SessionEvent::ChatLine(delta(number, line))
}

/// The sounds that are left without these.
fn without<T: Copy + PartialEq>(all: &[T], silent: &[T]) -> Vec<T> {
    let left = all.iter().copied();
    left.filter(|sound| !silent.contains(sound)).collect()
}

/// The groups are those of the audio manifest: a source and a class of battle sounds.
#[test]
fn each_battle_box_silences_its_own_sounds_only() -> TestResult {
    scenario(|| {
        let mut sound = Sound::open("options.page.BattleSounds")?;
        assert_eq!(sound.battle()?, BATTLE);
        for (name, silent) in BATTLE_BOXES {
            let name = format!("battle_sound.{name}");
            sound.toggle(&name)?;
            assert_eq!(sound.battle()?, without(&BATTLE, silent), "{name} off");
            sound.toggle(&name)?;
            assert_eq!(sound.battle()?, BATTLE, "{name} on again");
        }
        Ok(())
    })
}

#[test]
fn each_battle_slider_silences_its_own_source_only() -> TestResult {
    scenario(|| {
        let mut sound = Sound::open("options.page.BattleSounds")?;
        let mut silent = Vec::new();
        for (name, source) in [
            ("battle_sound.own_volume", Own),
            ("battle_sound.other_volume", Others),
            ("battle_sound.creature_volume", Creatures),
        ] {
            sound.client.option_slide(name, 1.)?;
            assert_eq!(sound.client.option_number(name)?, 0, "{name}");
            sound.apply()?;
            silent.extend(BATTLE.into_iter().filter(|(of, _)| *of == source));
            assert_eq!(sound.battle()?, without(&BATTLE, &silent), "{name} at 0");
        }
        Ok(())
    })
}

#[test]
fn each_interface_box_silences_its_own_sounds_only() -> TestResult {
    scenario(|| {
        let mut sound = Sound::open("options.page.UiSounds")?;
        assert_eq!(sound.interface()?, HEARD);
        // Eating and moved items stand with the item sounds on the first page.
        let (first, own): (Vec<_>, Vec<_>) = UI_BOXES
            .into_iter()
            .partition(|(name, _)| matches!(*name, "eating" | "move_item"));
        let count = own.len();
        for (index, (name, silent)) in own.into_iter().chain(first).enumerate() {
            if index == count {
                sound.client.option_click("options.page.Sound")?;
            }
            let name = format!("ui_sound.{name}");
            sound.toggle(&name)?;
            assert_eq!(sound.interface()?, without(&HEARD, silent), "{name} off");
            sound.toggle(&name)?;
            assert_eq!(sound.interface()?, HEARD, "{name} on again");
        }
        Ok(())
    })
}
