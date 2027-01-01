//! Use the same scaled HUD popup and command paths as the expanded report.
use super::*;
use crate::bevy_shell::gameplay_dialogs::popup::{Item, Look, context_caption as caption};
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::analyser::Panel;

#[derive(Component)]
pub struct Header {
    pub generation: u64,
    pub tool: Tool,
    pub resize: widgets::Resize,
}

#[derive(Component)]
pub struct Open {
    header: Entity,
    pub closing: bool,
}

#[derive(Component)]
pub struct Trigger(pub Entity);

enum Action {
    Target(targets::Goal),
    Expand,
    Config(ConfigKind),
    Reset,
}

fn section_caption(section: Section) -> &'static str {
    let (en, pl) = match section {
        Section::DpsGauge => ("DPS gauge", "Wskaźnik DPS"),
        Section::DpsGraph => ("DPS graph", "Wykres DPS"),
        Section::OutgoingTypes => ("Damage Types", "Typy obrażeń"),
        Section::HpsGauge => ("HPS gauge", "Wskaźnik HPS"),
        Section::HpsGraph => ("HPS graph", "Wykres HPS"),
        Section::InputGraph => ("Show Damage Graph", "Pokaż wykres obrażeń"),
        Section::InputTypes => ("Show Damage Types", "Pokaż typy obrażeń"),
        Section::InputSources => ("Show Damage Sources", "Pokaż źródła obrażeń"),
        Section::LootGauge => ("Loot Per Hour Gauge", "Wskaźnik łupów na godzinę"),
        Section::LootGraph => ("Loot Per Hour Graph", "Wykres łupów na godzinę"),
        Section::SupplyGauge => ("Supply Per Hour Gauge", "Wskaźnik kosztów na godzinę"),
        Section::SupplyGraph => ("Supply Per Hour Graph", "Wykres kosztów na godzinę"),
        Section::XpGauge => ("XP Per Hour Gauge", "Wskaźnik PD na godzinę"),
        Section::XpGraph => ("XP Per Hour Graph", "Wykres PD na godzinę"),
        Section::RawXp | Section::HuntingRawXp => ("Show Raw XP", "Pokaż PD bez premii"),
    };
    caption(en, pl)
}

