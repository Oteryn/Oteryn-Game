//! Live analyser reports over the retained session measurements.
pub mod boss_rows;
pub mod drop_rows;
mod highs;
mod labels;
pub mod member_rows;
pub mod menu;
mod navigation;
pub mod output;
pub mod source_rows;
pub mod targets;
use output::CopyReport;
pub mod tracker;
pub mod widgets;
use super::{AnalyserSelector as Selector, dialog::ReportFrame, modal::ModalGuard};
use crate::bevy_shell::{owner::HostOwner, pending_text, ui::Skins};
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::analyser::{
    Tool,
    display::{Rate, Section},
};
use std::collections::VecDeque;

#[derive(Component)]
pub struct Overlay(pub Tool);
#[derive(Component)]
pub struct Report;
#[derive(Component)]
pub struct Control {
    pub generation: u64,
    pub tool: Tool,
    pub reset: bool,
}

#[derive(Component)]
pub struct Refresh {
    pub generation: u64,
    pub tool: Tool,
    pub boss: Option<oteryn_client_ui::boss_encounter::Intent>,
}
#[derive(Resource, Default)]
pub struct DisplayedBossPage(pub Option<oteryn_client_ui::boss_encounter::BossEncounterPanel>);

pub fn refresh(
    event: On<Activate>,
    controls: Query<&Refresh>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    displayed: Res<DisplayedBossPage>,
) {
    if !guard.allows(event.entity) || owner.input_locked() {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    let panel = play.link.analyser_panel();
    if control.generation == owner.generation() && panel.open_tools.contains(&control.tool) {
        use oteryn_client_ui::boss_encounter::Intent;
        if let Some(intent @ (Intent::Next | Intent::RewardsNext)) = control.boss {
            if let Some(page) = &displayed.0 {
                play.link.boss_encounter_page(page, intent);
            }
            return;
        }
        play.link.analyser_select(control.tool.key());
        if let Some(intent) = control.boss {
            play.link.boss_encounter_request(intent);
        } else {
            play.link.analyser_party_refresh();
        }
    }
}
#[derive(PartialEq, Eq)]
struct IdentityProgress {
    generation: u64,
    resolved: usize,
    next: u32,
}

fn resolve_items(
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut retry_at: Local<std::time::Duration>,
    mut previous: Local<Option<IdentityProgress>>,
) {
    let Some(play) = &owner.play else {
        *previous = None;
        return;
    };
    let Some((resolved, next)) = play.link.analyser_catalogue_progress() else {
        return;
    };
    let progress = IdentityProgress {
        generation: owner.generation(),
        resolved,
        next,
    };
    if previous.as_ref() != Some(&progress) || time.elapsed() >= *retry_at {
        *retry_at = time
            .elapsed()
            .saturating_add(std::time::Duration::from_secs(2));
        play.link.analyser_resolve_items();
        *previous = Some(progress);
    }
}
/// Targets, hidden sections and tracked items come back at the character's next login.
fn remember(owner: NonSend<HostOwner>, mut last: Local<Option<(u64, serde_json::Value)>>) {
    let Some(play) = &owner.play else {
        *last = None;
        return;
    };
    let Some(mut settings) = play.link.analyser_settings() else {
        return;
    };
    let generation = owner.generation();
    if last.as_ref().is_none_or(|(old, _)| *old != generation) {
        if let Some(saved) = owner.recall("analyser") {
            play.link.analyser_restore_settings(saved);
            settings = play.link.analyser_settings().unwrap_or(settings);
        }
    } else if last.as_ref().is_some_and(|(_, old)| *old != settings) {
        owner.remember("analyser", &settings);
    } else {
        return;
    }
    *last = Some((generation, settings));
}
#[derive(Component)]
pub struct ConfigField(pub usize, pub Tool);
#[derive(Clone, Copy)]
pub enum ConfigKind {
    BossOrder(bool),
    Copy,
    Save(bool),
    /// Saves the hunt session, as text or JSON, under a name of its own.
    Export(bool),
    Handoff,
    CopySplit,
    Toggle(Section),
    Target(Rate),
    Mode,
    ResetHigh,
    Split,
    Cost,
    Include(bool),
    Goal,
    KillGoal(bool),
    TaskRefresh,
    Loot,
    Supply,
    PartyValuation(oteryn_session::analyser_party::ValuationSource),
    NpcPrices,
}
#[derive(Component)]
pub struct ConfigControl {
    pub generation: u64,
    pub tool: Tool,
    pub kind: ConfigKind,
}
#[derive(Resource, Default)]
struct ConfigPending(VecDeque<(Entity, u64, Tool, ConfigKind)>);
fn configure(
    event: On<Activate>,
    controls: Query<&ConfigControl>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut pending: ResMut<ConfigPending>,
) {
    if !guard.allows(event.entity) || owner.input_locked() {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if control.generation == owner.generation() {
        pending
            .0
            .push_back((event.entity, control.generation, control.tool, control.kind));
    }
}
fn finish_configuration(
    mut export: ResMut<output::ExportTask>,
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    mut pending: ResMut<ConfigPending>,
    guard: ModalGuard,
    mut fields: Query<(&ConfigField, &mut bevy::text::EditableText)>,
    (inputs, failed): (
        Query<(Entity, &ConfigField)>,
        Option<Res<pending_text::FailedPastes>>,
    ),
) {
    let Some(play) = &owner.play else {
        pending.0.clear();
        return;
    };
    while let Some((entity, generation, tool, kind)) = pending.0.pop_front() {
        let panel = play.link.analyser_panel();
        if generation != owner.generation()
            || owner.input_locked()
            || !guard.allows(entity)
            || !panel.open
            || !panel.open_tools.contains(&tool)
        {
            continue;
        }
        if fields.iter().any(|(field, text)| {
            if field.1 != tool {
                return false;
            }
            text.pending_paste.is_some()
                || text
                    .pending_edits
                    .iter()
                    .any(bevy::text::TextEdit::is_destructive)
        }) {
            pending.0.push_front((entity, generation, tool, kind));
            break;
        }
        let typed = matches!(
            kind,
            ConfigKind::Save(_)
                | ConfigKind::Target(_)
                | ConfigKind::Split
                | ConfigKind::Cost
                | ConfigKind::Include(_)
                | ConfigKind::Goal
                | ConfigKind::KillGoal(_)
                | ConfigKind::Loot
                | ConfigKind::Supply
        );
        if typed
            && failed.as_ref().is_some_and(|failed| {
                inputs
                    .iter()
                    .any(|(input, field)| field.1 == tool && failed.contains(input))
            })
        {
            pending_text::paste_failed(&play.link);
            continue;
        }
        let mut values: [String; 11] = default();
        for (field, text) in &fields {
            if field.1 != tool {
                continue;
            }
            if let Some(value) = values.get_mut(field.0) {
                *value = text.value().to_string();
            }
        }
        let party_log = || {
            let party = play.link.party_panel();
            let leader = party
                .state
                .as_ref()
                .and_then(|state| state.members.iter().find(|m| m.leader))
                .map(|m| m.name.as_str());
            oteryn_client_ui::analyser::party::hunt_log(&panel, leader)
        };
        match kind {
            ConfigKind::BossOrder(name) => play.link.analyser_boss_order(name),
            ConfigKind::Copy => {
                let text = if tool == Tool::Hunting {
                    output::session_report(&panel)
                } else if tool == Tool::Party {
                    party_log().unwrap_or_else(|| play.link.analyser_text_for(tool))
                } else {
                    play.link.analyser_text_for(tool)
                };
                commands.trigger(CopyReport(text));
            }
            ConfigKind::Save(json) if !values[7].trim().is_empty() => {
                let path = values[7].trim().into();
                let status = export.submit(generation, panel, path, json, false);
                play.link.analyser_feedback(status);
            }
            // Without a chosen file the client names one itself.
            ConfigKind::Save(json) | ConfigKind::Export(json) => {
                let folder = owner
                    .window_layouts_path()
                    .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
                    .or_else(crate::crash_report::user_data_directory);
                let status = if let Some(folder) = folder {
                    let path = folder.join(output::session_name(&panel, json));
                    export.submit(generation, panel, path, json, true)
                } else {
                    labels::translate("Choose a new writable file path")
                };
                play.link.analyser_feedback(status);
            }
            ConfigKind::Handoff => {
                if let Some(log) = play.link.analyser_split_party()
                    && let Some((_, mut text)) = fields
                        .iter_mut()
                        .find(|(field, _)| field.1 == Tool::Party && field.0 == 3)
                {
                    // Preserve the original multiline editor configuration when populating the clipboard log.
                    let mut replacement = bevy::text::EditableText::new(log);
                    replacement.allow_newlines = true;
                    replacement.max_characters = text.max_characters;
                    *text = replacement;
                }
            }
            ConfigKind::CopySplit => {
                if let Some(text) = oteryn_client_ui::analyser::party::instructions(&panel) {
                    commands.trigger(CopyReport(text));
                } else {
                    play.link
                        .analyser_feedback(labels::translate("No complete settlement to copy"));
                }
            }
            ConfigKind::Toggle(section) => play.link.analyser_toggle(section),
            ConfigKind::Target(rate) => play.link.analyser_target(rate, &values[6]),
            ConfigKind::Mode => play.link.analyser_rate_mode(tool),
            ConfigKind::ResetHigh => play.link.analyser_reset_high(),
            ConfigKind::Split => play.link.analyser_paste_hunt(&values[3]),
            ConfigKind::Cost => play
                .link
                .analyser_edit_split(&values[4], Some(&values[5]), None),
            ConfigKind::Include(include) => {
                play.link
                    .analyser_edit_split(&values[4], None, Some(!include))
            }
            ConfigKind::Goal => {
                play.link.analyser_xp_goal(&values[0]);
            }
            ConfigKind::KillGoal(set) => {
                let target = set.then_some(values[10].as_str());
                play.link.analyser_kill_goal(&values[9], target);
            }
            ConfigKind::TaskRefresh => play.link.analyser_refresh_tasks(),
            ConfigKind::PartyValuation(source) => play.link.analyser_party_valuation(source),
            ConfigKind::NpcPrices => play.link.analyser_npc_prices(),
            ConfigKind::Loot | ConfigKind::Supply => {
                let selected = if matches!(kind, ConfigKind::Supply) {
                    Tool::Supply
                } else {
                    Tool::Loot
                };
                let saved = play
                    .link
                    .analyser_item_price_for(selected, &values[1], &values[2]);
                if saved && tool == Tool::Party && !panel.capabilities.party_interval {
                    play.link.analyser_party_refresh();
                }
            }
        }
    }
}
pub fn install(app: &mut App) {
    app.init_resource::<DisplayedBossPage>()
        .add_systems(
            Update,
            (
                labels::refresh,
                style_selectors,
                report_frames,
                selector_bevels,
            ),
        )
        .add_systems(Last, (navigation::reveal, menu::cleanup))
        .init_resource::<output::ExportTask>()
        .add_systems(Update, (output::finish, output::finish_copy))
        .init_resource::<output::CopyTask>()
        .add_observer(output::copy)
        .init_resource::<InputFocus>()
        .init_resource::<ConfigPending>()
        .add_systems(
            PostUpdate,
            (finish_configuration, boss_rows::search).after(bevy::text::EditableTextSystems),
        )
        .add_observer(configure)
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Update,
            (
                keyboard,
                resolve_items,
                remember,
                highs::sync,
                project,
                drop_rows::project,
                member_rows::project,
                source_rows::project,
            )
                .chain(),
        )
        .add_observer(activate)
        .add_observer(refresh);
    targets::install(app);
    tracker::install(app);
}
pub fn open(owner: &HostOwner, tool: Tool) {
    if owner.input_locked() {
        return;
    }
    if let Some(play) = &owner.play
        && !play.view.gameplay_input_blocked(&play.link)
        && play.link.analyser_panel().selected
    {
        play.link.analyser_select(tool.key());
        play.link.analyser_open();
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
) {
    if !guard.allows(event.entity) || owner.input_locked() {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    let panel = play.link.analyser_panel();
    if control.generation != owner.generation() || !panel.open_tools.contains(&control.tool) {
        return;
    }
    play.link.analyser_select(control.tool.key());
    if control.reset {
        if !play.view.gameplay_input_blocked(&play.link) {
            if control.tool == Tool::Hunting {
                play.link.analyser_start_hunt();
            } else {
                play.link.analyser_reset();
            }
        }
    } else {
        play.link.analyser_close();
    }
}
pub fn keyboard(
    mut menus: Query<&mut menu::Open>,
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    overlays: Query<(Entity, &Overlay)>,
    focus: Res<InputFocus>,
    parents: Query<&ChildOf>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
) {
    let escape = events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    });
    if escape && !menus.is_empty() {
        for mut menu in &mut menus {
            menu.closing = true;
        }
        return;
    }
    // Escape closes the front window or floating pane before an analyser of the sidebar.
    if escape
        && guard.float_takes_escape(focus.get()).is_none()
        && !owner.input_locked()
        && guard.allows_focus(None)
        && overlays.iter().any(|(overlay, tool)| {
            let mut entity = focus.get();
            while let Some(current) = entity {
                if current == overlay {
                    if guard.allows(overlay) {
                        if let Some(play) = &owner.play {
                            play.link.analyser_select(tool.0.key());
                        }
                        return true;
                    }
                    return false;
                }
                entity = parents.get(current).ok().map(ChildOf::parent);
            }
            false
        })
        && let Some(play) = &owner.play
    {
        play.link.analyser_close();
    }
}
#[allow(clippy::too_many_arguments)] // Projection owns the retained windows, their selectors and input focus together.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    mut windows: Local<Vec<widgets::Widgets>>,
    selectors: Query<(&Selector, &Children, Entity, Has<bevy::ui::Checked>)>,
    mut captions: Query<&mut Text, With<oteryn_client_ui_bevy::ButtonCaption>>,
    regions: Option<Res<super::GameRegions>>,
    mut displayed: ResMut<DisplayedBossPage>,
) {
    displayed.0 = None;
    let panel = owner
        .play
        .as_ref()
        .and_then(|play| play.link.open_analyser_panel());
    for (selector, children, entity, checked) in &selectors {
        let active = panel
            .as_ref()
            .is_some_and(|p| p.open_tools.contains(&selector.0));
        if checked != active {
            if active {
                commands.entity(entity).try_insert(bevy::ui::Checked);
            } else {
                commands.entity(entity).remove::<bevy::ui::Checked>();
            }
        }
        let label = title(selector.0);
        for child in children {
            if let Ok(mut text) = captions.get_mut(*child)
                && text.0 != label
            {
                text.0 = label.into();
            }
        }
    }
    windows.retain(|window| {
        let retained = window.key.0 == owner.generation()
            && panel
                .as_ref()
                .is_some_and(|panel| panel.open_tools.contains(&window.key.1));
        if !retained {
            let mut entity = focus.get();
            while let Some(current) = entity {
                if current == window.overlay {
                    focus.clear();
                    break;
                }
                entity = parents.get(current).ok().map(ChildOf::parent);
            }
            commands.entity(window.overlay).despawn();
        }
        retained
    });
    let Some(panel) = panel else { return };
    let Some(play) = &owner.play else { return };
    for tool in &panel.open_tools {
        let mut report_panel = panel.clone();
        report_panel.tool = *tool;
        let mut text = if *tool == Tool::Bosses {
            let (text, page) = play.link.analyser_boss_report();
            displayed.0 = Some(page);
            text
        } else if *tool == Tool::LootTracker {
            play.link.analyser_text_for(*tool)
        } else if *tool == Tool::Input {
            // The sources stand below the text as rows that open.
            let mut panel = report_panel.clone();
            panel.display.hidden.insert(Section::InputSources);
            oteryn_client_ui::analyser::panel_text(&panel)
        } else {
            oteryn_client_ui::analyser::panel_text(&report_panel)
        };
        if *tool == Tool::Hunting {
            text.push_str("\r\n\r\n");
            text.push_str(&oteryn_client_ui::analyser::session_text(&panel));
        }
        // That nothing was left to look up is no news for the player.
        let settled = tr!("Item identities are current");
        if let Some(feedback) = panel.feedback.filter(|feedback| *feedback != settled) {
            text.push_str("\r\n");
            text.push_str(feedback);
        }
        if *tool == Tool::Input && panel.display.visible(Section::InputSources) {
            text.push_str(tr!("\r\nSources"));
        }
        // The report keeps its lines until the answer to a refresh is there.
        let waiting = match tool {
            Tool::Party => panel.party_pending && !panel.party.is_empty(),
            Tool::Bosses => displayed
                .0
                .as_ref()
                .is_some_and(|page| page.pending && page.snapshot.is_some()),
            _ => false,
        };
        let text = text.replace("\r\n", "\n");
        if !windows
            .iter()
            .any(|window| window.key == (owner.generation(), *tool))
        {
            if *tool == Tool::Party {
                play.link.analyser_party_refresh();
            }
            let window = widgets::build(
                &mut commands,
                &skins,
                owner.generation(),
                *tool,
                panel.capabilities,
            );
            if let Some(regions) = regions.as_ref() {
                commands.entity(regions.analyzers).add_child(window.overlay);
            }
            windows.push(window);
        } else if *tool == Tool::Party
            && !panel.party_pending
            && panel.party_pending_revision != panel.party_revision
        {
            // Somebody joined or left since the last question.
            play.link.analyser_party_refresh();
        }
        let Some(window) = windows
            .iter_mut()
            .find(|window| window.key == (owner.generation(), *tool))
        else {
            continue;
        };
        if let Some(root) = window.boss_rows {
            let bosses = play.link.boss_encounter_panel();
            let (rows, deadlines): (Vec<_>, Vec<_>) =
                oteryn_client_ui::analyser::bosses::rows(&panel, &bosses)
                    .into_iter()
                    .map(|(key, deadline)| {
                        let label = oteryn_client_ui::boss_encounter::boss_label(&bosses, key);
                        let portrait = boss_rows::portrait(&bosses, key);
                        ((key.clone(), label.into_owned(), portrait), *deadline)
                    })
                    .unzip();
            if rows != window.boss_links {
                window.boss_times =
                    boss_rows::replace(&mut commands, root, &skins, owner.generation(), &rows);
                window.boss_links = rows;
            }
            for ((text, shown), deadline) in window.boss_times.iter_mut().zip(deadlines) {
                let left = oteryn_client_ui::analyser::bosses::cooldown(&bosses, deadline);
                if *shown != left {
                    let ready = left == oteryn_client_ui::analyser::bosses::cooldown(&bosses, 0);
                    commands
                        .entity(*text)
                        .try_insert((Text::new(&left), TextColor(boss_rows::time_colour(ready))));
                    *shown = left;
                }
            }
        }
        if window.needs_cooldowns && !play.link.boss_encounter_panel().pending {
            play.link
                .boss_encounter_request(oteryn_client_ui::boss_encounter::Intent::Refresh);
            window.needs_cooldowns = false;
        }
        if matches!(
            tool,
            Tool::LootTracker | Tool::Input | Tool::Hunting | Tool::Session | Tool::Kills
        ) {
            play.link.charm_race_names_request();
        }
        if let Some(caption) = window.tracker_filter {
            commands
                .entity(caption)
                .try_insert(Text::new(if panel.loot_only_tracked {
                    labels::translate("Show all drops")
                } else {
                    labels::translate("Show tracked only")
                }));
        }
        let polish = oteryn_client_ui::localization::current()
            == oteryn_client_ui::localization::Language::Pl;
        let level = (*tool == Tool::Xp)
            .then(|| play.link.skills_widget().level_progress)
            .flatten();
        let held = waiting && !window.text.is_empty();
        if (window.text != text && !held)
            || window.summary.polish != Some(polish)
            || window.summary.level != level
        {
            window
                .summary
                .update(&mut commands, &skins, report_panel, polish, level);
            commands.entity(window.report).try_insert(Text::new(&text));
            window.text = text;
        }
    }
}

