use super::*;
use crate::bevy_shell::{game_ui::parts::HoverText, local_art::controls::Sign};
use bevy::{
    input_focus::tab_navigation::TabIndex,
    text::TextCursorStyle,
    ui_widgets::{ScrollArea, TextInput},
};
#[derive(Clone, Copy)]
pub(in crate::bevy_shell::game_ui::npc_shop) struct Widgets {
    pub transcript: Entity,
    pub keywords: Entity,
    pub message: Entity,
    pub controls: Entity,
    pub progress: Entity,
    pub send: Entity,
    pub trade: Entity,
    pub repair: Entity,
    pub chat_mode: Entity,
}
pub(in crate::bevy_shell::game_ui::npc_shop) fn build(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    transcript_parent: Entity,
    generation: u64,
) -> Widgets {
    let transcript = commands
        .spawn(source::text("", source::font(skin.font.clone(), false)))
        .try_insert((
            Pickable::default(),
            TextLayout::default(),
            Node {
                width: percent(100.),
                ..default()
            },
        ))
        .observe(history::click)
        .id();
    commands.entity(transcript_parent).add_child(transcript);
    let controls = commands
        .spawn(Node {
            width: percent(100.),
            flex_direction: FlexDirection::Column,
            row_gap: px(5.),
            ..default()
        })
        .id();
    commands.entity(parent).add_child(controls);
    // NpcDialog.qml's keywordButtonSize is32+3; actual words replace unavailable button images.
    let keywords = commands
        .spawn((
            Name::new("npc.keywords"),
            ScrollArea,
            Node {
                width: percent(100.),
                height: px(35.),
                margin: UiRect::top(px(2.)),
                column_gap: px(5.),
                overflow: Overflow::scroll_x(),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(controls).add_child(keywords);
    // The words and the chat mode share one line at the bottom, as in the original.
    let input = commands
        .spawn((
            Name::new("npc.input"),
            Node {
                width: percent(100.),
                height: px(16.),
                column_gap: px(2.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(controls),
        ))
        .id();
    let frame = commands
        .spawn((
            Name::new("npc.words"),
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                height: px(16.),
                ..default()
            },
            ChildOf(input),
        ))
        .id();
    let mut editor = EditableText::new("");
    editor.max_characters = Some(oteryn_client_ui::npc_dialogue::npc_service::MAX_TALK_TEXT_BYTES);
    let message = commands
        .spawn((
            Message(generation),
            TextInput,
            editor,
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            Node {
                width: percent(100.),
                height: px(16.),
                padding: UiRect::axes(px(4.), px(1.)),
                ..default()
            },
        ))
        .id();
    commands.entity(frame).add_child(message);
    let actions = commands
        .spawn(Node {
            column_gap: px(5.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(controls).add_child(actions);
    let send = button(
        commands,
        skin,
        actions,
        Control {
            generation,
            target: None,
            kind: Kind::Send,
            lines: Vec::new(),
        },
        "Send",
        70.,
    );
    let trade = button(
        commands,
        skin,
        actions,
        Control {
            generation,
            target: None,
            kind: Kind::Trade,
            lines: Vec::new(),
        },
        "Trade",
        70.,
    );
    let repair = button(
        commands,
        skin,
        actions,
        Control {
            generation,
            target: None,
            kind: Kind::Repair,
            lines: Vec::new(),
        },
        "Repair…",
        70.,
    );
    let chat_mode = button(
        commands,
        skin,
        input,
        Control {
            generation,
            target: None,
            kind: Kind::ChatMode,
            lines: Vec::new(),
        },
        "Chat mode",
        64.,
    );
    commands
        .entity(chat_mode)
        .entry::<Node>()
        .and_modify(|mut node| node.height = px(16.));
    let progress = commands
        .spawn(source::text("", source::font(skin.font.clone(), false)))
        .id();
    commands.entity(parent).add_child(progress);
    Widgets {
        transcript,
        keywords,
        message,
        controls,
        progress,
        chat_mode,
        send,
        trade,
        repair,
    }
}
/// The picture of a word every NPC understands. The strip's ten cells show, in this order, an anchor,
/// three bags of goods, the balance, coins going in and out, yes, no and a waving hand.
fn sign(word: &str) -> Option<Sign> {
    let cell = match word.trim().to_ascii_lowercase().as_str() {
        "sail" => 0,
        "trade" => 1,
        "potions" => 2,
        "equipment" => 3,
        "balance" => 4,
        "deposit all" => 5,
        "withdraw all" => 6,
        "yes" => 7,
        "no" => 8,
        "bye" => 9,
        _ => return None,
    };
    Some(Sign {
        cell: Some([cell * 32, 0, 32, 32]),
        width: Some(35.),
        ..Sign::new("images/icons-npcdialog.png", 320, 32)
    })
}
pub(super) fn keywords(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    actor: EntityRef,
    words: &[String],
    lines: &[String],
) {
    for word in words {
        let entity = button(
            commands,
            skin,
            parent,
            Control {
                generation,
                target: Some(actor),
                kind: Kind::Keyword(word.clone()),
                lines: lines.to_vec(),
            },
            word,
            100.,
        );
        commands.entity(entity).try_insert(Node {
            width: px(100.),
            height: px(35.),
            flex_shrink: 0.,
            overflow: Overflow::clip(),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        });
        if let Some(sign) = sign(word) {
            commands
                .entity(entity)
                .try_insert((sign, HoverText(word.clone())));
        }
    }
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    label: &str,
    width: f32,
) -> Entity {
    let button = commands
        .spawn((source::button(skin.buttons.clone(), width), control))
        .observe(activate)
        .id();
    let caption = commands
        .spawn(source::button_caption(label, skin.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
    button
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

    #[test]
    fn known_words_show_their_cell_and_the_others_stay_text() -> TestResult {
        let strip = Sign::new("images/icons-npcdialog.png", 320, 32).picture;
        for present in [true, false] {
            let folder = tempfile::tempdir()?;
            if present {
                write(folder.path(), strip)?;
            }
            let (mut app, skins) = window_app(folder.path());
            let row = app.world_mut().spawn(Node::default()).id();
            let actor = EntityRef {
                identity: [9; 16],
                generation: 2,
            };
            let words = ["quest", "yes", "Bye"].map(str::to_owned);
            keywords(
                &mut app.world_mut().commands(),
                &skins,
                row,
                1,
                actor,
                &words,
                &[],
            );
            app.world_mut().flush();
            app.update();
            let world = app.world();
            let buttons: Vec<Entity> = world
                .get::<Children>(row)
                .ok_or("no buttons")?
                .iter()
                .collect();
            let seen: Vec<_> = buttons
                .iter()
                .map(|button| {
                    (
                        cells(&app, *button, strip),
                        world.get::<Node>(*button).map(|node| node.width),
                    )
                })
                .collect();
            let cell = |x: f32| {
                if present {
                    (vec![Rect::new(x, 0., x + 32., 32.)], Some(px(35.)))
                } else {
                    (Vec::new(), Some(px(100.)))
                }
            };
            let word = (Vec::new(), Some(px(100.)));
            assert_eq!(seen, [word, cell(224.), cell(288.)]);
        }
        Ok(())
    }
}
