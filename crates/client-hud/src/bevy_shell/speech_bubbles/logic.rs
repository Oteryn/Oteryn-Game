//! Local speech as map text: the merge, expiry, wording, colour and placement rules of OTClient's
//! StaticText, kept free of Bevy so the rules are unit-tested.
use oteryn_client_runtime::chat::{ChatLine, ChatSpeaker, ChatSpeechMode};
use oteryn_client_ui::chat::{NpcEntry, npc_line};

/// Text wraps at this width, in logical pixels.
pub const WRAP_WIDTH_PX: f32 = 275.0;
/// A text holds at most this many messages; the oldest drops.
pub const MAX_MESSAGES: usize = 10;
const MIN_LIFETIME_MS: u64 = 3000;
const PER_CHAR_MS: u64 = 60;
/// A text hangs over the name of a creature, whose picture stands this many pixels of the map up
/// and left of its tile, ten with the gap to the name.
const CREATURE_MIDDLE: f32 = 8.0;
const CREATURE_TOP: f32 = 10.0;
/// The part of the name above that point, in interface pixels.
const NAME_PX: f32 = 9.0;

pub type Position = (i32, i32, i16);

/// How a text over the map looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Say,
    Whisper,
    Yell,
    MonsterSay,
    MonsterYell,
    /// What an NPC answers this player.
    Npc,
    /// What an NPC says aloud, to nobody or to another player.
    NpcAloud,
    /// The words of a spell.
    Spell,
}

impl From<ChatSpeechMode> for Mode {
    fn from(mode: ChatSpeechMode) -> Self {
        match mode {
            ChatSpeechMode::Say => Self::Say,
            ChatSpeechMode::Whisper => Self::Whisper,
            ChatSpeechMode::Yell => Self::Yell,
            ChatSpeechMode::MonsterSay => Self::MonsterSay,
            ChatSpeechMode::MonsterYell => Self::MonsterYell,
        }
    }
}

/// One local line, reduced to what the map text needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Speech {
    pub name: String,
    pub mode: Mode,
    pub text: String,
    pub position: Position,
}

impl Speech {
    /// The server sends what an NPC says as the speech of any creature.
    pub fn from_line(line: &ChatLine, npc: impl Fn(&ChatSpeaker) -> bool) -> Option<Self> {
        let ChatLine::Local {
            speaker,
            speaker_name,
            mode,
            text,
            position,
        } = line
        else {
            return None;
        };
        let npc = npc(speaker);
        Some(Self {
            name: speaker_name.clone(),
            mode: if npc && *mode == ChatSpeechMode::Say {
                Mode::NpcAloud
            } else {
                (*mode).into()
            },
            text: if npc { npc_line(text).0 } else { text.clone() },
            position: (position.x, position.y, position.floor),
        })
    }

    /// What an NPC said to this player; the keywords read without their braces.
    pub fn from_npc(entry: &NpcEntry) -> Option<Self> {
        Some(Self {
            name: entry.speaker.clone(),
            mode: Mode::Npc,
            text: npc_line(&entry.text).0,
            position: entry.position.filter(|_| !entry.own)?,
        })
    }
}

/// New occurrences, including identical messages in a full bounded log.
pub fn new_lines(previous: u64, received: u64, lines: &[ChatLine]) -> &[ChatLine] {
    let count = usize::try_from(received.wrapping_sub(previous)).unwrap_or(usize::MAX);
    &lines[lines.len().saturating_sub(count)..]
}

/// How long a message stays: 60 ms per character, at least 3 s, doubled for a yell.
pub fn lifetime_ms(mode: Mode, text: &str) -> u64 {
    let base = (text.chars().count() as u64 * PER_CHAR_MS).max(MIN_LIFETIME_MS);
    if matches!(mode, Mode::Yell | Mode::MonsterYell) {
        base * 2
    } else {
        base
    }
}

