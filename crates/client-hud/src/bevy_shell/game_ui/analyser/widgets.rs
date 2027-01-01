use super::super::{art, otui};
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{input_focus::tab_navigation::TabGroup, ui_widgets::ScrollArea};
use oteryn_client_ui_bevy as source;

#[derive(Component, Clone, Copy)]
pub struct Resize {
    pub body: Entity,
    nav: Entity,
    overlay: Entity,
    pub compact: f32,
    expand: bool,
}

pub(super) fn resize(
    event: On<Activate>,
    controls: Query<&Resize>,
    nodes: Query<&Node>,
    guard: ModalGuard,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(button) = controls.get(event.entity) else {
        return;
    };
    let (compact, expand) = (button.compact, button.expand);
    let Ok(node) = nodes.get(button.body) else {
        return;
    };
    let expanded = if expand {
        node.height == px(compact)
    } else {
        node.display == Display::None && node.height != px(compact)
    };
    commands
        .entity(button.nav)
        .entry::<Node>()
        .and_modify(move |mut nav| {
            nav.display = if expanded {
                Display::Flex
            } else {
                Display::None
            };
        });
    if expand {
        commands
            .entity(button.body)
            .try_insert(ScrollPosition::default());
    }
    if expand || node.display == Display::None {
        commands
            .entity(button.overlay)
            .try_insert(navigation::Reveal);
    }
    commands
        .entity(button.body)
        .entry::<Node>()
        .and_modify(move |mut node| {
            if expand {
                node.display = Display::Flex;
                node.height = if node.height == px(compact) {
                    px(288.)
                } else {
                    px(compact)
                };
            } else {
                node.display = if node.display == Display::None {
                    Display::Flex
                } else {
                    Display::None
                };
            }
        });
}

#[path = "summary.rs"]
mod summary;
pub use summary::LevelBar;

#[derive(Component)]
pub struct Reading;

pub(super) struct Summary {
    root: Entity,
    caption: Entity,
    rows: Vec<(Entity, String)>,
    pub polish: Option<bool>,
    meters: [Meter; 2],
    level_bar: Option<Entity>,
    /// Hundredths of a percent of the current level, which the Experience bar shows.
    pub level: Option<u16>,
}

