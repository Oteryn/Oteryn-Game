//! HUD widget setup and the combat control column.
use super::*;
use crate::bevy_shell::local_art::{Art, skin::Dress};
use crate::bevy_shell::ui::{sheet, window_tree};

/// The player's own pictures of the health and mana bars, empty and full.
const VITAL_TRACK: Art = Art::new("images/hitpoints-manapoints-bar-border.png", 94, 11);
const VITAL_BARS: [Art; 2] = [
    Art::new("images/hitpoints-bar-filled.png", 94, 11),
    Art::new("images/mana-bar-filled.png", 94, 11),
];

// Static vertical shading only. Vitals updates change the existing fill width.
fn vital_ramp([top, middle, highlight, base]: [[u8; 3]; 4]) -> BackgroundGradient {
    let stop =
        |[r, g, b]: [u8; 3], offset: f32| ColorStop::new(Color::srgb_u8(r, g, b), percent(offset));
    BackgroundGradient::from(LinearGradient::to_bottom(vec![
        stop(top, 0.),
        stop(middle, 46.),
        stop(highlight, 82.),
        stop(base, 100.),
    ]))
}

#[allow(clippy::too_many_arguments)] // Setup builds every HUD region from its optional containers once.
pub fn setup(
    mut commands: Commands,
    regions: Res<super::super::GameRegions>,
    sidebar: Option<Res<super::super::Sidebar>>,
    status_bar: Option<Res<super::super::StatusBar>>,
    skins: Res<Skins>,
    overlay: Res<DevOverlay>,
    hierarchy: Query<&ChildOf>,
    children: Query<&Children>,
    live: Option<Res<window_tree::Live>>,
) {
    commands
        .entity(regions.vitals)
        .try_insert(sheet::named("vitals"));
    commands
        .entity(regions.vitals)
        .try_insert((sheet::background("vitals"), sheet::border_color("vitals")));
    let font = source::font(skins.font.clone(), false);
    let row = |commands: &mut Commands| {
        commands
            .spawn(sheet::styled(
                "vitals.line",
                Node {
                    height: px(STATUS_ICON.y),
                    ..default()
                },
            ))
            .id()
    };
    let vitals = commands
        .spawn((
            VitalsGrid,
            sheet::styled(
                "vitals.grid",
                Node {
                    display: Display::Grid,
                    grid_template_columns: vec![GridTrack::flex(1.)],
                    // 12 px rows centred at y=12 and y=26.
                    height: px(otui::VITAL_H),
                    grid_template_rows: RepeatedGridTrack::px(2, 12.),
                    row_gap: px(otui::VITAL_GAP),
                    padding: UiRect {
                        top: px(otui::VITAL_TOP),
                        ..UiRect::horizontal(px(8. - SIDE_INSET))
                    },
                    ..default()
                },
            ),
        ))
        .id();
    // The classic bars have an independent visibility switch. Keep them out
    // of the resources panel so the latter can safely be collapsed.
    if let Ok(parent) = hierarchy.get(regions.equipment)
        && let Ok(siblings) = children.get(parent.parent())
        && let Some(index) = siblings.iter().position(|id| id == regions.equipment)
    {
        commands
            .entity(parent.parent())
            .insert_children(index, &[vitals]);
    } else {
        commands.entity(regions.vitals).add_child(vitals);
    }
    for (mana, ramp, key) in [
        (
            false,
            [[128, 49, 48], [206, 73, 71], [255, 122, 118], [204, 91, 88]],
            "status-health",
        ),
        (
            true,
            [[52, 48, 132], [76, 72, 207], [128, 124, 255], [95, 92, 206]],
            "status-mana",
        ),
    ] {
        let line = row(&mut commands);
        commands
            .entity(line)
            .entry::<Node>()
            .and_modify(|mut line| {
                line.height = px(12.);
                line.column_gap = px(0.);
            });
        let icon = super::super::art::fixed(&mut commands, &skins.font, key, STATUS_ICON);
        let track = commands
            .spawn((
                sheet::styled(
                    "vitals.bar",
                    Node {
                        width: px(STATUS_BAR.x),
                        height: px(STATUS_BAR.y),
                        border_radius: BorderRadius::all(px(STATUS_BAR.y / 2.)),
                        margin: UiRect {
                            left: px(otui::BAR_LEFT),
                            right: px(otui::BAR_RIGHT),
                            ..default()
                        },
                        ..default()
                    },
                ),
                vital_ramp([[37, 67, 133], [65, 81, 115], [92, 95, 101], [82, 83, 87]]),
                sheet::border_color("vitals.bar"),
                Dress::Back(VITAL_TRACK),
            ))
            .id();
        let fill = commands
            .spawn((
                VitalFill(mana),
                sheet::styled(
                    "vitals.bar.fill",
                    Node {
                        border_radius: BorderRadius::all(px(STATUS_BAR.y / 2.)),
                        ..default()
                    },
                ),
                vital_ramp(ramp),
                Dress::Filled(VITAL_BARS[usize::from(mana)]),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(track).add_child(fill);
        let label = commands
            .spawn((
                VitalLabel(mana),
                source::text("—", font.clone()),
                sheet::styled(
                    "vitals.bar.value",
                    Node {
                        width: px(STATUS_VALUE),
                        ..default()
                    },
                ),
            ))
            .try_insert((
                TextLayout::justify(Justify::Left),
                sheet::text_color("vitals.bar.value"),
            ))
            .id();
        commands.entity(line).add_children(&[icon, track, label]);
        commands.entity(vitals).add_child(line);
    }
    let resources = commands
        .spawn((
            ResourceLine,
            sheet::background("vitals.resources"),
            source::text("", font.clone()),
            sheet::styled(
                "vitals.resources",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
        ))
        .try_insert(TextLayout::no_wrap())
        .id();
    commands.entity(regions.vitals).add_child(resources);
    let monk = row(&mut commands);
    commands.entity(monk).try_insert((
        MonkRow,
        crate::bevy_shell::hints::LensHudTarget::Monk,
        crate::bevy_shell::hints::Hint::default(),
        bevy::picking::hover::Hovered::default(),
    ));
    commands
        .entity(monk)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.display = Display::None;
        });
    let harmony =
        super::super::art::fixed(&mut commands, &skins.font, "status-harmony", STATUS_ICON);
    commands
        .entity(harmony)
        .try_insert((HarmonyIcon, Visibility::Inherited));
    let label = commands
        .spawn((MonkLabel, source::text("", font.clone())))
        .try_insert(TextColor(Color::WHITE))
        .id();
    let serene = super::super::art::fixed(&mut commands, &skins.font, "status-serene", STATUS_ICON);
    commands
        .entity(serene)
        .try_insert((SereneIcon, Visibility::Hidden));
    commands
        .entity(monk)
        .add_children(&[harmony, label, serene]);
    commands.entity(regions.vitals).add_child(monk);
    // The condition row sits in the status bar over the game window when there is one.
    let conditions = status_bar.map_or(regions.vitals, |bar| {
        top_bar::setup(&mut commands, &skins, bar.0)
    });
    status_icons::setup(&mut commands, &skins, conditions, regions.world);
    status_icons::setup_live_feedback(&mut commands, &skins, regions.vitals);
    combat_column(&mut commands, &skins, regions.equipment);
    death_report::spawn(&mut commands, &skins, regions.world);
    if overlay.0 {
        let status = commands
            .spawn((
                InfoText::Status,
                source::text("", font.clone()),
                sheet::named("hud.status_text"),
                GlobalZIndex(5),
            ))
            .try_insert((sheet::text_color("hud.status_text"), TextLayout::default()))
            .id();
        commands.entity(regions.world).add_child(status);
    }
    if let Some(sidebar) = sidebar {
        let tools = analytics_selector(&mut commands, &skins, live.as_deref());
        commands.entity(sidebar.analytics).add_child(tools);
    }
}

/// The analytics selector with the edit of the file that it shows.
#[derive(Component)]
pub(super) struct Selector(u64);

/// Builds the analytics selector again after an edit of its layout.
pub(super) fn follow_layout(
    mut commands: Commands,
    skins: Res<Skins>,
    live: Option<Res<window_tree::Live>>,
    shown: Query<(Entity, &Selector, &ChildOf)>,
    children: Query<&Children>,
) {
    let (edit, _) = window_tree::ANALYTICS_SELECTOR.tree(live.as_deref());
    for (old, _, parent) in shown.iter().filter(|(_, shown, _)| shown.0 != edit) {
        let index = children
            .get(parent.parent())
            .ok()
            .and_then(|children| children.iter().position(|child| child == old))
            .unwrap_or_default();
        commands.entity(old).despawn();
        let tools = analytics_selector(&mut commands, &skins, live.as_deref());
        commands
            .entity(parent.parent())
            .insert_children(index, &[tools]);
    }
}

/// The analytics selector widget: one button per analyser and its report.
fn analytics_selector(
    commands: &mut Commands,
    skins: &Skins,
    live: Option<&window_tree::Live>,
) -> Entity {
    use super::super::hud_panes::{BORDER, HEADER};
    use oteryn_client_ui::analyser::Tool;
    let (edit, tree) = window_tree::ANALYTICS_SELECTOR.tree(live);
    let built = window_tree::build(commands, skins, tree);
    commands
        .entity(built.root)
        .try_insert(Selector(edit))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.max_width = px(otui::SELECTOR_BUTTON_W + otui::SELECTOR_X - BORDER);
            node.padding = UiRect {
                top: px(otui::SELECTOR_Y - HEADER),
                left: px(otui::SELECTOR_X - BORDER),
                ..default()
            };
        });
    for (button, action) in built.buttons {
        let Some(tool) = Tool::ALL.into_iter().find(|tool| tool.key() == action) else {
            continue;
        };
        commands
            .entity(button)
            .try_insert((
                super::HudAction {
                    generation: 0,
                    command: Command::Analyser(tool),
                },
                super::super::AnalyserSelector(tool),
            ))
            .entry::<Node>()
            .and_modify(|mut node| {
                node.height = px(otui::SELECTOR_BUTTON_H);
                node.min_height = px(otui::SELECTOR_BUTTON_H);
            });
    }
    built.root
}