/// The header line of a mode; a monster speaks and a spell is said without one.
pub fn header(mode: Mode, name: &str) -> String {
    match mode {
        Mode::Say | Mode::Npc | Mode::NpcAloud => format!("{name} says:\n"),
        Mode::Whisper => format!("{name} whispers:\n"),
        Mode::Yell => format!("{name} yells:\n"),
        Mode::MonsterSay | Mode::MonsterYell | Mode::Spell => String::new(),
    }
}

pub const fn colour(mode: Mode) -> [u8; 3] {
    match mode {
        Mode::MonsterSay | Mode::MonsterYell | Mode::Spell => [254, 101, 0],
        // Measured in Tibia's own window.
        Mode::Say | Mode::Whisper | Mode::Yell | Mode::NpcAloud => [240, 240, 0],
        Mode::Npc => [95, 247, 247],
    }
}

/// Top-left of a text of `size` for the tile point `dest`, kept inside `viewport`. `zoom` is the
/// size of a pixel of the map.
pub fn layout_rect(
    dest: (f32, f32),
    size: (f32, f32),
    viewport: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    let x = dest.0 - size.0 / 2.0 + CREATURE_MIDDLE * zoom;
    let y = dest.1 - size.1 - CREATURE_TOP * zoom - NAME_PX;
    (
        x.min(viewport.0 - size.0).max(0.0),
        y.min(viewport.1 - size.1).max(0.0),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Message {
    text: String,
    expires_ms: u64,
}

/// The messages one speaker has at one position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticText {
    name: String,
    mode: Mode,
    position: Position,
    messages: Vec<Message>,
}

impl StaticText {
    /// The tile of the map under the camera on `floor` that this text hangs over. A floor above
    /// lies a tile further north west for each floor between, a floor below south east.
    ///
    /// Chat positions carry the legacy floor (surface 7) while a live map view is on its native
    /// floor (`-z`, surface -7); both name the same level, so the magnitudes are compared.
    pub fn tile(&self, floor: i16) -> (i32, i32) {
        let (x, y, z) = self.position;
        let shift = i32::from(floor.unsigned_abs()) - i32::from(z.unsigned_abs());
        (x.saturating_sub(shift), y.saturating_sub(shift))
    }

    pub const fn mode(&self) -> Mode {
        self.mode
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// The header, then the messages joined by newlines.
    pub fn compose(&self) -> String {
        let body: Vec<&str> = self.messages.iter().map(|m| m.text.as_str()).collect();
        header(self.mode, &self.name) + &body.join("\n")
    }

    fn push(&mut self, text: &str, now_ms: u64) {
        if self.messages.len() >= MAX_MESSAGES {
            self.messages.remove(0);
        }
        self.messages.push(Message {
            text: text.to_owned(),
            expires_ms: now_ms + lifetime_ms(self.mode, text),
        });
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Texts(pub Vec<StaticText>);

impl Texts {
    pub fn add(&mut self, speech: &Speech, now_ms: u64) {
        if let Some(text) = self.0.iter_mut().find(|t| {
            t.position == speech.position && t.name == speech.name && t.mode == speech.mode
        }) {
            text.push(&speech.text, now_ms);
            return;
        }
        let mut text = StaticText {
            name: speech.name.clone(),
            mode: speech.mode,
            position: speech.position,
            messages: Vec::new(),
        };
        text.push(&speech.text, now_ms);
        self.0.push(text);
    }

    /// Removes each text's first message once it has expired, and a text left without any.
    pub fn expire(&mut self, now_ms: u64) {
        for text in &mut self.0 {
            while text
                .messages
                .first()
                .is_some_and(|m| m.expires_ms <= now_ms)
            {
                text.messages.remove(0);
            }
        }
        self.0.retain(|t| !t.messages.is_empty());
    }

    pub fn retain_visible(&mut self, allows: impl Fn(&str) -> bool) {
        // The ignore list is for players (`onTalk` in OTClient's console.lua).
        self.0
            .retain(|text| matches!(text.mode, Mode::Npc | Mode::NpcAloud) || allows(&text.name));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = &StaticText> {
        self.0.iter()
    }
}
