//! Server-confirmed Bosstiary catalogue, progress and hazard level, independent of slots and trackers.
use super::super::{
    owner::{HostOwner, Phase},
    ui::Skins,
};
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::boss_encounter::{BossCategory, Intent, catalogue_cards, slot_text};

#[derive(Component)]
struct Window;
#[derive(Component)]
struct BossSearch;
#[derive(Component, Clone, Copy)]
struct Action {
    generation: u64,
    kind: Kind,
}
/// One Bosstiary control: a server request, or a retained selection the next request uses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Request(Intent),
    Boss(bool),
    Difficulty,
    Search,
    Rarity(u8),
    Stage(u8),
    Slot,
    SlotBoss(bool),
    ConfirmRemove,
    CancelRemove,
}

/// The slot removal waiting for its confirmation: the session, slot, boss and fee asked about.
#[derive(Resource, Default)]
struct Removal(Option<(u64, String, String, u64)>);
impl Removal {
    /// The slot and fee asked about, while the panel still shows that session, slot, boss and fee.
    fn asked(
        &self,
        generation: u64,
        panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel,
    ) -> Option<(&str, u64)> {
        let (session, slot, boss, fee) = self.0.as_ref()?;
        let (shown, price) = removable(panel)?;
        (*session == generation && *slot == panel.fields[1] && *boss == shown && *fee == price)
            .then_some((slot.as_str(), *fee))
    }
}
/// One scroll position per catalogue category and page.
fn scroll_key(panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel) -> u32 {
    let after = panel
        .catalogue_query
        .as_ref()
        .map_or(0, |query| query.after);
    ((panel.browser_category as u32) << 28) | (after & 0x0fff_ffff)
}
/// The boss of the selected slot and the gold its removal costs.
fn removable(panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel) -> Option<(&str, u64)> {
    let slots = panel.slots.as_ref()?;
    let at = panel.fields[1].parse::<usize>().ok()?.checked_sub(1)?;
    let boss = slots.bosses.get(at).filter(|boss| !boss.is_empty())?;
    Some((boss, slots.remove_fee))
}

/// The "Track kills" toggle of one boss entry, by the server's boss key.
#[derive(Component, Clone)]
struct TrackToggle {
    generation: u64,
    key: String,
    track: bool,
}
/// The Bosstiary tracker as the entry toggles show it: tracked boss keys, and whether the
/// tracker can take a change now.
#[derive(Clone, PartialEq, Eq)]
struct Tracking {
    keys: Vec<String>,
    ready: bool,
    feedback: Option<&'static str>,
}