impl Summary {
    pub fn update(
        &mut self,
        commands: &mut Commands,
        skins: &Skins,
        panel: oteryn_client_ui::analyser::Panel,
        polish: bool,
        level: Option<u16>,
    ) {
        self.level = level;
        let title = title(panel.tool);
        let options = [
            (Section::DpsGauge, Section::DpsGraph, Rate::Dps),
            (Section::HpsGauge, Section::HpsGraph, Rate::Hps),
        ]
        .map(|(g, c, r)| {
            (
                panel
                    .display
                    .visible(g)
                    .then(|| panel.display.targets.get(&r).copied().unwrap_or(0)),
                panel.display.visible(c),
            )
        });
        let tool = panel.tool;
        let impact = tool == Tool::Impact;
        // The hunt with raw experience has two more rows above its hourly ones.
        let hourly = if tool == Tool::Hunting && panel.display.visible(Section::HuntingRawXp) {
            3
        } else {
            2
        };
        let chart = match tool {
            Tool::Loot => Some((
                Some((Rate::Loot, Section::LootGauge)),
                Some(Section::LootGraph),
            )),
            Tool::Supply => Some((
                Some((Rate::Supply, Section::SupplyGauge)),
                Some(Section::SupplyGraph),
            )),
            Tool::Xp => Some((Some((Rate::Xp, Section::XpGauge)), Some(Section::XpGraph))),
            Tool::Input => Some((None, Some(Section::InputGraph))),
            Tool::Damage | Tool::Healing => Some((None, None)),
            _ => None,
        }
        .map(|(gauge, section)| {
            let goal = gauge.and_then(|(rate, flag)| {
                panel
                    .display
                    .visible(flag)
                    .then(|| panel.display.targets.get(&rate).copied().unwrap_or(0))
            });
            (goal, section.is_none_or(|s| panel.display.visible(s)))
        });
        let targets = [Rate::Dps, Rate::Hps].map(|r| panel.display.targets.get(&r).copied());
        let currency_target = panel
            .display
            .targets
            .get(
                &(if tool == Tool::Supply {
                    Rate::Supply
                } else {
                    Rate::Loot
                }),
            )
            .copied();
        let (mut data, history) = if tool == Tool::Party {
            (summary::party(&panel, polish), Default::default())
        } else {
            oteryn_client_ui::analyser::compact_with_history(panel, polish)
        };
        let row_count = data.len();
        let chart_rate = data
            .iter()
            .find(|(k, _)| matches!(*k, "XP/h" | "PD/h" | "Per Hour" | "Na godzinę"))
            .and_then(|(_, v)| v.trim_end_matches(" gp").parse::<f64>().ok())
            .unwrap_or_default();
        if let Some((Some(_), _)) = chart
            && !data.is_empty()
            && tool != Tool::Xp
        {
            data.push((
                if polish { "Cel" } else { "Target" },
                currency_target.map_or_else(|| "-".into(), |v| format!("{v} gp")),
            ));
        }
        let rates = [1, 5].map(|i| {
            data.get(i)
                .and_then(|(_, v)| v.parse::<f64>().ok())
                .unwrap_or_default()
        });
        // A high is a single confirmed hit/heal, not a sampled maximum DPS.
        // Show the actual target next to each rate without changing the meter data.
        // Each half becomes total, peak, highest hit, target and rate.
        if impact && data.len() == 8 {
            for i in [1, 0] {
                let base = i * 4;
                data[base + 1..base + 4].rotate_left(1);
                let label = match (i, polish) {
                    (0, true) => "Cel DPS",
                    (0, false) => "Target DPS",
                    (_, true) => "Cel HPS",
                    (_, false) => "Target HPS",
                };
                let goal = targets[i].map_or_else(|| "-".into(), |v| v.to_string());
                data.insert(base + 3, (label, goal));
            }
        }
        if self.polish != Some(polish) || self.rows.len() != data.len() {
            commands.entity(self.caption).try_insert(Text::new(title));
            self.polish = Some(polish);
            self.rows.clear();
            self.meters = default();
            self.level_bar = None;
            commands.entity(self.root).despawn_children();
            for (index, (mut label, value)) in data.into_iter().enumerate() {
                if (impact && index % 5 == 0) || (tool == Tool::Input && index == 0) {
                    let heading = if tool == Tool::Input {
                        if polish {
                            "Przyjęte obrażenia"
                        } else {
                            "Received Damage"
                        }
                    } else {
                        label
                    };
                    summary::heading(
                        commands,
                        self.root,
                        skins,
                        heading,
                        if index == 0 { 0. } else { 4. },
                    );
                    label = if polish { "Razem" } else { "Total" };
                }
                match (tool, index) {
                    (Tool::Loot | Tool::Supply, 2) => summary::divider(commands, self.root, 10.),
                    (Tool::Impact, 3 | 8) => summary::divider(commands, self.root, 4.),
                    (Tool::Hunting | Tool::Session, i) if i == 1 || i == hourly => {
                        summary::divider(commands, self.root, 17.)
                    }
                    _ => {}
                }
                let row = commands
                    .spawn(sheet::styled(
                        "analyser.value",
                        Node {
                            width: percent(100.),
                            height: px(summary::row_height(tool, index, row_count)),
                            flex_shrink: 0.,
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::SpaceBetween,
                            ..default()
                        },
                    ))
                    .id();
                let key = commands
                    .spawn((
                        source::text(format!("{label}:"), source::font(skins.font.clone(), false)),
                        sheet::styled(
                            "analyser.reading.name",
                            Node {
                                overflow: Overflow::clip(),
                                ..default()
                            },
                        ),
                    ))
                    .id();
                let number = commands
                    .spawn((
                        Reading,
                        source::text(&value, source::font(skins.font.clone(), false)),
                        sheet::styled(
                            "analyser.reading.value",
                            Node {
                                flex_shrink: 0.,
                                ..default()
                            },
                        ),
                    ))
                    .id();
                commands
                    .entity(number)
                    .try_insert(TextColor(summary::value_colour(label, &value)));
                commands.entity(row).add_children(&[key, number]);
                self.rows.push((number, value));
                if impact && matches!(label, "DPS" | "HPS") {
                    let i = usize::from(label == "HPS");
                    self.meters[i] = Meter::spawn(commands, self.root, tool, i, skins, Some(row));
                } else {
                    commands.entity(self.root).add_child(row);
                }
            }
            if !self.rows.is_empty() {
                if tool == Tool::Xp {
                    self.level_bar = Some(summary::level_bar(commands, self.root));
                }
                if chart.is_some() {
                    self.meters[0] = Meter::spawn(commands, self.root, tool, 0, skins, None);
                }
                if matches!(tool, Tool::Input | Tool::Party) {
                    summary::divider(commands, self.root, 5.);
                }
            }
        } else {
            for ((entity, old), (label, next)) in self.rows.iter_mut().zip(data) {
                if *old != next {
                    commands.entity(*entity).try_insert((
                        Text::new(&next),
                        TextColor(summary::value_colour(label, &next)),
                    ));
                    *old = next;
                }
            }
        }
        if let Some(bar) = self.level_bar {
            // `XPAnalyser:setupLevel` counts whole percents.
            let progress = f32::from(level.unwrap_or_default() / 100);
            commands
                .entity(bar)
                .entry::<Node>()
                .and_modify(move |mut n| n.width = percent(progress));
        }
        if let Some(options) = chart {
            self.meters[0].sync(commands, options, chart_rate, &history[0]);
        }
        if impact {
            for (i, m) in self.meters.iter_mut().enumerate() {
                m.sync(commands, options[i], rates[i], &history[i]);
            }
        }
    }
}

