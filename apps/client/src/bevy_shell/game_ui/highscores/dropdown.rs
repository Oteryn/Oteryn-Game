use super::*;
use bevy::ui_widgets::{Button, ScrollArea};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Filter {
    World,
    Protection,
    Category,
    Vocation,
}
impl Filter {
    fn width(self) -> f32 {
        match self {
            Self::World | Self::Protection => 240.,
            // The two shortcut buttons share the same 240px slot with the selector.
            Self::Category | Self::Vocation => 240. - 2. * (18. + 1.),
        }
    }
}

pub(super) fn selector(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    action: Action,
    panel: &HighscoresPanel,
    filter: Filter,
    caption: &str,
) {
    let (previous, next) = match filter {
        Filter::World | Filter::Protection => (Kind::Refresh, Kind::Refresh),
        Filter::Category => (Kind::PreviousCategory, Kind::Category),
        Filter::Vocation => (Kind::PreviousVocation, Kind::Vocation),
    };
    let enabled = request_action(panel, next).is_some()
        && (filter != Filter::Protection || !panel.battleye.is_empty());
    let group = commands
        .spawn(Node {
            height: px(20.),
            flex_shrink: 0.,
            column_gap: px(1.),
            ..default()
        })
        .id();
    commands.entity(parent).add_child(group);
    if previous != Kind::Refresh {
        widgets::button(commands, skin, group, action, previous, "<", 18., enabled);
    }
    let anchor = commands
        .spawn(Node {
            width: px(filter.width()),
            height: px(20.),
            ..default()
        })
        .id();
    commands.entity(group).add_child(anchor);
    let trigger = widgets::button(
        commands,
        skin,
        anchor,
        action,
        Kind::Menu(filter),
        caption,
        filter.width(),
        enabled,
    );
    // Use the source button's text colour without depending on a Unicode symbol font.
    for i in 0..4 {
        let arrow = commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    right: px(6. + i as f32),
                    top: px(8. + i as f32),
                    width: px(7. - 2. * i as f32),
                    height: px(1.),
                    ..default()
                },
                BackgroundColor(source::TEXT_COLOR),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(trigger).add_child(arrow);
    }
    if next != Kind::Refresh {
        widgets::button(commands, skin, group, action, next, ">", 18., enabled);
    }
}

pub(super) fn open(
    commands: &mut Commands,
    skin: &Skins,
    anchor: Entity,
    action: Action,
    filter: Filter,
    panel: &HighscoresPanel,
    state: &State,
) -> Entity {
    let menu_width = if filter == Filter::World { 382. } else { 240. };
    // All popup entities belong to the anchor and vanish on a panel revision.
    let popup = commands
        .spawn((
            // Escape the filter row's stacking context above the ranking overlay (158).
            GlobalZIndex(159),
            Node {
                position_type: PositionType::Absolute,
                top: percent(100.),
                left: px(if filter == Filter::Category { -19. } else { 0. }),
                width: px(menu_width),
                ..default()
            },
        ))
        .id();
    commands.entity(anchor).add_child(popup);
    let outside = commands
        .spawn((
            Button,
            Action {
                kind: Kind::Dismiss,
                ..action
            },
            Node {
                position_type: PositionType::Absolute,
                left: Val::Vw(-100.),
                top: Val::Vh(-100.),
                width: Val::Vw(200.),
                height: Val::Vh(200.),
                ..default()
            },
        ))
        .observe(activate)
        .id();
    commands.entity(popup).add_child(outside);
    let list = commands
        .spawn((
            ScrollArea,
            ZIndex(1),
            BackgroundColor(Color::srgb_u8(34, 34, 34)),
            Node {
                width: percent(100.),
                max_height: px(166.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                padding: px(2.).all(),
                ..default()
            },
        ))
        .id();
    commands.entity(popup).add_child(list);
    let mut option = |kind, label: &str, selected| {
        let entity = widgets::button(
            commands,
            skin,
            list,
            action,
            kind,
            widgets::term(label),
            menu_width - 4.,
            true,
        );
        if selected {
            commands.entity(entity).try_insert(bevy::ui::Checked);
        }
    };
    match filter {
        Filter::Protection => {
            for p in [
                None,
                Some(Protection::Protected),
                Some(Protection::ProtectedSinceLaunch),
                Some(Protection::Unprotected),
                Some(Protection::Unknown),
            ] {
                option(Kind::Protection(p), status_text(p), p == state.protection);
            }
        }
        Filter::World => {
            use oteryn_client_runtime::highscores::catalogue::BattlEyeStatus;
            use widgets::{local, term};
            let worlds = &state.worlds;
            if panel.catalogue_selected {
                let mut any = false;
                for entry in oteryn_client_ui::highscores_catalogue::world_choices(panel) {
                    if state
                        .protection
                        .is_some_and(|p| panel.battleye.get(&entry.world) != Some(&p))
                    {
                        continue;
                    }
                    any = true;
                    let mut caption = format!(
                        "{} ({})",
                        model::world_label(Some(entry.world), worlds),
                        term(entry.world_type.label())
                    );
                    if let Some(status) = panel.battleye.get(&entry.world) {
                        caption.push_str(term(match status {
                            BattlEyeStatus::Unknown => " · BattlEye status unpublished",
                            BattlEyeStatus::Unprotected => " · BattlEye unprotected",
                            BattlEyeStatus::Protected => " · BattlEye protected",
                            BattlEyeStatus::ProtectedSinceLaunch => {
                                " · BattlEye protected since launch"
                            }
                        }));
                    }
                    option(
                        Kind::World(Some(entry.world)),
                        &caption,
                        panel.world == Some(entry.world),
                    );
                }
                if !any {
                    option(
                        Kind::Dismiss,
                        local("No matching worlds", "Brak pasujących światów"),
                        false,
                    );
                }
            } else {
                for world in std::iter::once(None).chain(worlds.iter().map(|(id, _)| Some(*id))) {
                    option(
                        Kind::World(world),
                        &format!(
                            "{}: {}",
                            local("World", "Świat"),
                            model::world_label(world, worlds)
                        ),
                        panel.world == world,
                    );
                }
            }
        }
        Filter::Category => {
            for &(id, label) in
                oteryn_client_ui::highscores_loyalty::categories(panel.loyalty_selected).iter()
            {
                option(Kind::PickCategory(id), label, id == panel.category);
            }
        }
        Filter::Vocation => {
            for (id, label) in oteryn_client_ui::highscores::VOCATIONS.iter().enumerate() {
                option(
                    Kind::PickVocation(id as u32),
                    label,
                    id as u32 == panel.vocation,
                );
            }
        }
    }
    popup
}

pub(super) fn status_text(status: Option<Protection>) -> &'static str {
    use widgets::local;
    match status {
        None => local("All", "Wszystkie"),
        Some(Protection::Unknown) => local("Unknown", "Brak danych"),
        Some(Protection::Protected) => local("Protected", "Chronione"),
        Some(Protection::Unprotected) => local("Unprotected", "Bez ochrony"),
        Some(Protection::ProtectedSinceLaunch) => local("Since launch", "Od uruchomienia"),
    }
}