// OTUI anchors touch the last pixel of the previous control, unlike CSS grid gaps.
const POSTURE_GAP: f32 = if COMBAT_GAP >= 1. {
    COMBAT_GAP - 1.
} else {
    0.
};
/// The equipment begins one pixel below the top of its widget.
const POSTURE_TOP: f32 = 1.;
const POSTURE_WIDTH: f32 = 2. * COMBAT_BUTTON + POSTURE_GAP;

/// What a button of the combat column does, shown beside the pointer.
fn combat_hint(
    command: Command,
) -> (
    bevy::picking::hover::Hovered,
    crate::bevy_shell::hints::Hint,
) {
    use crate::bevy_shell::gameplay_dialogs::popup::context_caption as caption;
    let text = match command {
        Command::Chase(ChaseMode::Stand) => {
            caption("Stand while fighting", "Stój w miejscu podczas walki")
        }
        Command::Chase(ChaseMode::Chase) => caption("Chase opponent", "Goń przeciwnika"),
        Command::Fight(FightMode::Offensive) => caption("Full Attack", "Pełny atak"),
        Command::Fight(FightMode::Balanced) => caption("Balanced", "Równowaga"),
        Command::Fight(FightMode::Defensive) => caption("Full Defense", "Pełna obrona"),
        Command::ToggleExpert => caption("Expert Mode", "Tryb eksperta"),
        Command::Secure(_) => caption("Secure Mode", "Tryb bezpieczny"),
        Command::Expert(0) => caption("Dove Mode", "Tryb gołębia"),
        Command::Expert(1) => caption("White Hand Mode", "Tryb białej dłoni"),
        Command::Expert(2) => caption("Yellow Hand Mode", "Tryb żółtej dłoni"),
        Command::Expert(_) => caption("Red Fist Mode", "Tryb czerwonej pięści"),
        Command::Stop => caption("Stop", "Zatrzymaj"),
        _ => "",
    };
    (
        bevy::picking::hover::Hovered::default(),
        crate::bevy_shell::hints::Hint(text.into()),
    )
}