#[path = "meter.rs"]
mod meter;
use meter::Meter;

pub(super) struct Widgets {
    pub summary: Summary,
    pub key: (u64, Tool),
    pub overlay: Entity,
    pub report: Entity,
    pub text: String,
    pub boss_rows: Option<Entity>,
    pub boss_links: Vec<boss_rows::Line>,
    /// The text behind each boss and what it shows.
    pub boss_times: Vec<(Entity, String)>,
    pub needs_cooldowns: bool,
    pub tracker_filter: Option<Entity>,
}
pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    tool: Tool,
    capabilities: oteryn_client_ui::analyser::Capabilities,
) -> Widgets {
    let compact = compact_height(tool);
    let overlay = commands
        .spawn((
            Overlay(tool),
            navigation::Reveal,
            TabGroup {
                order: 2,
                modal: false,
            },
            sheet::styled(
                "analyser.report",
                Node {
                    max_width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            sheet::border_color("analyser.report"),
            sheet::background("analyser.report"),
        ))
        .id();
    let header = commands
        .spawn((
            sheet::styled(
                "analyser.report.title",
                Node {
                    height: px(otui::REPORT_HEADER),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            sheet::background("analyser.report.title"),
        ))
        .id();
    let badge = match tool {
        Tool::Hunting => "hunt",
        Tool::Xp => "xp",
        Tool::Impact => "impact",
        Tool::Input => "shield",
        Tool::Party => "party",
        Tool::Loot => "coins",
        Tool::Supply => "potion",
        Tool::LootTracker => "drop",
        Tool::Bosses => "boss",
        _ => "chart",
    };
    let glyph = art::styled(
        commands,
        &skins.font,
        format!("report-{badge}"),
        "",
        "analyser.report.icon",
    );
    commands.entity(glyph).try_insert(Pickable::IGNORE);
    commands.entity(header).add_child(glyph);
    let mut caption_font = source::font(skins.font.clone(), false);
    caption_font.font_size = bevy::text::FontSize::Px(if title(tool).chars().count() > 15 {
        9.
    } else {
        11.
    });
    let caption = commands
        .spawn((
            source::text(title(tool), caption_font),
            sheet::styled(
                "analyser.report.caption",
                Node {
                    flex_grow: 1.,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id();
    commands
        .entity(caption)
        .try_insert(TextLayout::linebreak(bevy::text::LineBreak::NoWrap));
    commands.entity(caption).try_insert((
        Pickable::IGNORE,
        sheet::text_color("analyser.report.caption"),
    ));
    commands.entity(header).add_child(caption);
    // Keep reports and all configuration fields in the same scroll surface:
    // no overlapping floating windows and no hidden keyboard-only actions.
    let panel = commands
        .spawn((
            ScrollArea,
            ScrollPosition::default(),
            sheet::styled(
                "analyser.report.body",
                Node {
                    height: px(compact),
                    width: percent(100.),
                    flex_shrink: 0.,
                    padding: UiRect {
                        left: px(5.),
                        right: px(super::super::otui::SCROLL_W + super::super::otui::SCROLL_RIGHT),
                        bottom: px(3.),
                        ..default()
                    },
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
        ))
        .id();
    let scroll = commands
        .spawn(sheet::styled(
            "analyser.scroll",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    let nav = navigation::spawn(commands, skins, panel, scroll);
    commands
        .entity(header)
        .try_insert((
            Pickable::default(),
            crate::bevy_shell::ui::window_layout::ContentMenu,
            menu::Header {
                generation,
                tool,
                resize: Resize {
                    body: panel,
                    nav,
                    overlay,
                    compact,
                    expand: true,
                },
            },
        ))
        .observe(menu::show);
    let viewport = commands
        .spawn(sheet::styled(
            "analyser.viewport",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .add_child(panel)
        .id();
    super::super::hud_panes::scroll::spawn(commands, viewport, None, panel);
    commands
        .entity(overlay)
        .add_children(&[header, nav, viewport]);
    for (index, key) in ["battle-sort", "widget-minimise", "widget-close"]
        .into_iter()
        .enumerate()
    {
        let text = art::fallback(key);
        let name = "analyser.report.button";
        let button = art::styled(commands, &skins.font, key, text, name);
        commands.entity(button).try_insert((
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
        ));
        if index == 2 {
            commands.entity(button).try_insert(Control {
                generation,
                tool,
                reset: false,
            });
            commands
                .entity(button)
                .try_insert(super::super::hud_panes::room::DockClose);
        } else if index == 0 {
            commands
                .entity(button)
                .try_insert(menu::Trigger(header))
                .observe(menu::toggle);
        } else {
            commands
                .entity(button)
                .try_insert(Resize {
                    body: panel,
                    nav,
                    overlay,
                    compact,
                    expand: index == 0,
                })
                .observe(resize);
        }
        commands.entity(header).add_child(button);
    }
    let summary_root = commands
        .spawn(sheet::styled(
            "analyser.summary",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(scroll).add_child(summary_root);
    if tool == Tool::LootTracker {
        drop_rows::spawn(commands, scroll, generation);
    }
    if tool == Tool::Party {
        member_rows::spawn(commands, scroll, generation);
    }
    let report = commands
        .spawn((
            Report,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .try_insert((
            TextLayout {
                linebreak: bevy::text::LineBreak::WordOrCharacter,
                ..default()
            },
            sheet::styled(
                "analyser.report.text",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::text_color("analyser.report.text"),
        ))
        .id();
    let mut list = |shown: bool| {
        shown.then(|| {
            let rows = commands
                .spawn(sheet::styled(
                    "analyser.rows",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
                .id();
            commands.entity(scroll).add_child(rows);
            rows
        })
    };
    let boss_rows = list(tool == Tool::Bosses);
    commands.entity(scroll).add_child(report);
    if tool == Tool::Input {
        source_rows::spawn(commands, scroll, generation);
    }
    commands.entity(panel).add_child(scroll);
    let tracker_filter =
        (tool == Tool::LootTracker).then(|| tracker::build(commands, skins, panel, generation));
    let goal = matches!(tool, Tool::Xp | Tool::Hunting | Tool::Session);
    let prices = matches!(
        tool,
        Tool::Loot | Tool::Supply | Tool::Hunting | Tool::Session | Tool::Party
    );
    let rates = Rate::CONTROLS.iter().filter(|(owner, _, _)| *owner == tool);
    let has_rate = rates.clone().next().is_some();
    if goal || prices || has_rate || matches!(tool, Tool::Input | Tool::Bosses | Tool::Kills) {
        let inputs = commands
            .spawn(sheet::styled(
                "analyser.fields",
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        for (index, label) in [
            (0, "XP still needed"),
            (1, "Item number"),
            (2, "Unit price"),
            (3, "Paste party hunt log"),
            (4, "Member name"),
            (5, "Extra supply cost"),
            (6, "Rate target"),
            (7, "New report file path"),
            (8, "Boss name"),
            (9, "Creature race number"),
            (10, "Kill target"),
        ] {
            if (index == 0 && !goal)
                || ((1..=2).contains(&index) && !prices)
                || ((3..=5).contains(&index) && tool != Tool::Party)
                || (index == 6 && !has_rate)
                || (index == 7 && tool != Tool::Hunting)
                || (index == 8 && tool != Tool::Bosses)
                || (index >= 9 && tool != Tool::Kills)
            {
                continue;
            }
            let group = commands
                .spawn(sheet::styled(
                    "analyser.target.group",
                    Node {
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
                .id();
            let label = commands
                .spawn((
                    source::text(
                        labels::translate(label),
                        source::font(skins.font.clone(), false),
                    ),
                    labels::Label(label),
                ))
                .id();
            let field = commands
                .spawn((
                    ConfigField(index, tool),
                    bevy::ui_widgets::TextInput,
                    bevy::text::EditableText {
                        allow_newlines: index == 3,
                        max_characters: Some(match index {
                            3 => oteryn_client_ui::analyser::party_import::MAX_HUNT_LOG_BYTES + 1,
                            4 | 8 => 128,
                            7 => 4096,
                            _ => 20,
                        }),
                        ..default()
                    },
                    bevy::text::TextCursorStyle::default(),
                    source::font(skins.font.clone(), false),
                    TextColor(source::TEXT_COLOR),
                    bevy::input_focus::tab_navigation::TabIndex(0),
                    sheet::styled(
                        "analyser.field",
                        Node {
                            width: percent(100.),
                            overflow: Overflow::clip(),
                            height: px(if index == 3 { 64. } else { 24. }),
                            ..default()
                        },
                    ),
                    BackgroundColor(Color::srgb(0.05, 0.05, 0.05)),
                ))
                .id();
            commands.entity(group).add_children(&[label, field]);
            if index == 8 {
                let clear = art::fixed(commands, &skins.font, "widget-close", Vec2::splat(12.));
                commands
                    .entity(clear)
                    .try_insert((
                        bevy::ui_widgets::Button,
                        bevy::input_focus::tab_navigation::TabIndex(0),
                        boss_rows::ClearSearch(field),
                    ))
                    .observe(boss_rows::clear_search)
                    .entry::<Node>()
                    .and_modify(|mut node| {
                        node.position_type = PositionType::Absolute;
                        node.right = px(4.);
                        node.bottom = px(6.);
                    });
                commands.entity(group).add_child(clear);
            }
            commands.entity(inputs).add_child(group);
        }
        if tool == Tool::Bosses {
            // The search stands above the rows that it filters.
            commands.entity(panel).insert_children(0, &[inputs]);
        } else {
            commands.entity(panel).add_child(inputs);
        }
        let actions = commands
            .spawn(sheet::styled(
                "analyser.choices",
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        let mut controls = vec![
            (ConfigKind::Goal, "Set XP goal"),
            (ConfigKind::Loot, "Set loot value"),
            (ConfigKind::Supply, "Set supply cost"),
            (ConfigKind::Split, "Calculate split"),
            (ConfigKind::Cost, "Apply extra cost"),
            (ConfigKind::Include(false), "Exclude member"),
            (ConfigKind::Include(true), "Include member"),
        ];
        controls.retain(|(kind, _)| match kind {
            ConfigKind::Goal => goal,
            ConfigKind::Loot | ConfigKind::Supply => prices,
            _ => tool == Tool::Party,
        });
        if matches!(tool, Tool::Hunting | Tool::Input | Tool::Party) {
            controls.push((ConfigKind::Copy, "Copy report"));
        }
        if tool == Tool::Hunting {
            controls.extend([
                (ConfigKind::Save(false), "Save hunt report"),
                (ConfigKind::Save(true), "Export hunt JSON"),
            ]);
        }
        if tool == Tool::Party {
            controls.extend([
                (ConfigKind::Handoff, "Send to Loot Splitter"),
                (ConfigKind::CopySplit, "Copy settlement instructions"),
            ]);
            if capabilities.party_valuation {
                use oteryn_session::analyser_party::ValuationSource;
                controls.extend([
                    (
                        ConfigKind::PartyValuation(ValuationSource::Market),
                        "Use market prices",
                    ),
                    (
                        ConfigKind::PartyValuation(ValuationSource::Leader),
                        "Use leader prices",
                    ),
                ]);
            }
        }
        if tool == Tool::Loot && capabilities.npc_prices {
            controls.push((ConfigKind::NpcPrices, "NPC mean buy prices"));
        }
        if tool == Tool::Kills {
            controls.extend([
                (ConfigKind::KillGoal(true), "Set kill goal"),
                (ConfigKind::KillGoal(false), "Remove kill goal"),
                (ConfigKind::TaskRefresh, "Refresh hunting tasks"),
            ]);
        }
        controls.extend(rates.map(|(_, rate, label)| (ConfigKind::Target(*rate), *label)));
        controls.extend(
            Section::CONTROLS
                .iter()
                .filter(|(owner, _, _)| *owner == tool)
                .map(|(_, section, label)| (ConfigKind::Toggle(*section), *label)),
        );
        if matches!(tool, Tool::Impact | Tool::Input) {
            controls.push((ConfigKind::Mode, "Switch current/session rate"));
        }
        if tool == Tool::Impact {
            controls.push((ConfigKind::ResetHigh, "Reset all-time high"));
        }
        for (kind, label) in controls {
            let button = commands
                .spawn((
                    source::button(skins.buttons.clone(), 156.),
                    ConfigControl {
                        generation,
                        tool,
                        kind,
                    },
                ))
                .id();
            let caption = commands
                .spawn((
                    source::button_caption(labels::translate(label), skins.font.clone()),
                    labels::Label(label),
                ))
                .id();
            commands.entity(button).add_child(caption);
            commands.entity(actions).add_child(button);
        }
        commands.entity(panel).add_child(actions);
    }
    let buttons = commands
        .spawn(sheet::styled(
            "analyser.encounters",
            Node {
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    use oteryn_client_ui::boss_encounter::Intent;
    let queries = match tool {
        Tool::Party => vec![("Refresh party", None)],
        Tool::Bosses => vec![
            ("Refresh cooldowns", Some(Intent::Refresh)),
            ("Next cooldowns", Some(Intent::Next)),
            ("Refresh rewards", Some(Intent::Rewards)),
            ("Next rewards", Some(Intent::RewardsNext)),
        ],
        _ => Vec::new(),
    };
    for (label, boss) in queries {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 156.),
                Refresh {
                    generation,
                    tool,
                    boss,
                },
            ))
            .id();
        let caption = commands
            .spawn((
                source::button_caption(labels::translate(label), skins.font.clone()),
                labels::Label(label),
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(buttons).add_child(button);
    }
    let reset_label = if tool == Tool::Hunting {
        "Start new session"
    } else if tool == Tool::Party && capabilities.party_interval {
        "Reset party interval"
    } else {
        "Reset session"
    };
    for (reset, label) in [(true, reset_label), (false, "Close")] {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 156.),
                Control {
                    generation,
                    tool,
                    reset,
                },
            ))
            .id();
        let caption = commands
            .spawn((
                source::button_caption(labels::translate(label), skins.font.clone()),
                labels::Label(label),
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(buttons).add_child(button);
    }
    commands.entity(panel).add_child(buttons);
    Widgets {
        summary: Summary {
            root: summary_root,
            caption,
            rows: Vec::new(),
            polish: None,
            meters: default(),
            level_bar: None,
            level: None,
        },
        key: (generation, tool),
        overlay,
        report,
        text: String::new(),
        boss_links: Vec::new(),
        boss_times: Vec::new(),
        boss_rows,
        needs_cooldowns: tool == Tool::Bosses,
        tracker_filter,
    }
}

// The dock adds a 16 px caption and a 1 px border at either edge.
fn compact_height(tool: Tool) -> f32 {
    match tool {
        Tool::Loot
        | Tool::Supply
        | Tool::Input
        | Tool::Damage
        | Tool::Healing
        | Tool::Hunting
        | Tool::Xp
        | Tool::Impact => super::super::otui::ANALYSER_H - otui::REPORT_HEADER - 2.,
        Tool::Session | Tool::Party | Tool::Bosses => {
            super::super::otui::ANALYSER_H - otui::REPORT_HEADER - 2.
        }
        Tool::Overview => 158.,
        _ => 174.,
    }
}

#[cfg(test)]
#[test]
fn standard_analyser_height_includes_caption_and_border() {
    for tool in [
        Tool::Xp,
        Tool::Loot,
        Tool::Hunting,
        Tool::Impact,
        Tool::Supply,
        Tool::Input,
    ] {
        assert_eq!(compact_height(tool) + otui::REPORT_HEADER + 2., 225.);
    }
}
