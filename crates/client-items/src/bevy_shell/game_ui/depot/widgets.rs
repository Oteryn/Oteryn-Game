use super::*;
use crate::bevy_shell::ui::sheet;
use crate::play::PlayLink;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui::depot::Intent;
pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    state: &State,
    panel: &DepotPanel,
) -> Entity {
    Widgets {
        commands,
        skins,
        state,
        areas: 0,
    }
    .build(panel)
}
struct Widgets<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    skins: &'a Skins,
    state: &'a State,
    areas: usize,
}
impl Widgets<'_, '_, '_> {
    fn build(&mut self, panel: &DepotPanel) -> Entity {
        let overlay = self
            .commands
            .spawn((
                GameModal,
                crate::bevy_shell::ui::window_layout::WindowLayer("depot"),
                GlobalZIndex(165),
                TabGroup {
                    order: 3,
                    modal: true,
                },
                sheet::styled(
                    "Depot",
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100.),
                        height: percent(100.),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ),
            ))
            .id();
        let root = self
            .commands
            .spawn((
                crate::bevy_shell::window_drag::DraggableDialog,
                source::frame(self.skins.frame.clone(), [4., 17., 4., 4.]),
                sheet::styled(
                    "depot.panel",
                    crate::bevy_shell::ui::window_layout::window(
                        "depot",
                        Node {
                            max_width: percent(95.),
                            max_height: percent(95.),
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                    )
                    .1,
                ),
            ))
            .id();
        self.commands.entity(overlay).add_child(root);
        source::dialog_caption(
            self.commands,
            root,
            caption("Depot — Ctrl+Shift+L", "Depozyt — Ctrl+Shift+L"),
            self.skins.font.clone(),
        );
        let enabled = panel.selected && !panel.pending;
        if panel.cross_town_selected {
            let picker = self.scroll(root);
            for towns in crate::play::feature_0037_depot::view::depot_towns().chunks(3) {
                let row = self.line(picker);
                for town in towns {
                    self.button(
                        row,
                        Kind::Request(Intent::BrowseTown(Some(town.town_id))),
                        &town.name,
                        enabled,
                    );
                }
            }
            let town = panel.reply.as_ref().and_then(|reply| reply.town);
            self.label(
                root,
                town.map_or_else(
                    || caption("Town ID", "Numer miasta").into(),
                    |id| {
                        format!(
                            "{} {id}",
                            caption("Town ID · Viewing", "Numer miasta · oglądasz")
                        )
                    },
                ),
            );
            let routing = self.line(root);
            let typed = self.state.draft.clone();
            let mut text = EditableText::new(
                typed.unwrap_or_else(|| town.map_or_else(String::new, |id| id.to_string())),
            );
            text.max_characters = Some(5);
            let field = self
                .commands
                .spawn((
                    TownField,
                    bevy::ui_widgets::TextInput,
                    text,
                    source::font(self.skins.font.clone(), false),
                    TextColor(source::TEXT_COLOR),
                    bevy::text::TextCursorStyle::default(),
                    bevy::input_focus::tab_navigation::TabIndex(0),
                    source::frame(self.skins.inset.clone(), [1.; 4]),
                    sheet::styled("depot.town", Node::default()),
                ))
                .id();
            self.commands.entity(routing).add_child(field);
            self.button(
                routing,
                Kind::OpenTown,
                caption("Open town", "Otwórz miasto"),
                enabled,
            );
            self.button(
                routing,
                Kind::Request(Intent::BrowseLocal),
                caption("Local depot", "Tutejszy depozyt"),
                enabled,
            );
        }
        if panel.inbox_selected {
            self.button(root, Kind::OpenInbox, caption("Inbox", "Skrzynka"), enabled);
        }
        let boxes = self.line(root);
        for box_number in 1..=17 {
            self.button(
                boxes,
                Kind::Request(Intent::Browse {
                    box_number,
                    page: 0,
                }),
                &format!("{} {box_number}", caption("Box", "Skrytka")),
                enabled,
            );
        }
        if let Some(reply) = &panel.reply {
            self.label(
                root,
                format!(
                    "{} {} · {} {} · {} {}",
                    caption("Box", "Skrytka"),
                    reply.box_number,
                    caption("Page", "Strona"),
                    reply.page + 1,
                    reply.total,
                    caption("items", "przedm.")
                ),
            );
            let navigation = self.line(root);
            for (label, page, available) in [
                (
                    caption("Previous", "Poprzednia"),
                    reply.page.saturating_sub(1),
                    reply.page > 0,
                ),
                (
                    caption("Next", "Następna"),
                    reply.page.saturating_add(1),
                    (reply.page + 1) * 32 < reply.total,
                ),
                (caption("Refresh", "Odśwież"), reply.page, true),
            ] {
                self.button(
                    navigation,
                    Kind::Request(Intent::Browse {
                        box_number: reply.box_number,
                        page,
                    }),
                    label,
                    enabled && available,
                );
            }
            let list = self.scroll(root);
            if reply.entries.is_empty()
                && matches!(
                    reply.outcome,
                    oteryn_client_ui::depot::DepotOutcome::Opened
                        | oteryn_client_ui::depot::DepotOutcome::Moved
                )
            {
                self.label(
                    list,
                    if reply.total == 0 {
                        caption("This depot box is empty", "Ta skrytka jest pusta")
                    } else {
                        caption("This page is empty", "Ta strona jest pusta")
                    },
                );
            }
            // Manual Sort Mode: with a deposit held, a row is the box slot it takes.
            for (index, item) in reply.entries.iter().enumerate() {
                let placeable = panel.held.is_none() || panel.placement_slot(index).is_some();
                let action = match (panel.held, placeable) {
                    (None, _) => caption("withdraw stack", "wyjmij wszystko"),
                    (Some(_), true) => caption("place here", "połóż tutaj"),
                    (Some(_), false) => caption("placement unavailable", "tu nie można"),
                };
                self.item(
                    list,
                    Kind::Request(Intent::Withdraw(index)),
                    (item.definition, item.count, action),
                    PlayLink::definition_appearance(item.definition),
                    enabled && reply.town.is_some() && placeable,
                );
            }
            self.label(
                root,
                caption(
                    "Carried items — deposit whole stack",
                    "Noszone przedmioty — odkłada się cały stos",
                ),
            );
            let carried = self.scroll(root);
            for item in deposit_items(panel) {
                let definition = item.item_definition_ref.get();
                let action = if panel.held == Some(item.handle) {
                    caption("deposit at the first slot", "odłóż na początek")
                } else {
                    caption("deposit", "odłóż")
                };
                self.item(
                    carried,
                    Kind::Request(Intent::Deposit(item.handle)),
                    (definition, item.count.get(), action),
                    Some(item.appearance_id)
                        .filter(|appearance| *appearance != 0)
                        .or_else(|| PlayLink::definition_appearance(definition)),
                    enabled && reply.town.is_some(),
                );
            }
        } else {
            self.label(
                root,
                caption(
                    "Use a nearby depot locker to access your boxes.",
                    "Użyj pobliskiej skrzyni depozytu, aby otworzyć skrytki.",
                ),
            );
        }
        self.label(root, panel.feedback);
        let footer = self.line(root);
        self.neighbour(
            footer,
            "depot.stash",
            caption("Supply Stash", "Magazyn"),
            open_stash,
        );
        self.neighbour(
            footer,
            "depot.search",
            caption("Search Locker", "Przeszukaj depozyt"),
            search_locker,
        );
        self.button(
            footer,
            Kind::Close,
            caption("Close (Esc)", "Zamknij (Esc)"),
            true,
        );
        overlay
    }
    /// A button to another window of the locker: it closes this one after it opened the other.
    fn neighbour<M>(
        &mut self,
        parent: Entity,
        name: &'static str,
        caption: &str,
        open: impl bevy::ecs::observer::IntoEntityObserver<M>,
    ) {
        let button = self
            .commands
            .spawn((
                source::button(self.skins.buttons.clone(), 145.),
                Name::new(name),
                Control {
                    generation: self.state.generation,
                    revision: self.state.revision,
                    kind: Kind::Close,
                },
                ChildOf(parent),
            ))
            .observe(open)
            .id();
        self.commands.spawn((
            ChildOf(button),
            source::button_caption(caption, self.skins.font.clone()),
        ));
    }
    fn label(&mut self, parent: Entity, value: impl Into<String>) {
        let entity = self
            .commands
            .spawn(source::text(
                value,
                source::font(self.skins.font.clone(), false),
            ))
            .id();
        self.commands.entity(parent).add_child(entity);
    }
    /// A stack with its picture, its name and what a click does with it.
    fn item(
        &mut self,
        parent: Entity,
        kind: Kind,
        (definition, count, action): (u32, u32, &str),
        appearance: Option<u16>,
        enabled: bool,
    ) {
        let name = item_facts::label(&self.state.names, definition);
        let row = self.button(
            parent,
            kind,
            &format!("{name} ×{count} — {action}"),
            enabled,
        );
        if let Some(appearance) = appearance {
            let picture = item_facts::picture(self.commands, row, appearance, count, false);
            self.commands.entity(row).insert_children(0, &[picture]);
        }
    }
    fn button(&mut self, parent: Entity, kind: Kind, caption: &str, enabled: bool) -> Entity {
        let mut button = self.commands.spawn((
            source::button(
                self.skins.buttons.clone(),
                if matches!(kind, Kind::Request(Intent::Browse { .. })) {
                    80.
                } else {
                    145.
                },
            ),
            Control {
                generation: self.state.generation,
                revision: self.state.revision,
                kind,
            },
        ));
        if !enabled {
            button.try_insert(InteractionDisabled);
        }
        if matches!(
            kind,
            Kind::Request(Intent::Withdraw(_) | Intent::Deposit(_))
        ) {
            button.try_insert(sheet::styled(
                "depot.row",
                Node {
                    width: percent(100.),
                    height: Val::Auto,
                    flex_shrink: 0.,
                    justify_content: JustifyContent::FlexStart,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ));
        }
        let entity = button.observe(activate).id();
        let text = self
            .commands
            .spawn(source::button_caption(caption, self.skins.font.clone()))
            .id();
        self.commands.entity(entity).add_child(text);
        self.commands.entity(parent).add_child(entity);
        entity
    }
    fn line(&mut self, parent: Entity) -> Entity {
        let entity = self
            .commands
            .spawn(sheet::styled(
                "depot.line",
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
            ))
            .id();
        self.commands.entity(parent).add_child(entity);
        entity
    }
    fn scroll(&mut self, parent: Entity) -> Entity {
        let area = self.areas;
        self.areas += 1;
        let offset = self.state.scrolls.get(area).copied().unwrap_or(Vec2::ZERO);
        let entity = self
            .commands
            .spawn((
                Scroll(area),
                ScrollPosition(offset),
                ScrollArea,
                sheet::styled(
                    "depot.list",
                    Node {
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
            ))
            .id();
        self.commands.entity(parent).add_child(entity);
        entity
    }
}