/// The groups of `modules/game_analyser/classes/*.lua`, then our own Details. `leads` is whether
/// the player leads the party.
fn rows(tool: Tool, panel: &Panel, expanded: bool, leads: bool) -> Vec<(Item, Option<Action>)> {
    let act = |en, pl, action| (Item::entry(caption(en, pl)), Some(action));
    let config = |en, pl, kind| act(en, pl, Action::Config(kind));
    let reset = || act("Reset Data", "Wyzeruj dane", Action::Reset);
    let copy = || config("Copy to Clipboard", "Kopiuj do schowka", ConfigKind::Copy);
    let target = |goal: targets::Goal| (Item::entry(goal.label()), Some(Action::Target(goal)));
    let check = |section| {
        (
            Item::check(section_caption(section), panel.display.visible(section)),
            Some(Action::Config(ConfigKind::Toggle(section))),
        )
    };
    let session = |shown| {
        if shown {
            config(
                "Show Current Values",
                "Pokaż bieżące wartości",
                ConfigKind::Mode,
            )
        } else {
            config(
                "Show Session Values",
                "Pokaż wartości sesji",
                ConfigKind::Mode,
            )
        }
    };
    let metered = |rate, gauge, graph| {
        vec![
            target(targets::Goal::Rate(rate)),
            check(gauge),
            check(graph),
        ]
    };
    let mut groups = match tool {
        Tool::Hunting => vec![
            vec![act(
                "Start New Session",
                "Zacznij nową sesję",
                Action::Reset,
            )],
            vec![check(Section::HuntingRawXp)],
            vec![
                copy(),
                config("Save to File", "Zapisz do pliku", ConfigKind::Export(false)),
                config(
                    "Export to Json",
                    "Eksportuj do JSON",
                    ConfigKind::Export(true),
                ),
            ],
        ],
        Tool::Impact => vec![
            vec![
                reset(),
                config(
                    "Reset All-Time High",
                    "Wyzeruj rekord",
                    ConfigKind::ResetHigh,
                ),
                session(panel.display.impact_session),
            ],
            metered(Rate::Dps, Section::DpsGauge, Section::DpsGraph),
            vec![check(Section::OutgoingTypes)],
            metered(Rate::Hps, Section::HpsGauge, Section::HpsGraph),
        ],
        Tool::Input => vec![
            vec![reset(), session(panel.display.input_session)],
            vec![
                check(Section::InputGraph),
                check(Section::InputTypes),
                check(Section::InputSources),
            ],
            vec![copy()],
        ],
        Tool::Loot => vec![
            vec![reset()],
            metered(Rate::Loot, Section::LootGauge, Section::LootGraph),
        ],
        Tool::Supply => vec![
            vec![reset()],
            metered(Rate::Supply, Section::SupplyGauge, Section::SupplyGraph),
        ],
        Tool::Xp => vec![
            vec![reset()],
            vec![check(Section::RawXp)],
            metered(Rate::Xp, Section::XpGauge, Section::XpGraph),
        ],
        Tool::Party => {
            let mut session = Vec::new();
            if leads {
                session.push(act(
                    "Reset Data of Current Party Session",
                    "Wyzeruj dane sesji drużyny",
                    Action::Reset,
                ));
                if panel.capabilities.party_valuation {
                    session.push(prices(panel));
                }
            }
            let split = config(
                "Copy to LootSplitter",
                "Kopiuj do podziału łupów",
                ConfigKind::Handoff,
            );
            vec![session, vec![copy(), split]]
        }
        Tool::Bosses => {
            let order = |name: bool, en, pl| {
                (
                    Item::check(caption(en, pl), panel.display.boss_name_order == name),
                    Some(Action::Config(ConfigKind::BossOrder(name))),
                )
            };
            vec![vec![
                order(false, "sort by cooldown", "sortuj według czasu"),
                order(true, "sort by name", "sortuj według nazwy"),
            ]]
        }
        Tool::LootTracker => vec![vec![target(targets::Goal::Drops)]],
        _ => vec![vec![reset()], vec![copy()]],
    };
    groups.push(vec![(
        Item::check(caption("Details", "Szczegóły"), expanded),
        Some(Action::Expand),
    )]);
    groups.retain(|group| !group.is_empty());
    let mut list = Vec::new();
    for group in groups {
        if !list.is_empty() {
            list.push((Item::Separator, None));
        }
        list.extend(group);
    }
    list
}

/// The prices that the party session does not use now.
fn prices(panel: &Panel) -> (Item, Option<Action>) {
    use oteryn_session::analyser_party::ValuationSource;
    let leader = panel
        .party_interval
        .is_some_and(|interval| interval.source == ValuationSource::Leader);
    let (label, source) = if leader {
        (
            caption("Use Market Prices", "Użyj cen rynkowych"),
            ValuationSource::Market,
        )
    } else {
        (
            caption("Use Leader Prices", "Użyj cen lidera"),
            ValuationSource::Leader,
        )
    };
    (
        Item::entry(label),
        Some(Action::Config(ConfigKind::PartyValuation(source))),
    )
}