/// The combat column of the inventory widget, docked at the right of the equipment.
pub fn combat_column(commands: &mut Commands, skins: &Skins, equipment: Entity) {
    commands
        .entity(equipment)
        .try_insert(InventoryPart::Root)
        .try_insert(sheet::styled(
            "equipment.backdrop",
            Node {
                min_height: px(INVENTORY_HEIGHT),
                padding: UiRect {
                    left: px(3.),
                    right: px(COMBAT_COLUMN + 7. - SIDE_INSET),
                    ..default()
                },
                ..default()
            },
        ));
    let column = commands
        .spawn((
            InventoryPart::Column,
            sheet::styled(
                "Combat controls",
                Node {
                    right: px(7. - SIDE_INSET),
                    top: px(POSTURE_TOP),
                    height: px(INVENTORY_HEIGHT - POSTURE_TOP),
                    width: px(COMBAT_COLUMN),
                    row_gap: px(POSTURE_GAP),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(equipment).add_child(column);
    // The states of the character below the equipment, level with Stop.
    let states = status_icons::states_box(commands, skins, "Equipment status icons");
    commands
        .entity(states)
        .try_insert(InventoryPart::States)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(6.);
            node.bottom = px(0.);
        });
    commands.entity(equipment).add_child(states);
    let grid = |commands: &mut Commands, rows: u16| {
        commands
            .spawn(sheet::styled(
                "equipment.combat.grid",
                Node {
                    display: Display::Grid,
                    grid_auto_flow: GridAutoFlow::Column,
                    grid_template_rows: RepeatedGridTrack::px(rows, COMBAT_BUTTON),
                    grid_auto_columns: vec![GridTrack::px(COMBAT_BUTTON)],
                    column_gap: px(POSTURE_GAP),
                    row_gap: px(if rows == 2 { 1. } else { POSTURE_GAP }),
                    margin: UiRect::top(px(if rows == 2 { 1. } else { 0. })),
                    ..default()
                },
            ))
            .id()
    };
    // The reference client's order: the chase mode and the expert toggle, beside them the fight
    // modes that only Oteryn has, the full width PvP secure mode
    // button, the expert PvP modes and Stop last.
    let modes = grid(commands, 3);
    commands
        .entity(modes)
        .try_insert((InventoryPart::Modes, Name::new("combat.postures")));
    let secure = button(
        commands,
        skins,
        0,
        Command::Secure(true),
        "PvP",
        COMBAT_COLUMN,
    );
    commands.entity(secure).try_insert((
        CombatControl,
        combat_hint(Command::Secure(true)),
        BorderColor::all(Color::NONE),
        Name::new("Secure mode"),
        InventoryPart::Secure,
    ));
    commands
        .entity(secure)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.height = px(21.);
            node.margin.top = px(3.);
        });
    let icon = super::super::art::fixed(commands, &skins.font, "combat-secure", Vec2::splat(14.));
    commands.entity(secure).add_child(icon);
    let pvp = grid(commands, 2);
    commands
        .entity(pvp)
        .try_insert((ExpertControls, Name::new("Expert PvP controls")));
    let stop = button(commands, skins, 0, Command::Stop, "Stop", COMBAT_COLUMN);
    commands
        .entity(stop)
        .try_insert(InventoryPart::Stop)
        .try_insert((
            CombatControl,
            combat_hint(Command::Stop),
            BorderColor::all(Color::NONE),
        ));
    // Keep Stop aligned below the equipment grid even with expert modes collapsed.
    commands
        .entity(stop)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.margin.top = Val::Auto;
            node.height = px(13.);
            node.min_height = px(13.);
            node.padding = UiRect::all(px(0.));
        });
    commands
        .entity(column)
        .add_children(&[modes, secure, pvp, stop]);
    for (parent, command, key) in [
        (modes, Command::Chase(ChaseMode::Stand), "combat-stand"),
        (modes, Command::Chase(ChaseMode::Chase), "combat-chase"),
        (modes, Command::ToggleExpert, "combat-expert"),
        (
            modes,
            Command::Fight(FightMode::Offensive),
            "combat-offensive",
        ),
        (
            modes,
            Command::Fight(FightMode::Balanced),
            "combat-balanced",
        ),
        (
            modes,
            Command::Fight(FightMode::Defensive),
            "combat-defensive",
        ),
        (pvp, Command::Expert(0), "combat-pvp-dove"),
        (pvp, Command::Expert(2), "combat-pvp-yellowhand"),
        (pvp, Command::Expert(1), "combat-pvp-whitehand"),
        (pvp, Command::Expert(3), "combat-pvp-redfist"),
    ] {
        let slot = super::super::art::fixed(commands, &skins.font, key, Vec2::splat(COMBAT_BUTTON));
        commands.entity(slot).try_insert((
            CombatControl,
            combat_hint(command),
            HudAction {
                generation: 0,
                command,
            },
            bevy::ui_widgets::Button,
            BorderColor::all(Color::NONE),
        ));
        if matches!(command, Command::ToggleExpert) {
            commands
                .entity(slot)
                .try_insert(Name::new("Show expert PvP controls"));
        }
        if parent == modes {
            commands.entity(slot).try_insert(PostureCell::of(command));
        }
        commands.entity(parent).add_child(slot);
    }
}

