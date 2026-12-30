use super::*;
use crate::bevy_shell::{local_art::controls::Sign, ui::window_layout::ContentMenu};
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
    pub repair: Entity,
    pub chat_mode: Entity,
}
pub(in crate::bevy_shell::game_ui::npc_shop) fn build(
    commands: &mut Commands,
    skin: &Skins,
    (panel, parent, transcript_parent): (Entity, Entity, Entity),
    generation: u64,
) -> Widgets {
    let transcript = commands
        .spawn(source::text("", source::font(skin.font.clone(), false)))
        .try_insert((
            Pickable::default(),
            ContentMenu,
            TextLayout::default(),
            Node {
                width: percent(100.),
                // A short talk stands at the bottom of the list.
                margin: UiRect::top(auto()),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .observe(history::click)
        .observe(menu::open)
        .id();
    commands.entity(transcript_parent).add_child(transcript);
    let controls = commands
        .spawn(Node {
            width: percent(100.),
            flex_direction: FlexDirection::Column,
            row_gap: px(6.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(controls);
    let row = commands
        .spawn((
            Name::new("npc.keywords"),
            ScrollArea,
            Node {
                width: percent(100.),
                height: px(35.),
                column_gap: px(5.),
                overflow: Overflow::scroll_x(),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(controls),
        ))
        .id();
    let keywords = commands
        .spawn((
            Node {
                column_gap: px(5.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(row),
        ))
        .id();
    let repair = word_button(
        commands,
        skin,
        row,
        Control {
            generation,
            target: None,
            kind: Kind::Repair,
            lines: Vec::new(),
        },
        "Repair…",
    );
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
    frame::hint(
        commands,
        skin,
        frame,
        message,
        context_caption("Type a message…", "Napisz wiadomość…"),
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
    // Beside the name, where the window has nothing else.
    let progress = commands
        .spawn(source::text("", source::font(skin.font.clone(), false)))
        .try_insert((
            Node {
                position_type: PositionType::Absolute,
                left: px(180.),
                top: px(3.),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    Widgets {
        transcript,
        keywords,
        message,
        controls,
        progress,
        chat_mode,
        repair,
    }
}
/// What an NPC offers beyond the talk, in the order of its pictures.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Service {
    Trade,
    Potions,
    Equipment,
    Sail,
    Bank,
}
pub(super) fn services(words: &[&str]) -> Vec<Service> {
    words
        .iter()
        .filter_map(|word| {
            let word = word.trim().to_ascii_lowercase();
            Some(match word.as_str() {
                "trade" => Service::Trade,
                "potions" => Service::Potions,
                "equipment" => Service::Equipment,
                "sail" => Service::Sail,
                "balance" => Service::Bank,
                word if word.starts_with("deposit") || word.starts_with("withdraw") => {
                    Service::Bank
                }
                _ => return None,
            })
        })
        .collect()
}
/// The words of the row: those every NPC understands, then those of its services.
pub(super) fn signs(services: &std::collections::BTreeSet<Service>) -> Vec<&'static str> {
    let mut words = vec!["yes", "no", "bye"];
    for service in services {
        words.extend_from_slice(match service {
            Service::Trade => &["trade"],
            Service::Potions => &["potions"],
            Service::Equipment => &["equipment"],
            Service::Sail => &["sail"],
            Service::Bank => &["withdraw", "deposit all", "balance"],
        });
    }
    words
}
/// The picture of a word. The strip's ten cells show, in this order, an anchor, three bags of
/// goods, the balance, coins going in and out, yes, no and a waving hand.
fn sign(word: &str) -> Option<Sign> {
    let cell = match word {
        "sail" => 0,
        "trade" => 1,
        "potions" => 2,
        "equipment" => 3,
        "balance" => 4,
        "deposit all" => 5,
        "withdraw" => 6,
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
    words: &[&'static str],
    lines: &[String],
) {
    for word in words {
        let control = Control {
            generation,
            target: Some(actor),
            kind: Kind::Keyword((*word).to_owned()),
            lines: lines.to_vec(),
        };
        let entity = word_button(commands, skin, parent, control, word);
        if let Some(sign) = sign(word) {
            commands
                .entity(entity)
                .try_insert((sign, HoverText((*word).to_owned())));
        }
    }
}
/// A button of the row as wide as its word; a picture makes it a square.
fn word_button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    word: &str,
) -> Entity {
    let entity = button(commands, skin, parent, control, word, 35.);
    commands.entity(entity).try_insert(Node {
        min_width: px(35.),
        height: px(35.),
        padding: UiRect::horizontal(px(5.)),
        flex_shrink: 0.,
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    });
    entity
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
            keywords(
                &mut app.world_mut().commands(),
                &skins,
                row,
                1,
                actor,
                &["quest", "yes", "bye"],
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
                    (Vec::new(), Some(auto()))
                }
            };
            let word = (Vec::new(), Some(auto()));
            assert_eq!(seen, [word, cell(224.), cell(288.)]);
        }
        Ok(())
    }
}
