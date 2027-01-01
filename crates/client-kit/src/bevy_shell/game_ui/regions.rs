//! Game screen region layout spawned at play start.
use super::*;
use crate::bevy_shell::ui::{sheet, window_tree};

pub fn setup(
    mut commands: Commands,
    skins: Res<Skins>,
    assets: Option<Res<AssetServer>>,
    catalog: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
    local: Option<Res<crate::bevy_shell::local_art::LocalArt>>,
    live: Option<Res<window_tree::Live>>,
) {
    let root = commands
        .spawn((
            GameRoot,
            bevy::input_focus::tab_navigation::TabGroup::new(0),
            sheet::styled(
                "hud.root",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    display: Display::None,
                    ..default()
                },
            ),
            GlobalZIndex(0),
        ))
        .id();
    // Left sidebar | centre | right sidebars, every column the full window height.
    let main = commands
        .spawn(sheet::styled(
            "hud.main",
            Node {
                flex_grow: 1.,
                height: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    let map_row = commands
        .spawn(sheet::styled(
            "hud.map_row",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                // The slots of the side bars take the row's height and never ask for more.
                flex_basis: px(0.),
                ..default()
            },
        ))
        .id();
    let status_bar = region(&mut commands);
    // The world camera draws under this node, so the node has no background of its own.
    let world = commands
        .spawn((
            WorldRegion,
            sheet::styled(
                "hud.world",
                Node {
                    flex_grow: 1.,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id();
    let bars = commands
        .spawn((
            sheet::styled(
                "hud.action_bars",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    overflow: Overflow::clip(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            source::frame(skins.frame.clone(), [2.; 4]),
        ))
        .id();
    let chat = commands
        .spawn((
            source::frame(skins.frame.clone(), [2.; 4]),
            sheet::styled(
                "hud.console",
                Node {
                    width: percent(100.),
                    height: px(150.),
                    min_height: px(90.),
                    max_height: percent(50.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id();
    let column = |commands: &mut Commands, shown: bool| {
        commands
            .spawn((
                hud_panes::Column,
                sheet::styled(
                    "sidebar",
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
                ),
                sheet::background("sidebar"),
            ))
            .id()
    };
    let left = column(&mut commands, false);
    let extra = column(&mut commands, false);
    let right = column(&mut commands, true);
    // The fixed upper part of the right sidebar: minimap, status, inventory, control buttons.
    let (_, tree) = window_tree::SIDE_PANEL.tree(live.as_deref());
    let upper = window_tree::build(&mut commands, &skins, tree);
    let panel = upper.root;
    commands
        .entity(panel)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.padding = UiRect::axes(px(PANEL_MARGIN[0] / 3.), px(PANEL_MARGIN[1] / 2.));
            node.row_gap = px(PANEL_MARGIN[1] / 2.);
            // A rule of the look sheet wins over the computed margins.
            *node = sheet::layout("sidebar.panel", node.clone());
        });
    // The status widget: hitpoints and mana.
    let vitals = upper.slot("vitals").entity;
    let equipment = upper.slot("equipment").entity;
    let map_slot = upper.slot("minimap");
    let minimap = map_slot.entity;
    let widget_pane = |commands: &mut Commands| {
        let pane = commands
            .spawn((
                hud_panes::WidgetPane,
                sheet::styled(
                    "sidebar.widgets",
                    Node {
                        width: percent(100.),
                        flex_grow: 1.,
                        flex_direction: FlexDirection::Column,
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                ),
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
                sheet::styled(
                    "hud.sidebar_rest",
                    Node {
                        width: percent(100.),
                        flex_grow: 1.,
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(pane).add_child(fill);
        pane
    };
    let left_widgets = widget_pane(&mut commands);
    let extra_widgets = widget_pane(&mut commands);
    let right_widgets = widget_pane(&mut commands);
    let toolbar = upper.slot("toolbar").entity;
    commands.entity(toolbar).try_insert(ToolbarRegion);
    super::super::ui::toolbar::grid::spawn(&mut commands, &skins, toolbar);
    let containers = region(&mut commands);
    let trade_dock = region(&mut commands);
    commands.entity(trade_dock).try_insert(TradeDock);
    let battle = region(&mut commands);
    let party_dock = region(&mut commands);
    commands.entity(party_dock).try_insert(PartyDock);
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
            home: map_slot.parent,
            index: map_slot.index,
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
        .and_then(|assets| viewport::panel_texture(assets, catalog.as_deref(), local.as_deref()))
        .unwrap_or_else(|| skins.frame.clone());
    commands.insert_resource(super::dialog::ReportFrame(frame.clone()));
    commands.entity(extra).add_child(extra_widgets);
    commands.entity(right).add_children(&[panel, right_widgets]);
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
    // The open containers and the battle lists that the player adds come after them.
    for widget in hud_panes::Widget::ALL
        .into_iter()
        .filter(|widget| widget.comes_and_goes())
    {
        let content = region(&mut commands);
        docked.push(hud_panes::frame(
            &mut commands,
            &skins,
            widget,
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

pub fn region(commands: &mut Commands) -> Entity {
    commands
        .spawn(sheet::styled(
            "hud.region",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id()
}
