//! Live analyser reports over the retained session measurements.
mod boss_rows;
mod highs;
mod output;
use output::CopyReport;
#[cfg(test)]
mod tests;
mod tracker;
mod widgets;
use super::modal::ModalGuard;
use crate::bevy_shell::{owner::HostOwner, ui::Skins};
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::analyser::{
    Tool,
    display::{Rate, Section},
};
use std::collections::VecDeque;

#[derive(Component)]
struct Overlay(Tool);
#[derive(Component)]
struct Report;
#[derive(Component)]
struct Control {
    generation: u64,
    tool: Tool,
    reset: bool,
}

#[derive(Component)]
struct Refresh {
    generation: u64,
    tool: Tool,
    boss: Option<oteryn_client_ui::boss_encounter::Intent>,
}
#[derive(Resource, Default)]
struct DisplayedBossPage(Option<oteryn_client_ui::boss_encounter::BossEncounterPanel>);

fn refresh(
    event: On<Activate>,
    controls: Query<&Refresh>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    displayed: Res<DisplayedBossPage>,
) {
    if !guard.allows(event.entity) || owner.modal_active() {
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
#[derive(Component)]
struct ConfigField(usize, Tool);
#[derive(Clone, Copy)]
enum ConfigKind {
    BossSearch,
    BossOrder(bool),
    Copy,
    Save(bool),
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
struct ConfigControl {
    generation: u64,
    tool: Tool,
    kind: ConfigKind,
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
    if !guard.allows(event.entity) || owner.modal_active() {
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
) {
    let Some(play) = &owner.play else {
        pending.0.clear();
        return;
    };
    while let Some((entity, generation, tool, kind)) = pending.0.pop_front() {
        let panel = play.link.analyser_panel();
        if generation != owner.generation()
            || owner.modal_active()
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
            ConfigKind::BossSearch => play.link.analyser_boss_search(&values[8]),
            ConfigKind::BossOrder(name) => play.link.analyser_boss_order(name),
            ConfigKind::Copy => {
                let text = if tool == Tool::Hunting {
                    oteryn_client_ui::analyser::session_text(&panel)
                } else if tool == Tool::Party {
                    party_log().unwrap_or_else(|| play.link.analyser_text_for(tool))
                } else {
                    play.link.analyser_text_for(tool)
                };
                commands.trigger(CopyReport(text));
            }
            ConfigKind::Save(json) => {
                let status = if export.submit(generation, panel, values[7].trim().into(), json) {
                    "Saving hunt report"
                } else {
                    "A hunt report is being saved"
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
                        .analyser_feedback("No complete settlement to copy");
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
pub(super) fn install(app: &mut App) {
    app.init_resource::<DisplayedBossPage>()
        .init_resource::<output::ExportTask>()
        .add_systems(Update, (output::finish, output::finish_copy))
        .init_resource::<output::CopyTask>()
        .add_observer(output::copy)
        .init_resource::<InputFocus>()
        .init_resource::<ConfigPending>()
        .add_systems(
            PostUpdate,
            finish_configuration.after(bevy::text::EditableTextSystems),
        )
        .add_observer(configure)
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Update,
            (keyboard, resolve_items, highs::sync, project).chain(),
        )
        .add_observer(activate)
        .add_observer(refresh);
    tracker::install(app);
}
pub(super) fn open(owner: &HostOwner, tool: Tool) {
    if owner.modal_active() {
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
    if !guard.allows(event.entity) || owner.modal_active() {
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
fn keyboard(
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
    if escape
        && !owner.modal_active()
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
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    mut windows: Local<Vec<widgets::Widgets>>,
    mut displayed: ResMut<DisplayedBossPage>,
) {
    displayed.0 = None;
    let panel = owner
        .play
        .as_ref()
        .and_then(|play| play.link.open_analyser_panel());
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
        } else {
            oteryn_client_ui::analyser::panel_text(&report_panel)
        };
        if *tool == Tool::Hunting {
            text.push_str("\r\n\r\n");
            text.push_str(&oteryn_client_ui::analyser::session_text(&panel));
        }
        if let Some(feedback) = panel.feedback {
            text.push_str("\r\n");
            text.push_str(feedback);
        }
        let text = text.replace("\r\n", "\n");
        if !windows
            .iter()
            .any(|window| window.key == (owner.generation(), *tool))
        {
            if *tool == Tool::Party {
                play.link.analyser_party_refresh();
            }
            windows.push(widgets::build(
                &mut commands,
                &skins,
                owner.generation(),
                *tool,
                panel.capabilities,
            ));
        }
        let Some(window) = windows
            .iter_mut()
            .find(|window| window.key == (owner.generation(), *tool))
        else {
            continue;
        };
        if let Some(root) = window.boss_rows {
            let bosses = play.link.boss_encounter_panel();
            let rows = oteryn_client_ui::analyser::bosses::rows(&panel, &bosses)
                .into_iter()
                .map(|(key, _)| {
                    let label = oteryn_client_ui::boss_encounter::boss_label(&bosses, key);
                    (key.clone(), label.into_owned())
                })
                .collect::<Vec<_>>();
            if rows != window.boss_links {
                boss_rows::replace(&mut commands, root, &skins, owner.generation(), &rows);
                window.boss_links = rows;
            }
        }
        if window.needs_cooldowns && !play.link.boss_encounter_panel().pending {
            play.link
                .boss_encounter_request(oteryn_client_ui::boss_encounter::Intent::Refresh);
            window.needs_cooldowns = false;
        }
        if let Some(caption) = window.tracker_filter {
            play.link.charm_race_names_request();
            commands
                .entity(caption)
                .try_insert(Text::new(if panel.loot_only_tracked {
                    "Show all drops"
                } else {
                    "Show tracked only"
                }));
        }
        if window.text != text {
            commands.entity(window.report).try_insert(Text::new(&text));
            window.text = text;
        }
    }
}