#[derive(Resource, Default)]
struct Snapshot(
    Option<(
        u64,
        oteryn_client_ui::boss_encounter::BossEncounterPanel,
        Tracking,
        bool,
    )>,
    // The session generation whose restored window already asked for its catalogue.
    Option<u64>,
);
pub(super) fn install(app: &mut App) {
    app.init_resource::<Snapshot>()
        .init_resource::<Removal>()
        .add_systems(Update, project);
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    roots: Query<Entity, With<Window>>,
    drafts: Query<&bevy::text::EditableText, With<BossSearch>>,
    mut snapshot: ResMut<Snapshot>,
    mut removal: ResMut<Removal>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| {
            owner.phase == Phase::Playing && owner.settings.preferences.panel_visible("bosstiary")
        })
        .map(|play| {
            let tracker = play.link.cyclopedia_tracker_panel();
            let tracking = Tracking {
                keys: tracker
                    .bosstiary_snapshot
                    .iter()
                    .flat_map(|tracked| &tracked.entries)
                    .map(|entry| entry.creature_key.clone())
                    .collect(),
                ready: tracker.selected && !tracker.tracker_busy(true),
                feedback: tracker.widget_feedback[1],
            };
            (
                owner.generation(),
                play.link.boss_encounter_panel(),
                tracking,
                play.link.boss_difficulty_panel().selected,
            )
        });
    // A window restored as visible was never opened, so it asks for its catalogue itself, once.
    if let (Some((generation, shown, ..)), Some(play)) = (&panel, &owner.play)
        && shown.selected
        && snapshot.1 != Some(*generation)
        // Another read in flight drops the request, so ask after its reply.
        && (shown.catalogue.is_some() || !shown.pending)
    {
        snapshot.1 = Some(*generation);
        if shown.catalogue.is_none() {
            play.link.boss_encounter_request(Intent::Catalogue);
        }
    }
    // A closed window, a new session or a changed slot or fee withdraws the question for good.
    if removal.0.is_some()
        && !panel
            .as_ref()
            .is_some_and(|(generation, shown, ..)| removal.asked(*generation, shown).is_some())
    {
        removal.0 = None;
    }
    if snapshot.0 == panel && !removal.is_changed() {
        return;
    }
    let draft =
        snapshot
            .0
            .as_ref()
            .zip(panel.as_ref())
            .and_then(|((old, _, _, _), (new, _, _, _))| {
                (old == new)
                    .then(|| drafts.single().ok().map(|field| field.value().to_string()))
                    .flatten()
            });
    snapshot.0 = panel.clone();
    for root in &roots {
        commands.entity(root).despawn();
    }
    let Some((generation, panel, tracking, difficulty_selected)) = panel else {
        return;
    };
    let root = commands
        .spawn((
            Window,
            crate::bevy_shell::ui::window_layout::WindowLayer("bosstiary"),
            bevy::ui_widgets::ScrollArea,
            super::install::RememberScroll("bosstiary", scroll_key(&panel)),
            GlobalZIndex(150),
            Node {
                position_type: PositionType::Absolute,
                left: px(220.),
                top: px(90.),
                width: px(650.),
                max_height: percent(75.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(12.)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.08, 0.09, 0.12)),
        ))
        .id();
    let mut text = String::from("Bosstiary\n");
    use crate::bevy_shell::game_ui::cyclopedia_navigation::{Subject, bar};
    bar(&mut commands, &skins, root, generation, Subject::Bosstiary);
    if let Some(page) = &panel.catalogue {
        text.push_str(&format!("Boss points: {}\n", page.points));
    }
    if let Some((unlocked, selected)) = panel.hazard {
        text.push_str(&format!("Hazard level: {selected} (unlocked {unlocked})\n"));
    }
    for entry in catalogue_cards(&panel) {
        text.push_str(&format!(
            "{} — {} — {} kills\n",
            entry.name,
            entry.category_name(),
            entry.kills
        ));
        for (i, stage) in ["Prowess", "Expertise", "Mastery"].iter().enumerate() {
            text.push_str(&format!(
                "  {stage}: {}/{} ({} points)\n",
                entry.kills.min(entry.thresholds[i]),
                entry.thresholds[i],
                entry.points[i]
            ));
        }
    }
    if !panel.fields[0].is_empty() {
        let name = panel
            .boss_names
            .get(&panel.fields[0])
            .map_or(panel.fields[0].as_str(), String::as_str);
        text.push_str(&format!("Selected boss: {name}\n"));
        if let Some(pity) = panel.pity_windows.get(&panel.fields[0]) {
            text.push_str(&oteryn_client_ui::boss_difficulty_pity::tracker_text(pity));
            text.push('\n');
        }
    }
    text.push_str(&slot_text(&panel));
    let confirming = removal.asked(generation, &panel);
    if let Some((slot, fee)) = confirming {
        text.push_str(&lfmt!(
            "Remove the boss from slot {} for {} gold?\n",
            slot,
            fee
        ));
    }
    if !panel.summary.is_empty() {
        text.push_str(&panel.summary);
        text.push('\n');
    }
    if let Some(feedback) = &panel.feedback {
        text.push_str(feedback);
    }
    let label = commands
        .spawn((
            Text::new(text),
            TextFont {
                font: skins.font.clone().into(),
                font_size: 15.0.into(),
                ..default()
            },
        ))
        .id();

    let row = commands
        .spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(6.),
            row_gap: px(4.),
            ..default()
        })
        .id();
    let search = commands
        .spawn((
            BossSearch,
            bevy::ui_widgets::TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
            bevy::text::EditableText::new(draft.as_deref().unwrap_or(&panel.browser_search)),
            TextFont {
                font: skins.font.clone().into(),
                font_size: 15.0.into(),
                ..default()
            },
            Node {
                width: percent(100.),
                min_height: px(24.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(search);
    for (label, kind) in [
        ("Search by name", Kind::Search),
        ("Bane", Kind::Rarity(1)),
        ("Archfoe", Kind::Rarity(2)),
        ("Nemesis", Kind::Rarity(3)),
        ("No kills", Kind::Stage(0)),
        ("Few kills", Kind::Stage(1)),
        ("Prowess", Kind::Stage(2)),
        ("Expertise", Kind::Stage(3)),
        ("Mastery", Kind::Stage(4)),
        ("Previous page", Kind::Request(Intent::CataloguePrevious)),
        ("Refresh", Kind::Request(Intent::CatalogueRefresh)),
        ("Next page", Kind::Request(Intent::CatalogueNext)),
        ("Hazard", Kind::Request(Intent::HazardQuery)),
        ("Lower hazard", Kind::Request(Intent::HazardLower)),
        ("Raise hazard", Kind::Request(Intent::HazardRaise)),
        ("Previous boss", Kind::Boss(true)),
        ("Next boss", Kind::Boss(false)),
        (tr!("Boss difficulty"), Kind::Difficulty),
        ("Enter boss room", Kind::Request(Intent::Enter)),
        ("Leave: defeated", Kind::Request(Intent::Defeated)),
        ("Leave: time out", Kind::Request(Intent::Timeout)),
        ("Boss slots", Kind::Request(Intent::SlotsDetailed)),
        ("Next slot", Kind::Slot),
        ("Previous slot boss", Kind::SlotBoss(true)),
        ("Next slot boss", Kind::SlotBoss(false)),
        ("Equip slot", Kind::Request(Intent::SlotEquipSelected)),
        ("Remove slot", Kind::Request(Intent::SlotRemoveSelected)),
        ("Confirm", Kind::ConfirmRemove),
        ("Cancel", Kind::CancelRemove),
    ] {
        if kind == Kind::Difficulty && !difficulty_selected
            || matches!(kind, Kind::ConfirmRemove | Kind::CancelRemove) && confirming.is_none()
        {
            continue;
        }
        let button = commands
            .spawn((
                oteryn_client_ui_bevy::button(skins.buttons.clone(), 120.),
                Action {
                    generation: owner.generation(),
                    kind,
                },
            ))
            .observe(activate)
            .id();
        let caption = commands
            .spawn((
                Text::new(match kind {
                    Kind::Stage(i) if panel.hidden_stages & (1 << i) != 0 => {
                        format!("Show {label}")
                    }
                    Kind::Rarity(i) if panel.hidden_rarities & (1 << i) != 0 => {
                        format!("Show {label}")
                    }
                    Kind::Stage(_) | Kind::Rarity(_) => format!("Hide {label}"),
                    _ => label.into(),
                }),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(row).add_child(button);
    }
    commands.entity(root).add_child(row);
    commands.entity(root).add_child(label);
    track_toggles(&mut commands, &skins, root, generation, &panel, &tracking);
}
/// Tibia's "Track kills" checkbox on each boss entry; the server takes a Bosstiary tracker
/// change only after the boss's first credited kill.
fn track_toggles(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    generation: u64,
    panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel,
    tracking: &Tracking,
) {
    if let Some(feedback) = tracking.feedback {
        let line = commands
            .spawn((
                Text::new(feedback),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
            ))
            .id();
        commands.entity(root).add_child(line);
    }
    for entry in catalogue_cards(panel) {
        let tracked = tracking.keys.contains(&entry.key);
        let row = commands
            .spawn(Node {
                column_gap: px(6.),
                align_items: AlignItems::Center,
                ..default()
            })
            .id();
        let name = commands
            .spawn((
                Text::new(entry.name.clone()),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
            ))
            .id();
        let button = commands
            .spawn((
                oteryn_client_ui_bevy::button(skins.buttons.clone(), 140.),
                TrackToggle {
                    generation,
                    key: entry.key.clone(),
                    track: !tracked,
                },
            ))
            .observe(track)
            .id();
        if !tracking.ready || entry.kills == 0 {
            commands
                .entity(button)
                .try_insert(bevy::ui::InteractionDisabled);
        }
        let caption = commands
            .spawn((
                Text::new(if tracked {
                    tr!("Stop tracking kills")
                } else {
                    tr!("Track kills")
                }),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(row).add_children(&[name, button]);
        commands.entity(root).add_child(row);
    }
}
/// Bosstiary is an ordinary sidebar window. Its controls can sit above an
/// existing dialog without turning the window itself into a gameplay fence.
#[derive(bevy::ecs::system::SystemParam)]
struct WindowAccess<'w, 's> {
    guard: super::modal::ModalGuard<'w, 's>,
    windows: Query<'w, 's, &'static GlobalZIndex, With<Window>>,
    parents: Query<'w, 's, &'static ChildOf>,
    modals: Query<'w, 's, (Entity, &'static GlobalZIndex), With<super::GameModal>>,
    nodes: Query<'w, 's, (&'static Node, Option<&'static Visibility>)>,
}

impl WindowAccess<'_, '_> {
    fn allows(&self, entity: Entity) -> bool {
        if self.guard.allows(entity) {
            return true;
        }
        for ancestor in std::iter::once(entity).chain(self.parents.iter_ancestors(entity)) {
            if self.nodes.get(ancestor).is_ok_and(|(node, visibility)| {
                node.display == Display::None || visibility == Some(&Visibility::Hidden)
            }) {
                return false;
            }
            if let Ok(window) = self.windows.get(ancestor) {
                return self
                    .modals
                    .iter()
                    .any(|(modal, depth)| depth.0 < window.0 && self.guard.allows(modal));
            }
        }
        false
    }
}

fn track(
    event: On<Activate>,
    toggles: Query<&TrackToggle>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
) {
    let Ok(toggle) = toggles.get(event.entity) else {
        return;
    };
    if guard.allows(event.entity)
        && owner.phase == Phase::Playing
        && owner.generation() == toggle.generation
        && !owner.modal_active()
        && let Some(play) = &owner.play
    {
        let intent = if toggle.track {
            oteryn_client_ui::cyclopedia_tracker::Intent::Add
        } else {
            oteryn_client_ui::cyclopedia_tracker::Intent::Remove
        };
        play.link
            .cyclopedia_tracker_change(true, intent, &toggle.key);
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Action>,
    search: Query<&bevy::text::EditableText, With<BossSearch>>,
    snapshot: Res<Snapshot>,
    mut removal: ResMut<Removal>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
) {
    let Ok(action) = controls.get(event.entity) else {
        return;
    };
    if guard.allows(event.entity)
        && owner.phase == Phase::Playing
        && owner.generation() == action.generation
        && !owner.modal_active()
        && let Some(play) = &owner.play
    {
        // Any other control withdraws the question.
        let confirmed = (removal.0.is_some() && action.kind == Kind::ConfirmRemove)
            && removal
                .asked(action.generation, &play.link.boss_encounter_panel())
                .is_some();
        if removal.0.is_some() {
            removal.0 = None;
        }
        match action.kind {
            Kind::ConfirmRemove if confirmed => {
                play.link.boss_encounter_request(Intent::SlotRemoveSelected)
            }
            Kind::ConfirmRemove | Kind::CancelRemove => {}
            Kind::Request(Intent::SlotRemoveSelected) => {
                let panel = play.link.boss_encounter_panel();
                match removable(&panel) {
                    Some((boss, fee)) => {
                        removal.0 = Some((
                            action.generation,
                            panel.fields[1].clone(),
                            boss.to_owned(),
                            fee,
                        ))
                    }
                    // Nothing to remove: the request explains why.
                    None => play.link.boss_encounter_request(Intent::SlotRemoveSelected),
                }
            }
            Kind::Request(intent @ (Intent::CatalogueNext | Intent::CataloguePrevious)) => {
                if let Some((generation, displayed, _, _)) = &snapshot.0
                    && *generation == action.generation
                {
                    play.link.boss_encounter_page(displayed, intent);
                }
            }
            Kind::Request(intent) => play.link.boss_encounter_request(intent),
            Kind::Stage(i) => play.link.boss_visibility_toggle(false, i),
            Kind::Rarity(i) => play.link.boss_visibility_toggle(true, i),
            Kind::Search => {
                let Ok(search) = search.single() else { return };
                let value = search.value().to_string();
                if value.trim().len() <= 48 {
                    play.link
                        .boss_encounter_browse(value.trim(), BossCategory::All, false);
                    play.link.boss_encounter_request(Intent::Catalogue);
                }
            }
            Kind::Boss(previous) => play.link.bosstiary_select_boss(previous),
            Kind::Difficulty => play.link.bosstiary_difficulty_open(),
            Kind::Slot => play.link.boss_slot_select_slot(),
            Kind::SlotBoss(previous) => play.link.boss_slot_select_boss(previous),
        }
    }
}

#[cfg(test)]
mod tests;
