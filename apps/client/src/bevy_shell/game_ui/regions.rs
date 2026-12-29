//! Game screen region layout spawned at play start.
use super::*;

pub(in crate::bevy_shell) fn setup(
    mut commands: Commands,
    skins: Res<Skins>,
    assets: Option<Res<AssetServer>>,
    catalog: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::hud_preview::Preview>>,
) {
    let root = commands
        .spawn((
            GameRoot,
            bevy::input_focus::tab_navigation::TabGroup::new(0),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                display: Display::None,
                ..default()
            },
            GlobalZIndex(0),
        ))
        .id();
    // The status widget of the right sidebar: hitpoints and mana.
    let vitals = commands
        .spawn(Node {
            width: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            ..default()
        })
        .id();
    // Left sidebar | centre | right sidebars, every column the full window height.
    let main = commands
        .spawn(Node {
            flex_grow: 1.,
            min_width: px(0.),
            min_height: px(0.),
            height: percent(100.),
            flex_direction: FlexDirection::Column,
            ..default()
        })
        .id();
    let map_row = commands
        .spawn(Node {
            width: percent(100.),
            min_height: px(0.),
            flex_grow: 1.,
            ..default()
        })
        .id();
    let status_bar = region(&mut commands);
    // The world camera draws under this node, so the node has no background of its own.
    let world = commands
        .spawn((
            WorldRegion,
            Node {
                min_width: px(0.),
                min_height: px(0.),
                flex_grow: 1.,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    let bars = commands
        .spawn((
            Name::new("hud.action_bars"),
            Node {
                width: percent(100.),
                min_height: px(36.),
                max_height: px(156.),
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            source::frame(skins.frame.clone(), [2.; 4]),
        ))
        .id();
    let chat = commands
        .spawn((
            Name::new("hud.console"),
            source::frame(skins.frame.clone(), [2.; 4]),
            Node {
                width: percent(100.),
                height: px(150.),
                min_height: px(90.),
                max_height: percent(50.),
                flex_shrink: 0.,
                padding: UiRect::all(px(2.)),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    let column = |commands: &mut Commands, shown: bool| {
        commands
            .spawn((
                hud_panes::Column,
                Node {
                    width: px(SIDEBAR_WIDTH),
                    min_width: px(SIDEBAR_WIDTH),
                    max_width: px(SIDEBAR_WIDTH),
                    height: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    display: if shown { Display::Flex } else { Display::None },
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(67, 67, 66)),
            ))
            .id()
    };
    let left = column(&mut commands, false);
    let extra = column(&mut commands, false);
    let right = column(&mut commands, true);
    // The fixed upper part of the right sidebar: minimap, status, inventory, control buttons.
    let panel = commands
        .spawn(Node {
            width: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            padding: UiRect::axes(px(PANEL_MARGIN[0] / 3.), px(PANEL_MARGIN[1] / 2.)),
            row_gap: px(PANEL_MARGIN[1] / 2.),
            ..default()
        })
        .id();
    let widget_pane = |commands: &mut Commands| {
        let pane = commands
            .spawn((
                hud_panes::WidgetPane,
                Node {
                    width: percent(100.),
                    min_height: px(0.),
                    flex_grow: 1.,
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                bevy::ui_widgets::ScrollArea,
            ))
            .id();
        let fill = commands
            .spawn((
                hud_panes::FillPane,
                BorderColor {
                    left: Color::srgb_u8(100, 100, 99),
                    top: Color::srgb_u8(100, 100, 99),
                    right: Color::srgb_u8(33, 33, 31),
                    bottom: Color::srgb_u8(33, 33, 31),
                },
                Node {
                    border: UiRect::all(px(1.)),
                    width: percent(100.),
                    min_height: px(0.),
                    flex_grow: 1.,
                    ..default()
                },
            ))
            .id();
        commands.entity(pane).add_child(fill);
        pane
    };
    let left_widgets = widget_pane(&mut commands);
    let extra_widgets = widget_pane(&mut commands);
    let right_widgets = widget_pane(&mut commands);
    let toolbar = commands
        .spawn((
            ToolbarRegion,
            Node {
                width: percent(100.),
                min_height: px(24.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    super::super::ui::toolbar::grid::spawn(&mut commands, &skins, toolbar);
    let minimap = region(&mut commands);
    let equipment = region(&mut commands);
    let containers = region(&mut commands);
    let trade_dock = region(&mut commands);
    commands.entity(trade_dock).try_insert(trade::TradeDock);
    let battle = region(&mut commands);
    let party_dock = region(&mut commands);
    commands.entity(party_dock).try_insert(party::PartyDock);
    let skills = region(&mut commands);
    let vip = region(&mut commands);
    let analyzers = region(&mut commands);
    let analytics = region(&mut commands);
    let console_splitter = layout::spawn(&mut commands, chat, "console");
    // The minimap and the chat float as windows of their own and dock back in place.
    commands
        .entity(minimap)
        .try_insert(hud_panes::float::Floatable {
            id: hud_panes::float::MINIMAP,
            home: panel,
            index: 0,
            companion: None,
        });
    commands
        .entity(chat)
        .try_insert(hud_panes::float::Floatable {
            id: hud_panes::float::CHAT,
            home: main,
            index: 4,
            companion: Some(console_splitter),
        });
    let chat_float = art::fixed(&mut commands, &skins.font, "chat-float", Vec2::splat(14.));
    commands.entity(chat_float).try_insert((
        Name::new("Chat float"),
        bevy::ui_widgets::Button,
        hud_panes::float::FloatToggle(hud_panes::float::CHAT),
        ZIndex(1),
    ));
    commands
        .entity(chat_float)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.right = px(2.);
            node.top = px(2.);
        });
    commands.entity(chat).add_child(chat_float);
    let arrows =
        |commands: &mut Commands, side: hud_panes::Side| hud_panes::arrows(commands, &skins, side);
    let left_arrows = arrows(&mut commands, hud_panes::Side::Left);
    let right_arrows = arrows(&mut commands, hud_panes::Side::Right);
    commands
        .entity(root)
        .add_children(&[left, main, extra, right]);
    commands
        .entity(main)
        .add_children(&[status_bar, map_row, bars, console_splitter, chat]);
    commands
        .entity(map_row)
        .add_children(&[left_arrows, world, right_arrows]);
    commands.entity(left).add_child(left_widgets);
    let frame = assets
        .as_deref()
        .and_then(|assets| viewport::sidebar_texture(assets, catalog.as_deref()))
        .unwrap_or_else(|| skins.frame.clone());
    commands.insert_resource(super::analyser::ReportFrame(frame.clone()));
    #[cfg(feature = "live-ui")]
    let offline = preview.is_some();
    #[cfg(not(feature = "live-ui"))]
    let offline = false;
    if !offline {
        guide_column(&mut commands, &skins, extra, frame.clone());
    }
    commands.entity(extra).add_child(extra_widgets);
    commands.entity(right).add_children(&[panel, right_widgets]);
    commands
        .entity(panel)
        .add_children(&[minimap, vitals, equipment, toolbar]);
    // Tibia sidebars.json: battleList, container, skills and vip open in this order; party,
    // trackers, analysers and trade dock below them and stay empty until opened.
    let mut docked = Vec::new();
    for (widget, content) in [
        (hud_panes::Widget::BattleList, battle),
        (hud_panes::Widget::Containers, containers),
        (hud_panes::Widget::Skills, skills),
        (hud_panes::Widget::Vip, vip),
        (hud_panes::Widget::AnalyticsSelector, analytics),
    ] {
        docked.push(hud_panes::frame(
            &mut commands,
            &skins,
            widget,
            content,
            frame.clone(),
        ));
    }
    for view in 0..=hud_panes::containers::CORPSE {
        let content = region(&mut commands);
        docked.push(hud_panes::frame(
            &mut commands,
            &skins,
            hud_panes::Widget::Container(view),
            content,
            frame.clone(),
        ));
    }
    docked.extend([party_dock, trade_dock, analyzers]);
    commands.entity(right_widgets).insert_children(0, &docked);
    commands.insert_resource(GameRegions {
        vitals,
        minimap,
        equipment,
        containers,
        battle,
        skills,
        vip,
        analyzers,
        chat,
        bars,
        world,
    });
    commands.insert_resource(StatusBar(status_bar));
    commands.insert_resource(Sidebar {
        left,
        extra,
        left_widgets,
        extra_widgets,
        right_widgets,
        analytics,
    });
}

pub(super) fn region(commands: &mut Commands) -> Entity {
    commands
        .spawn(Node {
            width: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            ..default()
        })
        .id()
}

#[derive(Component)]
struct MissionSummary;

fn guide_column(commands: &mut Commands, skins: &Skins, parent: Entity, frame: Handle<Image>) {
    use crate::bevy_shell::ui::Control;
    for (title, icon, height, rows) in [
        (
            "Player Guide",
            "control-player-guide",
            218.,
            vec![
                ("Quest Log and Tracker", Control::Quests),
                ("Basics", Control::Notices),
                ("Combat and Hunting", Control::Panel("battle")),
            ],
        ),
        ("Quest Tracker", "control-quest-tracker", 92., vec![]),
    ] {
        let root = commands
            .spawn((
                source::frame(frame.clone(), [4., 17., 4., 4.]),
                Node {
                    width: percent(100.),
                    height: px(height),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(3.)),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ))
            .id();
        commands.entity(parent).add_child(root);
        let bar = commands
            .spawn((
                bevy::ui_widgets::Button,
                BackgroundColor(Color::srgba_u8(40, 40, 39, 158)),
                Node {
                    height: px(16.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    column_gap: px(4.),
                    ..default()
                },
            ))
            .id();
        let symbol = art::fixed(commands, &skins.font, icon, Vec2::splat(12.));
        let label = commands
            .spawn((source::text(
                oteryn_client_ui::localization::tr(title),
                guide_font(skins),
            ),))
            .id();
        commands.entity(symbol).try_insert(Pickable::IGNORE);
        commands.entity(label).try_insert(Node {
            flex_grow: 1.,
            ..default()
        });
        let fold = art::fixed(commands, &skins.font, "widget-minimise", Vec2::splat(12.));
        commands
            .entity(fold)
            .try_insert(bevy::ui_widgets::Button)
            .observe(
                move |event: On<bevy::ui_widgets::Activate>,
                      mut commands: Commands,
                      modal: super::modal::ModalGuard| {
                    if modal.allows(event.entity) {
                        commands.queue(move |world: &mut World| {
                            if let Some(mut node) = world.get_mut::<Node>(root) {
                                node.height = if node.height == px(height) {
                                    px(22.)
                                } else {
                                    px(height)
                                };
                            }
                        });
                    }
                },
            );
        commands.entity(bar).add_children(&[symbol, label, fold]);
        commands.entity(root).add_child(bar);
        if rows.is_empty() {
            commands.entity(bar).observe(
                |e: On<bevy::ui_widgets::Activate>,
                 owner: NonSend<HostOwner>,
                 modal: super::modal::ModalGuard| {
                    if !owner.modal_active()
                        && modal.allows(e.entity)
                        && let Some(p) = &owner.play
                    {
                        p.link.open_quest_tracker();
                    }
                },
            );
            let body = commands
                .spawn((
                    MissionSummary,
                    source::text("", guide_font(skins)),
                    Node {
                        margin: UiRect::all(px(6.)),
                        ..default()
                    },
                ))
                .id();
            commands.entity(root).add_child(body);
            continue;
        }
        let bind = |commands: &mut Commands, id, control| {
            commands.entity(id).observe(
                move |e: On<bevy::ui_widgets::Activate>,
                      mut owner: NonSendMut<HostOwner>,
                      modal: super::modal::ModalGuard| {
                    if owner.play.is_some() && !owner.modal_active() && modal.allows(e.entity) {
                        crate::bevy_shell::ui::toolbar::open_toolbar(&mut owner, control);
                    }
                },
            );
        };
        bind(commands, bar, Control::Notices);
        for (i, (caption, control)) in rows.into_iter().enumerate() {
            if i < 2 {
                let info = commands
                    .spawn((
                        source::text(
                            oteryn_client_ui::localization::tr(if i == 0 {
                                "Quests"
                            } else {
                                "Other topics:"
                            }),
                            guide_font(skins),
                        ),
                        Node {
                            margin: UiRect {
                                left: px(5.),
                                top: px(if i == 0 { 10. } else { 18. }),
                                bottom: px(4.),
                                ..default()
                            },
                            ..default()
                        },
                    ))
                    .id();
                commands.entity(root).add_child(info);
            }
            let row = commands
                .spawn((
                    GuideRow,
                    bevy::picking::hover::Hovered::default(),
                    bevy::ui_widgets::Button,
                    BackgroundColor(Color::srgba_u8(83, 83, 82, 112)),
                    BorderColor::all(Color::srgb_u8(37, 37, 36)),
                    Node {
                        height: px(if i == 0 { 45. } else { 21. }),
                        margin: UiRect::axes(px(5.), px(2.)),
                        border: UiRect::all(px(1.)),
                        align_items: AlignItems::Center,
                        padding: UiRect::left(px(6.)),
                        ..default()
                    },
                ))
                .id();
            let text = commands
                .spawn((source::text(
                    oteryn_client_ui::localization::tr(caption),
                    guide_font(skins),
                ),))
                .id();
            commands.entity(row).add_child(text);
            commands.entity(root).add_child(row);
            bind(commands, row, control);
        }
    }
}

pub(super) fn install_guide(app: &mut App) {
    app.add_systems(Update, (mission_summary, guide_hover));
}

fn mission_summary(
    owner: NonSend<HostOwner>,
    time: Res<Time>,
    mut next: Local<f64>,
    mut summaries: Query<(&InheritedVisibility, &mut Text), With<MissionSummary>>,
) {
    if time.elapsed_secs_f64() < *next {
        return;
    }
    let Some(play) = &owner.play else { return };
    for (visible, mut label) in &mut summaries {
        if !visible.get() {
            continue;
        }
        *next = time.elapsed_secs_f64() + 0.5;
        let panel = play.link.quest_panel();
        let lines = oteryn_client_ui::quest_log::tracker_lines(&panel)
            .into_iter()
            .take(3)
            .map(|line| panel.title(line.quest_index).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        if label.0 != lines {
            label.0 = lines;
        }
    }
}

fn guide_font(skins: &Skins) -> TextFont {
    source::font(skins.font.clone(), false)
}

#[derive(Component)]
struct GuideRow;

fn guide_hover(
    mut rows: Query<
        (
            &bevy::picking::hover::Hovered,
            Has<bevy::ui::Pressed>,
            &mut BackgroundColor,
        ),
        With<GuideRow>,
    >,
) {
    for (hover, pressed, mut bg) in &mut rows {
        bg.set_if_neq(BackgroundColor(match (pressed, hover.0) {
            (true, _) => Color::srgb_u8(43, 43, 42),
            (_, true) => Color::srgb_u8(89, 89, 87),
            _ => Color::srgba_u8(83, 83, 82, 112),
        }));
    }
}

#[cfg(test)]
mod resize_tests;
