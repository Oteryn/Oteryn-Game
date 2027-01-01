//! The filter buttons above the rows of one battle list.
use super::super::super::{art, hud_panes};
use super::*;

/// What the filter buttons of one list are drawn from.
pub struct Panel<'a> {
    pub index: usize,
    pub list: &'a BattleListPreferences,
    pub generation: u64,
    pub show_monk: bool,
    /// The list stands in a window with a header of its own, which holds the menu button.
    pub docked: bool,
    pub skins: &'a Skins,
    pub icons: Option<&'a art::LocalIcons>,
    pub images: Option<&'a Assets<Image>>,
}

impl Panel<'_> {
    pub fn spawn(&self, commands: &mut Commands) -> Entity {
        let button_size = sheet::scaled("battle.filters.button")
            .width
            .unwrap_or_default();
        let filters = self.holder(commands, button_size);
        let rows = self.rows(commands, filters);
        let buttons = battle_filters(otui::BATTLE_CLICKS)
            .into_iter()
            .filter(|spec| self.show_monk || spec.id != "hideMonks")
            .enumerate();
        for (position, spec) in buttons {
            if self.list.filters_collapsed {
                break;
            }
            let slot = self.button(
                commands,
                button_size,
                (Command::BattleFilter(spec.filter), spec.icon),
                Some((spec.abbreviation, spec.label)),
            );
            if hidden(spec.filter, self.list) {
                commands
                    .entity(slot)
                    .try_insert((bevy::ui::Checked, filter_edge(true, false, false)));
            }
            if self.docked {
                commands
                    .entity(slot)
                    .try_insert(Name::new("battle.filters.button"));
            }
            commands
                .entity(rows[usize::from(position >= 6)])
                .add_child(slot);
        }
        // Six 20 px cells and five 2 px gaps. Standalone lists also need a menu button.
        if !self.docked {
            let menu = (Command::BattleMenu, "battle-sort");
            let slot = self.button(commands, button_size, menu, None);
            commands
                .entity(slot)
                .entry::<Node>()
                .and_modify(|mut node| node.margin = UiRect::left(Val::Auto));
            commands.entity(rows[0]).add_child(slot);
        }
        filters
    }

    fn holder(&self, commands: &mut Commands, button_size: f32) -> Entity {
        let filters = commands
            .spawn(sheet::styled(
                "battle.filters.plain",
                Node {
                    width: percent(100.),
                    display: if self.docked && self.list.filters_collapsed {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    min_height: px(if self.docked {
                        otui::FILTER_H
                    } else {
                        button_size
                    }),
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    row_gap: sheet::layout("battle.filters", Node::default()).row_gap,
                    ..default()
                },
            ))
            .id();
        if !self.docked {
            return filters;
        }
        commands
            .entity(filters)
            .try_insert(Name::new("battle.filters"))
            .try_insert(BorderColor {
                bottom: Color::srgb_u8(99, 99, 99),
                ..default()
            })
            .entry::<Node>()
            .and_modify(|mut node| {
                node.margin.top = px((otui::FILTER_TOP - hud_panes::HEADER).max(0.));
                node.min_height = px(otui::FILTER_H + otui::FILTER_SEPARATOR);
                // Both OTUI bottom-to-top anchors share a pixel with the previous box.
                node.height =
                    px(otui::FILTER_H + otui::FILTER_SPACER + otui::FILTER_SEPARATOR - 2.);
                node.border.bottom = px(1.);
                node.flex_shrink = 1.;
            });
        commands.entity(filters).with_child((
            Pickable::IGNORE,
            sheet::styled(
                "battle.filters.line",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: px((otui::FILTER_SEPARATOR - 1.).max(0.)),
                    ..default()
                },
            ),
            sheet::background("battle.filters.line"),
        ));
        filters
    }

    fn rows(&self, commands: &mut Commands, filters: Entity) -> [Entity; 2] {
        let gap = sheet::layout("battle.filters.row", Node::default()).column_gap;
        [(); 2].map(|()| {
            let row = commands
                .spawn(sheet::styled(
                    "battle.filters.plain_row",
                    Node {
                        width: percent(100.),
                        column_gap: gap,
                        ..default()
                    },
                ))
                .id();
            commands.entity(filters).add_child(row);
            if self.docked {
                commands
                    .entity(row)
                    .try_insert(sheet::styled("battle.filters.row", Node::default()));
            }
            row
        })
    }

    fn button(
        &self,
        commands: &mut Commands,
        edge: f32,
        (command, key): (Command, &'static str),
        caption: Option<(&'static str, &'static str)>,
    ) -> Entity {
        let size = Vec2::splat(edge);
        let native = self
            .icons
            .and_then(|icons| icons.get(key))
            .filter(|(_, mode)| *mode == 0 && caption.is_some())
            .and_then(|(handle, _)| Some((handle, self.images?.get(handle)?.size())));
        let slot = if let Some((handle, dimensions)) = native {
            filter_icon::spawn(commands, key, handle, dimensions, edge)
        } else if let Some((fallback, _)) = caption {
            art::spawn(commands, &self.skins.font, key, fallback, size)
        } else {
            art::fixed(commands, &self.skins.font, key, size)
        };
        let tooltip = battle_label(caption.map_or("Battle list menu", |(_, label)| label));
        commands
            .entity(slot)
            .try_insert((
                HudAction {
                    generation: self.generation,
                    command,
                },
                hud_panes::OfList(self.index),
                bevy::ui_widgets::Button,
                FilterButton(tooltip),
                bevy::picking::hover::Hovered::default(),
                filter_edge(false, false, false),
                bevy::input_focus::tab_navigation::TabIndex(0),
            ))
            .entry::<bevy::a11y::AccessibilityNode>()
            .and_modify(move |mut node| node.set_label(tooltip));
        commands
            .entity(slot)
            .entry::<Node>()
            .and_modify(|mut node| node.border = UiRect::all(px(1.)));
        slot
    }
}