#[derive(Component)]
pub struct VitalsGrid;
#[derive(Component)]
pub struct ResourceLine;

// Keep the numbers intact even in the 176 px sidebar with the largest UI font.
fn resource_caption(parts: &[String], polish: bool, delta: i8) -> String {
    if parts.len() >= 3 {
        return parts
            .iter()
            .map(|part| match part.split_once(' ') {
                Some(("Soul", value)) => format!("{}:{value}", if polish { "D" } else { "S" }),
                Some(("Stamina", value)) => format!("{}:{value}", if polish { "K" } else { "St" }),
                Some(("Combo", value)) => format!("{}:{value}", if polish { "S" } else { "C" }),
                _ => part.clone(),
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    let mut next = parts.join(if delta > 0 { " " } else { "   " });
    if polish {
        next = next
            .replace("Soul ", "Dusza ")
            .replace("Stamina ", "Kond. ")
            .replace("Combo ", "Seria ");
    }
    if delta >= 2 && parts.len() == 2 {
        next = next.replace("Kond. ", "K:").replace("Stamina ", "St:");
    }
    next
}

#[test]
fn compact_resource_labels_preserve_all_values() {
    let parts = [
        "Soul 100".to_string(),
        "Stamina 41:08".to_string(),
        "Combo 3/5".to_string(),
    ];
    assert_eq!(
        resource_caption(&parts[..2], true, 0),
        "Dusza 100   Kond. 41:08"
    );
    assert_eq!(
        resource_caption(&parts[..2], true, 1),
        "Dusza 100 Kond. 41:08"
    );
    assert_eq!(resource_caption(&parts[..2], true, 2), "Dusza 100 K:41:08");
    assert_eq!(resource_caption(&parts, true, 2), "D:100 K:41:08 S:3/5");
    assert_eq!(resource_caption(&parts, false, 2), "S:100 St:41:08 C:3/5");
    assert_eq!(resource_caption(&[], true, 2), "");
}

/// Resource captions, disjoint from the vitals grid.
type ResourceLines<'w, 's> = Query<
    'w,
    's,
    (&'static mut Node, &'static mut Text),
    (With<ResourceLine>, Without<VitalsGrid>),
>;

pub(super) fn project_resources(
    typography: Option<Res<source::Typography>>,
    owner: NonSend<HostOwner>,
    mut stamina_poll: Local<Option<(u64, std::time::Instant)>>,
    mut grids: Query<&mut Node, With<VitalsGrid>>,
    mut resources: ResourceLines,
) {
    let Some(play) = &owner.play else {
        return;
    };
    let prefs = &owner.settings.preferences;
    let visibility = if prefs.classic_status_bars {
        Display::Grid
    } else {
        Display::None
    };
    for mut node in &mut grids {
        if node.display != visibility {
            node.display = visibility;
        }
    }
    let options = &prefs.resource_hud;
    // The Bevy sidebar runs independently of the legacy resource HUD.
    if prefs.status_panel_visible && options.stamina {
        let generation = owner.generation();
        if stamina_poll.is_none_or(|(session, last)| {
            session != generation || last.elapsed() >= std::time::Duration::from_secs(30)
        }) {
            play.link.request_hud_stamina();
            *stamina_poll = Some((generation, std::time::Instant::now()));
        }
    } else {
        *stamina_poll = None;
    }
    let vitals = play.link.actor_vitals();
    let mut parts = Vec::new();
    if options.soul
        && let Some(vitals) = vitals
    {
        parts.push(format!("Soul {}", vitals.soul));
    }
    if options.stamina
        && let Some(minutes) = play.link.hud_stamina_minutes()
    {
        parts.push(format!("Stamina {:02}:{:02}", minutes / 60, minutes % 60));
    }
    if options.combo
        && let Some(vitals) = vitals
    {
        parts.push(format!("Combo {}/5", vitals.harmony));
    }
    let next = resource_caption(
        &parts,
        oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl,
        typography.as_deref().map_or(0, |theme| theme.delta),
    );
    let display = if next.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    for (mut node, mut text) in &mut resources {
        if node.display != display {
            node.display = display;
        }
        if text.0 != next {
            text.0.clone_from(&next);
        }
    }
}

#[derive(Component)]
pub(super) enum InventoryPart {
    Root,
    Column,
    Modes,
    Secure,
    Stop,
    States,
}

/// The fixed place of a posture button. A hidden expert toggle must not move its neighbours.
#[derive(Component, Clone, Copy)]
pub(super) struct PostureCell {
    column: i16,
    row: i16,
}
impl PostureCell {
    fn of(command: Command) -> Self {
        let (column, row) = match command {
            Command::Chase(ChaseMode::Stand) => (1, 1),
            Command::Chase(ChaseMode::Chase) => (1, 2),
            Command::Fight(FightMode::Offensive) => (2, 1),
            Command::Fight(FightMode::Balanced) => (2, 2),
            Command::Fight(FightMode::Defensive) => (2, 3),
            _ => (1, 3),
        };
        Self { column, row }
    }
}

/// Reflow the existing controls; never replace focused buttons or their observers.
pub(super) fn project_inventory(
    widget: Res<EquipmentWidget>,
    mut parts: Query<(&InventoryPart, &mut Node)>,
    mut cells: Query<(&PostureCell, &mut Node), Without<InventoryPart>>,
    mut previous: Local<Option<bool>>,
) {
    let small = widget.minimised;
    if *previous == Some(small) {
        return;
    }
    *previous = Some(small);
    for (cell, mut node) in &mut cells {
        let (column, row) = if small {
            (cell.row, cell.column)
        } else {
            (cell.column, cell.row)
        };
        node.grid_column = GridPlacement::start(column);
        node.grid_row = GridPlacement::start(row);
    }
    for (part, mut node) in &mut parts {
        match part {
            InventoryPart::Root => {
                node.min_height = px(if small { otui::SMALL } else { INVENTORY_HEIGHT });
                node.padding.right = px(if small { 110. } else { COMBAT_COLUMN } + 7. - SIDE_INSET);
            }
            InventoryPart::Column => {
                node.width = px(if small { 110. } else { COMBAT_COLUMN });
                node.top = px(POSTURE_TOP);
                node.height = px(if small {
                    58.
                } else {
                    INVENTORY_HEIGHT - POSTURE_TOP
                });
            }
            InventoryPart::Modes => {
                node.grid_auto_flow = if small {
                    GridAutoFlow::Row
                } else {
                    GridAutoFlow::Column
                };
                node.grid_template_rows =
                    RepeatedGridTrack::px(if small { 2 } else { 3 }, COMBAT_BUTTON);
                node.grid_template_columns = if small {
                    RepeatedGridTrack::px(3, COMBAT_BUTTON)
                } else {
                    Vec::new()
                };
                node.justify_content = if small {
                    JustifyContent::Start
                } else {
                    JustifyContent::End
                };
                node.column_gap = px(if small { 1. } else { POSTURE_GAP });
                node.width = if small { px(62.) } else { Val::Auto };
            }
            // The small panel has no room beside Stop.
            InventoryPart::States => {
                node.display = if small { Display::None } else { Display::Flex };
            }
            InventoryPart::Secure | InventoryPart::Stop => {
                node.position_type = if small {
                    PositionType::Absolute
                } else {
                    PositionType::Relative
                };
                node.right = if small { px(0.) } else { Val::Auto };
                if matches!(part, InventoryPart::Secure) {
                    node.top = if small { px(0.) } else { Val::Auto };
                    node.margin.top = px(if small { 0. } else { 3. });
                } else {
                    node.width = px(if small { COMBAT_COLUMN } else { POSTURE_WIDTH });
                    node.align_self = AlignSelf::FlexEnd;
                    node.margin.top = if small { px(0.) } else { Val::Auto };
                    node.bottom = if small { px(0.) } else { Val::Auto };
                }
            }
        }
    }
}