fn report_frames(
    mut commands: Commands,
    frame: Option<Res<ReportFrame>>,
    overlays: Query<Entity, Added<Overlay>>,
) {
    let Some(frame) = frame else { return };
    for entity in &overlays {
        commands
            .entity(entity)
            .try_insert(oteryn_client_ui_bevy::frame(
                frame.0.clone(),
                [4., 17., 4., 4.],
            ));
    }
}

/// Analyser selectors with the state that picks their bevel.
type SelectorButtons<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Has<bevy::ui::Pressed>,
        Has<bevy::ui::Checked>,
        Option<&'static bevy::picking::hover::Hovered>,
        Option<&'static oteryn_client_ui_bevy::FramePalette>,
    ),
    With<Selector>,
>;

fn selector_bevels(mut commands: Commands, buttons: SelectorButtons) {
    for (id, pressed, checked, interaction, current) in &buttons {
        let next = selector_palette(pressed || checked, interaction.is_some_and(|hover| hover.0));
        if current != Some(&next) {
            commands.entity(id).try_insert(next);
        }
    }
}

fn selector_palette(down: bool, hover: bool) -> oteryn_client_ui_bevy::FramePalette {
    let light = Color::srgb_u8(119, 119, 119);
    let dark = Color::srgb_u8(37, 37, 37);
    oteryn_client_ui_bevy::FramePalette {
        fill: if down {
            Color::srgba_u8(0, 0, 0, 48)
        } else if hover {
            Color::srgba_u8(255, 255, 255, 12)
        } else {
            Color::NONE
        },
        highlight: if down { dark } else { light },
        shadow: if down { light } else { dark },
        ink: if hover || down {
            Color::WHITE
        } else {
            Color::srgb_u8(195, 195, 195)
        },
        muted_ink: Color::srgb_u8(128, 128, 128),
    }
}

