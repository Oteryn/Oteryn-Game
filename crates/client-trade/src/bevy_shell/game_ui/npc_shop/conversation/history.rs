//! The lines of the conversation: who talks to whom, the words of both sides, each in its own
//! colour, and the NPC's keywords, each of them a click away.
use super::*;
use bevy::{
    picking::events::PointerClick,
    text::{ComputedTextBlock, TextLayoutInfo},
    ui::{ComputedNode, ComputedUiRenderTargetInfo, UiGlobalTransform},
};

/// `NPC_DIALOG_HEADER_COLOR`, the text colour of `onNpcTalk` and its highlight.
const HEADER: Color = Color::WHITE;
const OWN: Color = Color::srgb_u8(0x9f, 0x9d, 0xfd);
const WORDS: Color = Color::srgb_u8(0x5f, 0xf7, 0xf7);
const KEYWORD: Color = Color::srgb_u8(0x1f, 0x9f, 0xfe);

struct Line {
    /// Who said it; nobody says the first line.
    speaker: Option<String>,
    text: String,
    keywords: Vec<std::ops::Range<usize>>,
    color: Color,
}

#[derive(Default)]
pub(in crate::bevy_shell::game_ui::npc_shop) struct History {
    lines: Vec<Line>,
    seen: u64,
    npc: String,
    feedback: Option<String>,
    drawn: bool,
}

/// The line of the transcript that a piece of its text belongs to.
#[derive(Component, Clone, Copy)]
pub(super) struct Part(pub usize);

/// A keyword of the transcript and the words it says.
#[derive(Component)]
pub(super) struct Keyword(pub String);

impl History {
    /// A conversation with another NPC starts a new transcript.
    pub(super) fn open(
        &mut self,
        play: &crate::bevy_shell::owner::ActivePlay,
        actor: EntityRef,
        lines: &[String],
    ) {
        let npc = play.view.actor_name(actor.identity).unwrap_or("NPC");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let stamp = play.link.chat_panel().console.display.timestamp(now);
        *self = Self {
            lines: vec![Line {
                speaker: None,
                text: format!("{stamp}Talking to {npc}"),
                keywords: Vec::new(),
                color: HEADER,
            }],
            seen: play.link.npc_talk_after(u64::MAX).0,
            npc: npc.to_owned(),
            ..Self::default()
        };
        for line in lines {
            self.reply(line);
        }
    }
    fn reply(&mut self, line: &str) {
        let (text, keywords) = oteryn_client_ui::chat::npc_line(line);
        let lead = format!("{} says: ", self.npc);
        self.lines.push(Line {
            speaker: Some(self.npc.clone()),
            keywords: keywords
                .into_iter()
                .map(|range| range.start + lead.len()..range.end + lead.len())
                .collect(),
            text: lead + &text,
            color: WORDS,
        });
        self.drawn = false;
    }
    fn own(&mut self, name: &str, level: Option<u32>, text: &str) {
        let name = if name.is_empty() { "You" } else { name };
        let level = level.map(|level| format!(" [{level}]")).unwrap_or_default();
        self.lines.push(Line {
            speaker: Some(name.to_owned()),
            text: format!("{name}{level}: {text}"),
            keywords: Vec::new(),
            color: OWN,
        });
        self.drawn = false;
    }
    /// Adds what both sides said since the last frame; says whether to draw again.
    pub(super) fn follow(&mut self, link: &crate::play::PlayLink, feedback: Option<&str>) -> bool {
        let (serial, entries) = link.npc_talk_after(self.seen);
        if serial != self.seen {
            self.seen = serial;
            for entry in &entries {
                if entry.own {
                    self.own(&entry.speaker, link.spellbook_actor_level(), &entry.text);
                } else {
                    self.reply(&entry.text);
                }
            }
        }
        if self.feedback.as_deref() != feedback {
            self.feedback = feedback.map(str::to_owned);
            self.drawn = false;
        }
        !std::mem::replace(&mut self.drawn, true)
    }
    /// The words of a line and the name of the one who said them.
    pub(super) fn line(&self, part: Part) -> Option<(&str, Option<&str>)> {
        let line = self.lines.get(part.0)?;
        Some((&line.text, line.speaker.as_deref()))
    }
    pub(super) fn draw(&self, commands: &mut Commands, skins: &Skins, transcript: Entity) {
        commands.entity(transcript).despawn_children();
        let font = source::font(skins.font.clone(), false);
        let mut span = |line: usize, text: &str, color: Color, keyword: bool| {
            if text.is_empty() {
                return;
            }
            let mut span = commands.spawn((
                TextSpan::new(text),
                font.clone(),
                TextColor(color),
                Part(line),
                ChildOf(transcript),
            ));
            if keyword {
                // Of "{word, other}" the player sees and says the first part.
                let word = text.split(',').next().unwrap_or(text).trim();
                span.try_insert(Keyword(word.to_owned()));
            }
        };
        let feedback = self.feedback.as_ref().map(|text| Line {
            speaker: None,
            text: text.clone(),
            keywords: Vec::new(),
            color: source::TEXT_COLOR,
        });
        for (index, line) in self.lines.iter().chain(&feedback).enumerate() {
            if index > 0 {
                span(index, "\n", line.color, false);
            }
            let mut offset = 0;
            for range in &line.keywords {
                span(index, &line.text[offset..range.start], line.color, false);
                span(index, &line.text[range.clone()], KEYWORD, true);
                offset = range.end;
            }
            span(index, &line.text[offset..], line.color, false);
        }
    }
}

