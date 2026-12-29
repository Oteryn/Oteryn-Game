//! The lines of the conversation as `npc_dialog.lua` writes them: who talks to whom, the words
//! of both sides, and the NPC's keywords in their own colour, each of them a click away.
use super::*;
use bevy::{
    picking::events::PointerClick,
    text::{ComputedTextBlock, TextLayoutInfo},
    ui::{ComputedNode, ComputedUiRenderTargetInfo, UiGlobalTransform},
};

/// `NPC_DIALOG_HEADER_COLOR`, the text colour of `onNpcTalk` and its highlight.
const HEADER: Color = Color::WHITE;
const WORDS: Color = Color::srgb_u8(0x5f, 0xf7, 0xf7);
const KEYWORD: Color = Color::srgb_u8(0x1f, 0x9f, 0xfe);

struct Line {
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

/// A keyword of the transcript and the words it says.
#[derive(Component)]
pub(super) struct Keyword(String);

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
                text: format!("{stamp}talking to {npc}"),
                keywords: Vec::new(),
                color: HEADER,
            }],
            seen: play.link.npc_replies_after(u64::MAX).0,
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
            keywords: keywords
                .into_iter()
                .map(|range| range.start + lead.len()..range.end + lead.len())
                .collect(),
            text: lead + &text,
            color: WORDS,
        });
        self.drawn = false;
    }
    /// What the player said in this window.
    pub(super) fn say(&mut self, play: &crate::bevy_shell::owner::ActivePlay, text: &str) {
        let name = play
            .link
            .own_actor()
            .and_then(|own| play.view.actor_name(own))
            .unwrap_or("You");
        self.lines.push(Line {
            text: format!("{name}: {}", text.trim()),
            keywords: Vec::new(),
            color: WORDS,
        });
        self.drawn = false;
    }
    /// Adds the replies that arrived since the last frame; says whether to draw again.
    pub(super) fn follow(&mut self, link: &crate::play::PlayLink, feedback: Option<&str>) -> bool {
        let (serial, replies) = link.npc_replies_after(self.seen);
        if serial != self.seen {
            self.seen = serial;
            for line in &replies {
                self.reply(line);
            }
        }
        if self.feedback.as_deref() != feedback {
            self.feedback = feedback.map(str::to_owned);
            self.drawn = false;
        }
        !std::mem::replace(&mut self.drawn, true)
    }
    pub(super) fn draw(&self, commands: &mut Commands, skins: &Skins, transcript: Entity) {
        commands.entity(transcript).despawn_children();
        let font = source::font(skins.font.clone(), false);
        let mut span = |text: &str, color: Color, keyword: bool| {
            if text.is_empty() {
                return;
            }
            let mut span = commands.spawn((
                TextSpan::new(text),
                font.clone(),
                TextColor(color),
                ChildOf(transcript),
            ));
            if keyword {
                // Of "{word, other}" the player sees and says the first part.
                let word = text.split(',').next().unwrap_or(text).trim();
                span.try_insert(Keyword(word.to_owned()));
            }
        };
        let feedback = self.feedback.as_ref().map(|text| Line {
            text: text.clone(),
            keywords: Vec::new(),
            color: source::TEXT_COLOR,
        });
        for (index, line) in self.lines.iter().chain(&feedback).enumerate() {
            if index > 0 {
                span("\n", line.color, false);
            }
            let mut offset = 0;
            for range in &line.keywords {
                span(&line.text[offset..range.start], line.color, false);
                span(&line.text[range.clone()], KEYWORD, true);
                offset = range.end;
            }
            span(&line.text[offset..], line.color, false);
        }
    }
}

/// A click on a keyword says it to the NPC (`onConsoleTextClicked`).
pub(super) fn click(
    event: On<PointerClick>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    scale: Option<Res<UiScale>>,
    blocks: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &ComputedUiRenderTargetInfo,
        &ComputedTextBlock,
        &TextLayoutInfo,
    )>,
    keywords: Query<&Keyword>,
    mut state: ResMut<State>,
) {
    if event.button != PointerButton::Primary || !guard.allows(event.entity) {
        return;
    }
    let Ok((node, transform, target, block, layout)) = blocks.get(event.entity) else {
        return;
    };
    let Some(inverse) = transform.try_inverse() else {
        return;
    };
    let scale = scale.map_or(1., |scale| scale.0);
    let point = inverse.transform_point2(event.pointer.position * target.scale_factor() / scale)
        - node.content_box().min;
    let Some(Keyword(word)) = layout
        .run_geometry
        .iter()
        .filter(|run| run.bounds.contains(point))
        .filter_map(|run| block.entities().get(run.section_index as usize))
        .find_map(|section| keywords.get(section.entity).ok())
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

/// Says `text` to the NPC, writes it down and closes the window after "bye".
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
    state.conversation.history.say(play, text);
    if text.trim() == "bye" {
        close(&play.link, state);
    }
    true
}