// A 12 px gutter shared with the checkboxes keeps all captions aligned.
// Native pixel runs only exist while this menu is open.
fn action_icon(commands: &mut Commands, row: Entity, action: &Action) {
    let (ink, bitmap) = match action {
        Action::Config(ConfigKind::Copy) => (
            Color::srgb_u8(182, 207, 218),
            [0xfc, 0x84, 0xbf, 0xa1, 0xa1, 0xe1, 0x21, 0x3f],
        ),
        Action::Reset => (
            Color::srgb_u8(229, 183, 108),
            [0x3c, 0x42, 0xa1, 0xe1, 0x01, 0x81, 0x42, 0x3c],
        ),
        _ => return,
    };
    let icon = commands
        .spawn((
            Pickable::IGNORE,
            sheet::styled(
                "analyser.menu.icon",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    if matches!(action, Action::Reset) {
        commands
            .entity(icon)
            .try_insert(crate::bevy_shell::local_art::controls::Sign::new(
                "images/icon-refresh.png",
                13,
                13,
            ));
    }
    let drawing =
        crate::bevy_shell::game_ui::parts::drawing(commands, icon, "analyser.menu.drawing");
    for (y, bits) in bitmap.into_iter().enumerate() {
        let mut x = 0;
        while x < 8 {
            if bits & (0x80 >> x) == 0 {
                x += 1;
                continue;
            }
            let start = x;
            while x < 8 && bits & (0x80 >> x) != 0 {
                x += 1;
            }
            let run = commands
                .spawn((
                    Pickable::IGNORE,
                    BackgroundColor(ink),
                    sheet::styled(
                        "analyser.menu.mark",
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(2. + start as f32),
                            top: px(2. + y as f32),
                            width: px((x - start) as f32),
                            ..default()
                        },
                    ),
                ))
                .id();
            commands.entity(drawing).add_child(run);
        }
    }
    commands.entity(row).insert_children(0, &[icon]);
}

#[allow(clippy::too_many_arguments)] // The observer checks the modal guard and places the menu from the live layout.
pub(super) fn show(
    event: On<PointerClick>,
    headers: Query<&Header>,
    nodes: Query<&Node>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut commands: Commands,
) {
    if event.button != bevy::picking::pointer::PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.input_locked()
    {
        return;
    }
    open(
        event.entity,
        event.pointer.location().position,
        &headers,
        &nodes,
        &owner,
        &skins,
        scale.as_deref(),
        &mut commands,
    );
}

#[allow(clippy::too_many_arguments)] // The observer checks the modal guard and places the menu from the live layout.
pub fn toggle(
    event: On<Activate>,
    trigger: Query<(&Trigger, &bevy::ui::UiGlobalTransform, &ComputedNode)>,
    headers: Query<&Header>,
    nodes: Query<&Node>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) || owner.input_locked() {
        return;
    }
    let Ok((button, at, size)) = trigger.get(event.entity) else {
        return;
    };
    let anchor = at.translation * size.inverse_scale_factor * scale.as_deref().map_or(1., |s| s.0);
    open(
        button.0,
        anchor,
        &headers,
        &nodes,
        &owner,
        &skins,
        scale.as_deref(),
        &mut commands,
    );
}

#[allow(clippy::too_many_arguments)]
fn open(
    entity: Entity,
    anchor: Vec2,
    headers: &Query<&Header>,
    nodes: &Query<&Node>,
    owner: &HostOwner,
    skins: &Skins,
    scale: Option<&UiScale>,
    commands: &mut Commands,
) {
    let Ok(header) = headers.get(entity) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    let generation = header.generation;
    let tool = header.tool;
    if owner.generation() != generation || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let Some(panel) = play.link.open_analyser_panel() else {
        return;
    };
    if !panel.open_tools.contains(&tool) {
        return;
    }
    let expanded = nodes.get(header.resize.body).is_ok_and(|node| {
        node.display != Display::None && node.height != px(header.resize.compact)
    });
    let leads = play.link.party_panel().is_leader();
    let choices = rows(tool, &panel, expanded, leads);
    let look = Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: Some(skins.checked.clone()),
        unchecked: Some(skins.unchecked.clone()),
    };
    let items = choices
        .iter()
        .map(|(item, _)| item.clone())
        .collect::<Vec<_>>();
    let (popup, layer) =
        super::super::hud_panes::context_menu::spawn(commands, &look, anchor, scale, &items);
    commands
        .entity(popup.root)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.min_width = px(148.);
            node.padding = UiRect {
                left: px(5.),
                right: px(5.),
                top: px(4.),
                bottom: px(4.),
            };
        });
    commands.entity(layer).try_insert(Open {
        header: entity,
        closing: false,
    });
    for (entity, action) in popup
        .entries
        .iter()
        .copied()
        .zip(choices.into_iter().filter_map(|(_, action)| action))
    {
        action_icon(commands, entity, &action);
        let mut row = commands.entity(entity);
        match action {
            Action::Target(goal) => {
                row.try_insert(targets::Launch {
                    generation,
                    tool,
                    goal,
                });
            }
            Action::Expand => {
                row.try_insert(header.resize).observe(widgets::resize);
            }
            Action::Config(kind) => {
                row.try_insert(ConfigControl {
                    generation,
                    tool,
                    kind,
                });
            }
            Action::Reset => {
                row.try_insert(Control {
                    generation,
                    tool,
                    reset: true,
                });
            }
        }
        row.observe(move |_: On<Activate>, mut opened: Query<&mut Open>| {
            if let Ok(mut menu) = opened.get_mut(layer) {
                menu.closing = true;
            }
        });
    }
}

