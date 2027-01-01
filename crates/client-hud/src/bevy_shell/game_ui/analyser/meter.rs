use super::*;
use crate::bevy_shell::game_ui::otui;
use crate::bevy_shell::ui::sheet;

#[derive(Default)]
pub(super) struct Meter {
    gauge: Option<Entity>,
    fill: Option<Entity>,
    graph: Option<Entity>,
    bars: Vec<Entity>,
    previous: Vec<u64>,
    last: Option<(Option<u64>, bool, f64)>,
}

fn fraction(rate: f64, target: u64) -> f32 {
    (100. * rate / target.max(1) as f64).clamp(0., 100.) as f32
}

impl Meter {
    pub fn spawn(
        commands: &mut Commands,
        parent: Entity,
        tool: Tool,
        index: usize,
        skins: &Skins,
        rate_row: Option<Entity>,
    ) -> Self {
        let color = if index == 0 {
            Color::srgb_u8(217, 118, 86)
        } else {
            Color::srgb_u8(102, 186, 149)
        };
        let track = |commands: &mut Commands, height| {
            commands
                .spawn((
                    ChildOf(parent),
                    sheet::styled(
                        "analyser.meter",
                        Node {
                            height: px(height),
                            width: percent(100.),
                            flex_shrink: 0.,
                            align_items: AlignItems::FlexEnd,
                            ..default()
                        },
                    ),
                    sheet::background("analyser.meter"),
                    Pickable::IGNORE,
                ))
                .id()
        };
        let gauge = track(commands, otui::GAUGE_H);
        if let Some(row) = rate_row {
            commands.entity(parent).add_child(row);
        }
        let graph = track(commands, otui::GRAPH_H);
        let minutes = if tool == Tool::Input { 4 } else { 60 };
        commands
            .entity(gauge)
            .try_insert((
                // The hint of the gauge; the wheel still reaches the window below.
                bevy::picking::hover::Hovered::default(),
                Pickable {
                    should_block_lower: false,
                    is_hoverable: true,
                },
                BackgroundGradient::from(LinearGradient::to_right(vec![
                    ColorStop::new(Color::srgb_u8(219, 61, 54), percent(0.)),
                    ColorStop::new(Color::srgb_u8(255, 209, 94), percent(50.)),
                    ColorStop::new(Color::srgb_u8(105, 210, 77), percent(100.)),
                ])),
                BorderColor::all(Color::srgb_u8(35, 35, 35)),
            ))
            .entry::<Node>()
            .and_modify(move |mut n| {
                n.border = UiRect::all(px(1.));
                n.margin = UiRect::top(px(if matches!(tool, Tool::Loot | Tool::Supply) {
                    2.
                } else {
                    0.
                }));
                n.border_radius = BorderRadius::all(px(5.));
            });
        commands
            .entity(graph)
            .try_insert((
                BackgroundColor(Color::srgba_u8(0, 0, 0, 65)),
                BorderColor::all(Color::srgb_u8(22, 22, 22)),
            ))
            .entry::<Node>()
            .and_modify(move |mut n| {
                n.max_width = px(otui::GRAPH_W);
                n.align_self = AlignSelf::Center;
                let gap = match tool {
                    Tool::Loot | Tool::Supply | Tool::Xp => 21.,
                    Tool::Input => 15.,
                    Tool::Impact => 12.,
                    _ => 4.,
                };
                n.margin = UiRect::new(px(6.), px(6.), px(gap), px(19.));
                n.width = px(otui::GRAPH_W);
                n.left = px(3.);
                n.border = UiRect::all(px(1.));
            });
        for i in 0..=4 {
            for vertical in [true, false] {
                if !vertical && i >= 3 {
                    continue;
                }
                let (left, top, width, height) = if vertical {
                    (percent(i as f32 * 25.), px(0.), px(1.), percent(100.))
                } else {
                    (px(0.), percent(i as f32 * 100. / 3.), percent(100.), px(1.))
                };
                commands.spawn((
                    ChildOf(graph),
                    sheet::styled(
                        "analyser.meter.grid",
                        Node {
                            position_type: PositionType::Absolute,
                            left,
                            top,
                            width,
                            height,
                            ..default()
                        },
                    ),
                    sheet::background("analyser.meter.grid"),
                    Pickable::IGNORE,
                ));
            }
            let mut font = source::font(skins.font.clone(), false);
            font.font_size = bevy::text::FontSize::Px(10.);
            commands.spawn((
                ChildOf(graph),
                source::text(format!("{}", (i - 4) * minutes / 4), font),
                sheet::styled(
                    "analyser.meter.time",
                    Node {
                        position_type: PositionType::Absolute,
                        left: percent(i as f32 * 25.),
                        margin: UiRect::left(px(if i == 4 { -4. } else { -9. })),
                        bottom: px(-15.),
                        ..default()
                    },
                ),
            ));
        }
        let mut axis_font = source::font(skins.font.clone(), false);
        axis_font.font_size = bevy::text::FontSize::Px(9.);
        commands.spawn((
            ChildOf(graph),
            source::text(
                if super::labels::polish() {
                    "Minuty"
                } else {
                    "Minutes"
                },
                axis_font,
            ),
            sheet::styled(
                "ChartTimeAxis",
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
            ),
            ZIndex(2),
        ));
        let pl = super::labels::polish();
        let unit = match tool {
            Tool::Loot => {
                if pl {
                    "Łup/h"
                } else {
                    "Loot Per Hour"
                }
            }
            Tool::Supply => {
                if pl {
                    "Koszty/h"
                } else {
                    "Supplies/h"
                }
            }
            Tool::Xp => {
                if pl {
                    "PD/h"
                } else {
                    "XP Per Hour"
                }
            }
            Tool::Healing => "HPS",
            Tool::Impact if index == 1 => "HPS",
            _ => "DPS",
        };
        let mut unit_font = source::font(skins.font.clone(), false);
        unit_font.font_size = bevy::text::FontSize::Px(9.);
        commands.spawn((
            ChildOf(graph),
            source::text(unit, unit_font),
            UiTransform::from_rotation(Rot2::degrees(-90.)),
            sheet::styled(
                "analyser.meter.unit",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(-30.),
                    ..default()
                },
            ),
            ZIndex(2),
        ));
        let fill = commands
            .spawn((
                ChildOf(gauge),
                sheet::styled(
                    "analyser.meter.mark",
                    Node {
                        position_type: PositionType::Absolute,
                        top: px(-1.),
                        ..default()
                    },
                ),
                sheet::border_color("analyser.meter.mark"),
                sheet::background("analyser.meter.mark"),
                Pickable::IGNORE,
            ))
            .id();
        let bars = (0..minutes)
            .map(|_| {
                commands
                    .spawn((
                        ChildOf(graph),
                        sheet::styled(
                            "analyser.meter.bar",
                            Node {
                                flex_basis: px(0.),
                                flex_grow: 1.,
                                height: px(0.),
                                ..default()
                            },
                        ),
                        BackgroundColor(color),
                        Pickable::IGNORE,
                    ))
                    .id()
            })
            .collect();
        Self {
            gauge: Some(gauge),
            fill: Some(fill),
            graph: Some(graph),
            bars,
            ..default()
        }
    }

    pub fn sync(
        &mut self,
        commands: &mut Commands,
        (target, visible): (Option<u64>, bool),
        rate: f64,
        samples: &[u64],
    ) {
        let (Some(gauge), Some(fill), Some(graph)) = (self.gauge, self.fill, self.graph) else {
            return;
        };
        if self.last != Some((target, visible, rate)) {
            for (id, show) in [(gauge, target.is_some()), (graph, visible)] {
                commands
                    .entity(id)
                    .entry::<Node>()
                    .and_modify(move |mut n| {
                        n.display = if show { Display::Flex } else { Display::None }
                    });
            }
            if let Some(goal) = target {
                commands
                    .entity(gauge)
                    .try_insert(crate::bevy_shell::hints::Hint(gauge_hint(rate, goal)));
                commands
                    .entity(fill)
                    .entry::<Node>()
                    .and_modify(move |mut n| {
                        n.left = percent(if goal == 0 {
                            50.
                        } else {
                            fraction(rate * 0.5, goal)
                        })
                    });
            }
            self.last = Some((target, visible, rate));
        }
        if !visible || self.previous == samples {
            return;
        }
        let peak = samples.iter().copied().max().unwrap_or(0);
        for (i, &id) in self.bars.iter().rev().enumerate() {
            let v = samples.iter().rev().nth(i).copied().unwrap_or(0);
            commands
                .entity(id)
                .entry::<Node>()
                .and_modify(move |mut n| n.height = percent(fraction(v as f64, peak)));
        }
        self.previous.clear();
        self.previous.extend_from_slice(samples);
    }
}
fn gauge_hint(rate: f64, target: u64) -> String {
    let (current, goal) = if super::labels::polish() {
        ("Teraz", "Cel")
    } else {
        ("Current", "Target")
    };
    format!("{current}: {rate:.0}\n{goal}: {target}")
}
#[cfg(test)]
#[test]
fn a_gauge_tells_its_value_and_its_target() {
    assert_eq!(gauge_hint(1500.4, 2000), "Current: 1500\nTarget: 2000");
}
#[test]
fn meter_handles_empty_partial_and_over_target() {
    assert_eq!(fraction(0., 0), 0.);
    assert_eq!(fraction(1.5, 3), 50.);
    assert_eq!(fraction(10., 3), 100.);
}
