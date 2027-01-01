use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{local_art::controls::Sign, ui::window_layout::ContentMenu};
use bevy::{
    input_focus::tab_navigation::TabIndex,
    text::TextCursorStyle,
    ui_widgets::{ScrollArea, TextInput},
};
#[derive(Clone, Copy)]
pub struct Widgets {
    pub transcript: Entity,
    pub keywords: Entity,
    pub message: Entity,
    pub controls: Entity,
    pub progress: Entity,
    pub repair: Entity,
    pub chat_mode: Entity,
}
pub fn build(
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
            sheet::styled(
                "npc.transcript",
                Node {
                    width: percent(100.),
                    // A short talk stands at the bottom of the list.
                    margin: UiRect::top(auto()),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .observe(history::click)
        .observe(menu::open)
        .id();
    commands.entity(transcript_parent).add_child(transcript);
    let controls = commands
        .spawn(sheet::styled(
            "npc.controls",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(controls);
    let row = commands
        .spawn((
            ScrollArea,
            sheet::styled(
                "npc.keywords",
                Node {
                    width: percent(100.),
                    overflow: Overflow::scroll_x(),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(controls),
        ))
        .id();
    let keywords = commands
        .spawn((
            sheet::styled(
                "npc.keyword_list",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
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
            sheet::styled(
                "npc.input",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(controls),
        ))
        .id();
    let frame = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "npc.words",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    ..default()
                },
            ),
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
            sheet::styled(
                "npc.message",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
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
            sheet::styled(
                "npc.progress",
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
            ),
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
pub fn keywords(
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
    commands.entity(entity).try_insert(sheet::styled(
        "npc.word_button",
        Node {
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    ));
    entity
}
pub fn button(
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