// Configuration uses the originating widget as a modal guard through PostUpdate.
pub(super) fn cleanup(
    opened: Query<(Entity, &Open)>,
    headers: Query<&Header>,
    owner: NonSend<HostOwner>,
    mut commands: Commands,
) {
    for (entity, menu) in &opened {
        if menu.closing
            || owner.input_locked()
            || owner.play.is_none()
            || !headers
                .get(menu.header)
                .is_ok_and(|header| header.generation == owner.generation())
        {
            commands.entity(entity).try_despawn();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn captions(rows: Vec<(Item, Option<Action>)>) -> Vec<String> {
        rows.into_iter()
            .map(|(item, _)| match item {
                Item::Entry { label, .. } => label,
                Item::Separator => "-".into(),
            })
            .collect()
    }
    #[test]
    fn a_party_leader_resets_and_changes_the_prices_and_a_member_only_copies() {
        let mut panel = Panel::default();
        panel.capabilities.party_valuation = true;
        let member = ["Copy to Clipboard", "Copy to LootSplitter", "-", "Details"];
        assert_eq!(captions(rows(Tool::Party, &panel, false, false)), member);
        let mut leader = vec![
            "Reset Data of Current Party Session",
            "Use Leader Prices",
            "-",
        ];
        leader.extend(member);
        assert_eq!(captions(rows(Tool::Party, &panel, false, true)), leader);
        panel.party_interval = Some(oteryn_client_ui::analyser::party::Interval {
            number: 1,
            elapsed_seconds: 1,
            source: oteryn_session::analyser_party::ValuationSource::Leader,
        });
        let rows = captions(rows(Tool::Party, &panel, false, true));
        assert_eq!(rows[1], "Use Market Prices");
    }
    #[test]
    fn only_own_sections_show_and_checks_follow_current_preferences() {
        let mut panel = Panel::default();
        panel.display.hidden.insert(Section::InputGraph);
        panel.display.input_session = true;
        let entries = rows(Tool::Input, &panel, true, false);
        let checked: Vec<_> = entries
            .iter()
            .filter_map(|(item, _)| match item {
                Item::Entry { checked, .. } => *checked,
                Item::Separator => None,
            })
            .collect();
        assert_eq!(checked, [false, true, true, true]);
        assert!(
            entries
                .iter()
                .all(|(item, action)| matches!(item, Item::Separator) == action.is_none())
        );
        assert!(
            rows(Tool::Xp, &panel, false, false)
                .iter()
                .all(|(_, action)| !matches!(action, Some(Action::Config(ConfigKind::Mode))))
        );
    }
}
