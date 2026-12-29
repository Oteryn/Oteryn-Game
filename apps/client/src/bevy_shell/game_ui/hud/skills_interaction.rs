//! Session estimates use observed replies, never an assumed server XP curve.
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::context_menu as pointer_menu,
    gameplay_dialogs::popup::{Item, context_caption},
};
use bevy::{
    picking::{events::PointerClick, pointer::PointerButton},
    window::PrimaryWindow,
};
use std::time::Duration;

/// An entry of the skills menu.
#[derive(Clone, Copy, Component)]
enum Control {
    Reset,
    /// The bar of the level (0) or of the stamina (1).
    Base(u8),
    Bar(u8),
    Group(usize),
    AllBars,
    /// Only for a layout saved by an older client, which could hide a whole row.
    AllRows,
}
/// The track of the level (0) or of the stamina (1).
#[derive(Component)]
pub(super) struct BaseTrack(pub(super) u8);
#[derive(Component)]
struct Group(usize);
#[derive(Component)]
struct Tooltip;
type SkillRows = Or<(With<Slot>, With<Header>)>;
#[derive(Default, Resource)]
struct State {
    generation: Option<u64>,
    baseline: Option<(Duration, u64)>,
    level: Option<(Duration, u32, u16)>,
    latest: Option<(u64, u32, u16)>,
    last_gain: Duration,
    details_refresh: Option<Duration>,
    hover: Option<(Entity, Duration)>,
}
impl State {
    fn observe(&mut self, now: Duration, xp: u64, level: u32, percent: u16) {
        if self.latest.is_none_or(|last| xp < last.0)
            || now.saturating_sub(self.last_gain) >= Duration::from_secs(900)
        {
            self.baseline = Some((now, xp));
            self.level = Some((now, level, percent));
            self.last_gain = now;
        }
        if self.latest.is_some_and(|last| xp > last.0) {
            self.last_gain = now;
        }
        if self
            .latest
            .is_some_and(|last| level != last.1 || percent < last.2)
        {
            self.level = Some((now, level, percent));
        }
        self.latest = Some((xp, level, percent));
    }
    fn reset(&mut self, now: Duration) {
        if let Some((xp, level, percent)) = self.latest {
            self.baseline = Some((now, xp));
            self.level = Some((now, level, percent));
        }
        self.last_gain = now;
    }
    fn estimate(&self, now: Duration) -> String {
        let Some((xp, _, percent)) = self.latest else {
            return "XP estimates unavailable".into();
        };
        let Some((start, initial)) = self.baseline else {
            return String::new();
        };
        let seconds = now.saturating_sub(start).as_secs_f64();
        let gained = xp.saturating_sub(initial);
        let rate = if seconds > 0. {
            (gained as f64 * 3600. / seconds) as u64
        } else {
            0
        };
        let mut text = format!("Session XP: {gained}\nXP/hour: {rate}");
        if seconds < 900. {
            text.push_str(" (preliminary; 15 minutes recommended)");
        }
        let eta = self.level.and_then(|(start, _, initial)| {
            let delta = percent.checked_sub(initial).filter(|delta| *delta > 0)?;
            let seconds = now.saturating_sub(start).as_secs_f64();
            (seconds > 0.).then(|| {
                (f64::from(10000 - percent.min(10000)) * seconds / f64::from(delta)).ceil() as u64
            })
        });
        text.push_str(&eta.map_or_else(
            || "\nETA: collecting level progress".into(),
            |s| {
                format!(
                    "\nEstimated next level: {}h {}m",
                    s.div_ceil(60) / 60,
                    s.div_ceil(60) % 60
                )
            },
        ));
        text.push_str("\nXP to next level: unavailable (server threshold not supplied)");
        text
    }
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<UiScale>()
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(Update, (hover, project).chain().after(super::project))
        .add_systems(Update, (groups, base_tracks))
        .add_observer(activate)
        .add_observer(context_menu);
}
fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}
fn setup(
    mut commands: Commands,
    regions: Res<super::super::super::GameRegions>,
    skins: Res<Skins>,
) {
    for index in 0..crate::play::SKILLS_GROUPS.len() {
        let row = commands
            .spawn((
                Group(index),
                source::text("", source::font(skins.font.clone(), false)),
            ))
            .id();
        commands.entity(regions.skills).add_child(row);
    }
    commands
        .spawn((
            Name::new("Skills tooltip"),
            Tooltip,
            source::text("", source::font(skins.font.clone(), false)),
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                padding: UiRect::all(px(6.)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(25, 25, 25)),
            GlobalZIndex(120),
        ))
        .try_insert(TextLayout::default());
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    time: Res<Time<Real>>,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity)
        || owner.modal_active()
        || owner.play.is_none()
        || state.generation != Some(owner.generation())
    {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    match control {
        Control::Reset => {
            state.reset(time.elapsed());
            if let Some(play) = &owner.play {
                play.link.local_persistence_notice(
                    context_caption(
                        "Experience counter has been reset.",
                        "Licznik doświadczenia został wyzerowany.",
                    )
                    .into(),
                );
            }
        }
        _ => {
            let mut prefs = owner.settings.preferences.clone();
            match control {
                Control::Base(bar) => prefs.skills_layout.toggle_bar(8 + bar),
                Control::Bar(family) => prefs.skills_layout.toggle_bar(*family),
                Control::Group(index) => prefs.skills_layout.combat_groups ^= 1 << index,
                Control::AllBars => prefs.skills_layout.toggle_all_bars(),
                Control::AllRows => prefs.skills_layout.order = (0..8).collect(),
                Control::Reset => {}
            }
            owner.settings.apply(prefs);
            let HostOwner { settings, play, .. } = &mut *owner;
            if let Some(play) = play {
                settings.sync_skills_layout(&play.link);
            }
        }
    }
}
fn groups(
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut rows: Query<(&Group, &mut Node, &mut Text)>,
    mut last: Local<[Option<(u64, Duration)>; 3]>,
) {
    for (group, mut node, mut text) in &mut rows {
        let enabled = owner.settings.preferences.skills_layout.combat_groups & (1 << group.0) != 0;
        let Some(play) = owner.play.as_ref().filter(|_| enabled) else {
            if node.display != Display::None {
                node.display = Display::None;
            }
            last[group.0] = None;
            continue;
        };
        let now = time.elapsed();
        let refresh = last[group.0].is_none_or(|(g, t)| {
            g != owner.generation() || now.saturating_sub(t) >= Duration::from_secs(10)
        });
        if refresh {
            last[group.0] = Some((owner.generation(), now));
        }
        let label = crate::play::SKILLS_GROUPS[group.0].1;
        let value = play.link.skills_group(group.0, refresh).map_or_else(
            || format!("{label}: unavailable"),
            |rows| format!("{label}\n{rows}"),
        );
        if node.display != Display::Flex {
            node.display = Display::Flex;
        }
        if text.0 != value {
            text.0 = value;
        }
    }
}
/// The bars of the level and of the stamina, which the menu shows and hides like the others.
fn base_tracks(owner: NonSend<HostOwner>, mut tracks: Query<(&BaseTrack, &mut Node)>) {
    let layout = &owner.settings.preferences.skills_layout;
    for (track, mut node) in &mut tracks {
        let display = if layout.bar_shown(8 + track.0) {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}
/// `showSkillsContextMenu` of game_skills: a right click on any row, a check on what is shown.
fn context_menu(
    event: On<PointerClick>,
    rows: Query<(), SkillRows>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    let preferences = &owner.settings.preferences;
    let swapped = (preferences.controls.mouse == crate::play::MousePreset::LeftHanded)
        ^ preferences.swap_mouse_buttons;
    let secondary = if swapped {
        PointerButton::Primary
    } else {
        PointerButton::Secondary
    };
    if event.button != secondary
        || !rows.contains(event.entity)
        || !guard.allows(event.entity)
        || owner.modal_active()
        || owner.play.is_none()
    {
        return;
    }
    pointer_menu::open(
        &mut commands,
        &skins,
        (event.pointer.location().position, scale.as_deref()),
        entries(&preferences.skills_layout),
    );
}
fn entries(
    layout: &crate::play::feature_0274_loyalty_skills::view::SkillsLayout,
) -> Vec<(Item, Option<Control>)> {
    let check = |label: &str, on, control| (Item::check(label, on), Some(control));
    let mut rows = vec![
        (
            Item::entry(context_caption(
                "Reset Experience Counter",
                "Wyzeruj licznik doświadczenia",
            )),
            Some(Control::Reset),
        ),
        (Item::Separator, None),
        check(
            skill_caption("Level"),
            layout.bar_shown(8),
            Control::Base(0),
        ),
        check(
            skill_caption("Stamina"),
            layout.bar_shown(9),
            Control::Base(1),
        ),
    ];
    for (family, name) in (0u8..).zip(oteryn_client_ui::skill_progress::SKILL_LABELS) {
        rows.push(check(
            skill_caption(name),
            layout.bar_shown(family),
            Control::Bar(family),
        ));
    }
    rows.push((Item::Separator, None));
    for (index, (en, pl)) in [
        ("Offence Stats", "Statystyki ataku"),
        ("Defence Stats", "Statystyki obrony"),
        ("Misc. Stats", "Pozostałe statystyki"),
    ]
    .into_iter()
    .enumerate()
    {
        rows.push(check(
            context_caption(en, pl),
            layout.combat_groups & (1 << index) != 0,
            Control::Group(index),
        ));
    }
    rows.push((Item::Separator, None));
    rows.push(check(
        context_caption("Show all Skill Bars", "Pokaż wszystkie paski umiejętności"),
        layout.all_bars_shown(),
        Control::AllBars,
    ));
    if layout.order.len() < 8 {
        rows.push((
            Item::entry(context_caption(
                "Show all Skills",
                "Pokaż wszystkie umiejętności",
            )),
            Some(Control::AllRows),
        ));
    }
    rows
}
fn hover(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    time: Res<Time<Real>>,
    hovered: Query<(Entity, &Hovered), SkillRows>,
    mut state: ResMut<State>,
) {
    let target = hovered
        .iter()
        .find(|(entity, hover)| hover.get() && guard.allows(*entity));
    state.hover = target
        .filter(|_| !owner.modal_active() && owner.settings.preferences.tooltips_enabled)
        .map(|(entity, _)| match state.hover {
            Some((previous, since)) if previous == entity => (entity, since),
            _ => (entity, time.elapsed()),
        });
}
// Each query reads one part of the widget.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn project(
    owner: NonSend<HostOwner>,
    #[cfg(feature = "live-ui")] preview: Option<Res<Preview>>,
    time: Res<Time<Real>>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut state: ResMut<State>,
    slots: Query<&Slot>,
    headers: Query<&InheritedVisibility, With<Header>>,
    mut tooltips: Query<(&mut Node, &mut Text), With<Tooltip>>,
) {
    let now = time.elapsed();
    let Ok((mut node, mut text)) = tooltips.single_mut() else {
        return;
    };
    let Some(play) = &owner.play else {
        *state = default();
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    if state.generation != Some(owner.generation()) {
        *state = State {
            generation: Some(owner.generation()),
            ..default()
        };
    }
    #[cfg(feature = "live-ui")]
    let offline = preview.is_some();
    #[cfg(not(feature = "live-ui"))]
    let offline = false;
    #[cfg(feature = "live-ui")]
    let panel = if offline {
        preview_panel()
    } else {
        play.link.skill_progress_panel()
    };
    #[cfg(not(feature = "live-ui"))]
    let panel = play.link.skill_progress_panel();
    if let Some(full) = panel.complete {
        state.observe(now, full.experience, full.level, full.level_percent);
    }
    if !offline {
        play.link.poll_skill_progress(Duration::from_secs(1));
    }
    if !offline
        && (headers.iter().any(|header| header.get())
            || state
                .hover
                .is_some_and(|(entity, _)| slots.get(entity).is_err()))
        && state
            .details_refresh
            .is_none_or(|last| now.saturating_sub(last) >= Duration::from_secs(30))
    {
        play.link.rest_status_request();
        play.link.potion_durations_request();
        play.link.premium_overview_refresh();
        play.link.refresh_skills_character();
        state.details_refresh = Some(now);
    }
    let Some((entity, since)) = state.hover else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let slot = slots.get(entity).ok();
    if now.saturating_sub(since)
        < Duration::from_millis(u64::from(owner.settings.preferences.tooltip_delay_ms))
    {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    }
    #[cfg(feature = "live-ui")]
    let widget = if offline {
        owner
            .settings
            .preferences
            .skills_layout
            .project(&panel, &default())
    } else {
        play.link.skills_widget()
    };
    #[cfg(not(feature = "live-ui"))]
    let widget = play.link.skills_widget();
    let next = if let Some(slot) = slot {
        let Some(row) = widget.rows.get(slot.0) else {
            if node.display != Display::None {
                node.display = Display::None;
            }
            return;
        };
        let name =
            skill_caption(oteryn_client_ui::skill_progress::SKILL_LABELS[usize::from(row.family)]);
        let progress = row.progress.map_or_else(
            || "Progress unavailable".into(),
            |p| format!("{}.{:02}% complete", p / 100, p % 100),
        );
        let counts = row.counts.map_or_else(
            || "Training counts unavailable".into(),
            |(current, required)| {
                if required == 0 {
                    "No next level".into()
                } else {
                    format!(
                        "{current}/{required}\n{} training points to next level",
                        required.saturating_sub(current)
                    )
                }
            },
        );
        format!("{name}\n{progress}\n{counts}")
    } else {
        format!(
            "{}\n{}\n{}",
            widget.header.replace("\r\n", "\n"),
            state.estimate(now),
            state.latest.map_or_else(String::new, |(_, level, _)| play
                .link
                .skills_xp_details(level))
        )
    };
    let next = if polish() {
        let mut localized = next;
        for (en, pl) in [
            ("Session XP:", "PD w sesji:"),
            ("XP/hour:", "PD/godz.:"),
            ("Estimated next level:", "Następny poziom za:"),
            ("XP estimates unavailable", "Brak danych o PD"),
            (
                "preliminary; 15 minutes recommended",
                "szacunek po 15 min będzie dokładniejszy",
            ),
            (
                "ETA: collecting level progress",
                "Zbieranie danych o postępie",
            ),
            (
                "XP to next level: unavailable (server threshold not supplied)",
                "Serwer nie podał progu następnego poziomu",
            ),
            ("Base XP rate:", "Bazowe PD:"),
            ("Stamina rate:", "Mnożnik kondycji:"),
            ("XP gain rate:", "Tempo PD:"),
            ("Low-level bonus:", "Premia za niski poziom:"),
            ("Capacity:", "Udźwig:"),
            ("Level progress:", "Postęp poziomu:"),
            ("Level progress ", "Postęp poziomu "),
            ("Level ", "Poziom "),
            ("Experience ", "Doświadczenie "),
            ("Loyalty skill bonus:", "Premia za lojalność:"),
            ("Loyalty:", "Lojalność:"),
            ("Progress unavailable", "Brak danych o postępie"),
            ("% complete", "% postępu"),
            ("Training counts unavailable", "Brak danych o treningu"),
            ("No next level", "Maksymalny poziom"),
            (
                "training points to next level",
                "pkt treningu do kolejnego poziomu",
            ),
        ] {
            if localized.contains(en) {
                localized = localized.replace(en, pl);
            }
        }
        localized
    } else {
        next
    };
    if text.0 != next {
        text.0 = next;
    }
    if let Ok(window) = windows.single()
        && window.focused
        && let Some(pointer) = window.cursor_position()
    {
        let size = Vec2::new(window.width(), window.height()) / scale.0;
        let width = (size.x - 8.).clamp(1., 330.);
        let height = (text.0.lines().count() as f32 * 13. + 12.).min(size.y);
        let position = (pointer / scale.0 + Vec2::new(12., 20.))
            .min((size - Vec2::new(width, height)).max(Vec2::ZERO));
        if node.left != px(position.x)
            || node.top != px(position.y)
            || node.width != px(width)
            || node.max_height != px(size.y)
            || node.display != Display::Flex
            || node.overflow != Overflow::clip()
        {
            node.left = px(position.x);
            node.top = px(position.y);
            node.width = px(width);
            node.max_height = px(size.y);
            node.overflow = Overflow::clip();
            node.display = Display::Flex;
        }
    } else if node.display != Display::None {
        node.display = Display::None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xp_estimates_reset_on_idle_loss_level_change_and_manual_reset() {
        let mut state = State::default();
        state.observe(Duration::ZERO, 1000, 10, 2000);
        state.observe(Duration::from_secs(60), 1600, 10, 3000);
        let text = state.estimate(Duration::from_secs(60));
        assert!(text.contains("Session XP: 600"));
        assert!(text.contains("XP/hour: 36000"));
        assert!(text.contains("Estimated next level: 0h 7m"));
        state.observe(Duration::from_secs(120), 2000, 11, 0);
        assert!(
            state
                .estimate(Duration::from_secs(120))
                .contains("collecting level progress")
        );
        state.reset(Duration::from_secs(120));
        assert!(
            state
                .estimate(Duration::from_secs(120))
                .contains("Session XP: 0")
        );
        state.observe(Duration::from_secs(180), 2600, 11, 1000);
        state.observe(Duration::from_secs(1080), 2600, 11, 1000);
        assert!(
            state
                .estimate(Duration::from_secs(1080))
                .contains("XP/hour: 0")
        );
        state.observe(Duration::from_secs(1140), 3200, 11, 2000);
        state.observe(Duration::from_secs(1150), 2500, 10, 9000);
        assert!(
            state
                .estimate(Duration::from_secs(1150))
                .contains("Session XP: 0")
        );
        assert!(
            state
                .estimate(Duration::from_secs(1150))
                .contains("collecting level progress")
        );
    }
}
