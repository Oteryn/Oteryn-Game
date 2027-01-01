//! The chrome of the sidebar trackers that have no [`WidgetFrame`]: the same title bar, buttons and
//! border as a docked widget, and a title that folds the tracker to its bar.
use super::*;
use crate::bevy_shell::{
    game_ui::{
        dialog::ReportFrame,
        parts::{self, HoverText, LocalPicture},
    },
    gameplay_dialogs::popup::context_caption,
    local_art::skin::Dress,
};
use bevy::{a11y::AccessibilityNode, input_focus::tab_navigation::TabIndex};

/// A tracker with this chrome; its parts below the title bar are its content.
#[derive(Component)]
pub struct Panel;
/// The title bar of a tracker.
#[derive(Component)]
pub struct Bar;
/// The button that folds the tracker to its title bar and opens it again.
#[derive(Component)]
pub struct Fold;
/// A tracker of which only the title bar shows.
#[derive(Component)]
pub struct Folded;
/// How a part of a folded tracker was shown before.
#[derive(Component)]
pub(super) struct Away(Display);

/// A button of a title bar: its picture, the text without one, and what it does.
#[derive(Clone, Copy)]
pub struct Tool<'a>(pub &'static str, pub &'static str, pub &'a str);

/// The border of a docked widget. The node keeps its own size and padding.
pub fn panel(skins: &Skins) -> impl Bundle {
    (
        Panel,
        source::frame(skins.frame.clone(), [BORDER, HEADER + 2., BORDER, BORDER]),
        Dress::Widget,
    )
}

/// The skin of the sidebar takes the place of the general frame, as in [`frame`].
pub(super) fn skin(
    frame: Option<Res<ReportFrame>>,
    skins: Option<Res<Skins>>,
    mut panels: Query<&mut ImageNode, With<Panel>>,
) {
    let (Some(frame), Some(skins)) = (frame, skins) else {
        return;
    };
    for mut image in &mut panels {
        if image.image != frame.0 && image.image == skins.frame {
            image.image = frame.0.clone();
        }
    }
}

/// The title bar with its picture and its title; [`tool`] adds the buttons from left to right.
pub fn bar(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    icon: LocalPicture,
    title: &str,
) -> Entity {
    let bar = commands
        .spawn((
            Bar,
            ChildOf(parent),
            sheet::border_color("widget.title_bar"),
            sheet::styled(
                "widget.title_bar",
                Node {
                    width: percent(100.),
                    height: px(HEADER),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .id();
    parts::exact(commands, skins, bar, icon);
    let (place, _) = title_line(commands, skins, "widget.title", title);
    commands.entity(bar).add_child(place);
    bar
}

/// A title that ends where the buttons of its bar begin: the place and the text in it. A text is
/// cut only by the node around it.
pub fn title_line(
    commands: &mut Commands,
    skins: &Skins,
    rule: &'static str,
    title: &str,
) -> (Entity, Entity) {
    let place = commands
        .spawn((
            Pickable::IGNORE,
            sheet::styled(
                rule,
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    overflow: Overflow::clip_x(),
                    ..default()
                },
            ),
        ))
        .id();
    let text = commands
        .spawn((
            source::text(title, source::font(skins.font.clone(), false)),
            ChildOf(place),
        ))
        .try_insert(sheet::text_color(rule))
        .id();
    (place, text)
}

/// Adds a button with this control to a title bar.
pub fn tool(
    commands: &mut Commands,
    skins: &Skins,
    bar: Entity,
    Tool(key, text, label): Tool,
    control: impl Bundle,
) -> Entity {
    let rule = match key {
        "widget-minimise" | "widget-maximise" => "widget.title.minimise",
        "widget-close" => "widget.title.close",
        _ => "widget.title.button",
    };
    let slot = art::styled(commands, &skins.font, key, text, rule);
    let name = label.to_owned();
    commands
        .entity(slot)
        .try_insert((
            Button,
            TabIndex(0),
            HoverText(name.clone()),
            control,
            ChildOf(bar),
        ))
        .entry::<AccessibilityNode>()
        .and_modify(move |mut node| node.set_label(name));
    slot
}

/// Adds the button that folds the tracker. The title bar stands directly in the tracker.
pub fn fold_tool(commands: &mut Commands, skins: &Skins, bar: Entity) {
    let key = "widget-minimise";
    let label = context_caption("Minimise", "Zwiń lub rozwiń");
    tool(commands, skins, bar, Tool(key, "−", label), Fold);
}

pub(super) fn press(
    event: On<Activate>,
    folds: Query<&ChildOf, With<Fold>>,
    bars: Query<&ChildOf, With<Bar>>,
    folded: Query<(), With<Folded>>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut commands: Commands,
) {
    let Ok(root) = folds
        .get(event.entity)
        .and_then(|fold| bars.get(fold.parent()))
        .map(ChildOf::parent)
    else {
        return;
    };
    if owner.input_locked() || !guard.allows(event.entity) {
        return;
    }
    if folded.contains(root) {
        commands.entity(root).try_remove::<Folded>();
    } else {
        commands.entity(root).try_insert(Folded);
    }
}

/// A tracker builds its content again with the news of the server, so this looks at each frame.
/// The pieces of the frame lie over the tracker and stay.
pub(super) fn fold(
    mut commands: Commands,
    panels: Query<(&Children, Has<Folded>), With<Panel>>,
    bars: Query<&Children, With<Bar>>,
    mut content: Query<(Entity, &mut Node, Option<&Away>), Without<Bar>>,
    mut buttons: Query<&mut art::ArtSlot, With<Fold>>,
) {
    for (children, folded) in &panels {
        for child in children {
            if let Ok(tools) = bars.get(*child) {
                let key = if folded {
                    "widget-maximise"
                } else {
                    "widget-minimise"
                };
                for tool in tools {
                    if let Ok(mut slot) = buttons.get_mut(*tool)
                        && slot.key != key
                    {
                        slot.show(key);
                    }
                }
                continue;
            }
            let Ok((part, mut node, away)) = content.get_mut(*child) else {
                continue;
            };
            if node.position_type == PositionType::Absolute {
                continue;
            }
            match (folded, away) {
                (true, None) => {
                    commands.entity(part).try_insert(Away(node.display));
                    node.display = Display::None;
                }
                (false, Some(Away(display))) => {
                    node.display = *display;
                    commands.entity(part).try_remove::<Away>();
                }
                _ => {}
            }
        }
    }
}