pub(super) type Blocks<'w, 's> = Query<
    'w,
    's,
    (
        &'static ComputedNode,
        &'static UiGlobalTransform,
        &'static ComputedUiRenderTargetInfo,
        &'static ComputedTextBlock,
        &'static TextLayoutInfo,
    ),
>;

/// The pieces of the text under the pointer, or of the whole row of text it is in.
pub(super) fn sections(
    event: &On<PointerClick>,
    scale: Option<&UiScale>,
    blocks: &Blocks,
    row: bool,
) -> Vec<Entity> {
    let Ok((node, transform, target, block, layout)) = blocks.get(event.entity) else {
        return Vec::new();
    };
    let Some(inverse) = transform.try_inverse() else {
        return Vec::new();
    };
    let scale = scale.map_or(1., |scale| scale.0);
    let point = inverse.transform_point2(event.pointer.position * target.scale_factor() / scale)
        - node.content_box().min;
    layout
        .run_geometry
        .iter()
        .filter(|run| {
            let bounds = run.bounds;
            bounds.contains(point) || row && (bounds.min.y..bounds.max.y).contains(&point.y)
        })
        .filter_map(|run| block.entities().get(run.section_index as usize))
        .map(|section| section.entity)
        .collect()
}

/// A click on a keyword says it to the NPC (`onConsoleTextClicked`).
pub(super) fn click(
    event: On<PointerClick>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    scale: Option<Res<UiScale>>,
    blocks: Blocks,
    keywords: Query<&Keyword>,
    mut state: ResMut<State>,
) {
    if event.button != PointerButton::Primary || !guard.allows(event.entity) {
        return;
    }
    let Some(Keyword(word)) = sections(&event, scale.as_deref(), &blocks, false)
        .into_iter()
        .find_map(|section| keywords.get(section).ok())
    else {
        return;
    };
    let Some(actor) = state.conversation.target else {
        return;
    };
    let Some(panel) = current(&owner, owner.generation(), actor) else {
        return;
    };
    state.pending = None;
    state.conversation.pending = None;
    say(&owner, &mut state, actor, &panel.lines, word);
}

/// Says `text` to the NPC and closes the window after "bye".
pub(super) fn say(
    owner: &HostOwner,
    state: &mut State,
    actor: EntityRef,
    lines: &[String],
    text: &str,
) -> bool {
    let Some(play) = &owner.play else {
        return false;
    };
    if !play.link.npc_dialogue_reply(actor, lines, text) {
        return false;
    }
    state.conversation.feedback.clear();
    if text.trim().eq_ignore_ascii_case("bye") {
        close(&play.link, state);
    }
    true
}