#[test]
fn selector_retains_the_sidebar_texture_and_inverts_on_activation() {
    let idle = selector_palette(false, false);
    let active = selector_palette(true, false);
    assert_eq!(idle.fill, Color::NONE);
    assert_eq!(idle.highlight, active.shadow);
    assert_eq!(idle.shadow, active.highlight);
    assert_ne!(idle.fill, selector_palette(false, true).fill);
}

fn style_selectors(
    mut commands: Commands,
    buttons: Query<(Entity, &Children), Added<Selector>>,
    captions: Query<(), With<oteryn_client_ui_bevy::ButtonCaption>>,
) {
    for (entity, children) in &buttons {
        commands
            .entity(entity)
            .entry::<Node>()
            .and_modify(|mut button| {
                button.height = px(super::otui::SELECTOR_BUTTON_H);
                button.min_height = px(super::otui::SELECTOR_BUTTON_H);
                button.width = percent(100.);
                button.flex_shrink = 0.;
                button.align_items = AlignItems::Center;
                button.justify_content = JustifyContent::Center;
            });
        for child in children {
            if captions.contains(*child) {
                commands
                    .entity(*child)
                    .entry::<TextFont>()
                    .and_modify(|mut font| {
                        font.font_size = bevy::text::FontSize::Px(8.);
                    });
            }
        }
    }
}

pub fn title(tool: Tool) -> &'static str {
    if !labels::polish() {
        return tool.title();
    }
    match tool {
        Tool::Session => "Sesja polowania",
        Tool::Loot => "Analiza łupów",
        Tool::Supplies => "Analiza zapasów",
        Tool::Impact => "Obrażenia i leczenie",
        Tool::Input => "Przyjęte obrażenia",
        Tool::Experience => "Analiza PD",
        Tool::LootTracker => "Śledzenie łupów",
        Tool::Party => "Polowanie drużyny",
        Tool::Bosses => "Czasy bossów",
        Tool::Overview => "Podsumowanie",
        Tool::Hunting => "Polowanie",
        Tool::Damage => "Zadane obrażenia",
        Tool::Healing => "Leczenie",
        Tool::Kills => "Licznik zabójstw",
    }
}
