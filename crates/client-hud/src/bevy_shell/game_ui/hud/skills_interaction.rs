//! The tooltips of the skills window.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::window::PrimaryWindow;
use std::time::Duration;
#[path = "skills_groups.rs"]
mod groups;
#[path = "skills_menu.rs"]
mod menu;

#[derive(Component)]
struct Tooltip;
type SkillRows = Or<(
    With<Slot>,
    With<Header>,
    With<HeadRow>,
    With<super::CapacityRow>,
)>;
#[derive(Default, Resource)]
struct State {
    generation: Option<u64>,
    baseline: Option<(Duration, u64)>,
    /// Experience, level and the hundredths of a percent that the level has.
    latest: Option<(u64, u32, u16)>,
    last_gain: Duration,
    details_refresh: Option<Duration>,
    hover: Option<(Entity, Duration)>,
}
/// `expForLevel` of skills.lua: the experience with which a level starts.
fn experience_of(level: u32) -> u64 {
    let level = u64::from(level);
    let cubic = level.pow(3) + 17 * level;
    50 * cubic.saturating_sub(6 * level.pow(2) + 12) / 3
}
impl State {
    fn observe(&mut self, now: Duration, xp: u64, level: u32, percent: u16) {
        if self.latest.is_none_or(|last| xp < last.0)
            || now.saturating_sub(self.last_gain) >= Duration::from_secs(900)
        {
            self.baseline = Some((now, xp));
            self.last_gain = now;
        }
        if self.latest.is_some_and(|last| xp > last.0) {
            self.last_gain = now;
        }
        self.latest = Some((xp, level, percent));
    }
    fn reset(&mut self, now: Duration) {
        if let Some((xp, ..)) = self.latest {
            self.baseline = Some((now, xp));
        }
        self.last_gain = now;
    }
    fn estimate(&self, now: Duration) -> String {
        let Some((xp, level, _)) = self.latest else {
            return String::new();
        };
        let missing = experience_of(level.saturating_add(1)).saturating_sub(xp);
        let mut text = lfmt!("{} XP for next level", grouped(missing));
        let Some((start, initial)) = self.baseline else {
            return text;
        };
        let gained = xp.saturating_sub(initial);
        // The first seconds after a kill would promise millions.
        let seconds = now.saturating_sub(start).as_secs().max(60);
        let rate = gained.saturating_mul(3600) / seconds;
        text.push_str(&format!(
            "\nSession XP: {}\nXP/hour: {}",
            grouped(gained),
            grouped(rate)
        ));
        if let Some(minutes) = missing.saturating_mul(60).checked_div(rate) {
            text.push('\n');
            text.push_str(&lfmt!(
                "Next level in {} hours and {} minutes",
                minutes / 60,
                minutes % 60
            ));
        }
        text
    }
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<UiScale>()
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(Update, (hover, project).chain().after(super::project));
    groups::install(app);
    menu::install(app);
}
fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}
/// `setSkillBase` of skills.lua: the trained level and what the bonuses add or take.
fn bonus(trained: u16, current: Option<u32>) -> String {
    match current.map(|current| i64::from(current) - i64::from(trained)) {
        Some(change) if change != 0 => format!(" {trained} {change:+}"),
        _ => String::new(),
    }
}
/// `getStaminaTooltip` of skills.lua, with the rate our server gives.
fn stamina_hint(minutes: u16, rate: Option<u32>) -> String {
    let left = lfmt!(
        "You have {} hours and {} minutes left",
        minutes / 60,
        minutes % 60
    );
    let effect = match (minutes, rate) {
        (0, _) => tr!("You gain no experience and no loot from monsters"),
        (1..=840, _) => tr!("You gain only half of the experience and no loot from monsters"),
        (2341.., Some(150)) => tr!("You now gain 50% more experience"),
        (2341.., Some(_)) => {
            tr!("You do not gain 50% more experience because you have no Premium account")
        }
        _ => return left,
    };
    format!("{left}\n{effect}")
}
/// The tooltip of a row in the header, once its value is known.
fn head_hint(
    link: &crate::play::PlayLink,
    bar: SkillsBar,
    level_percent: Option<u16>,
) -> Option<String> {
    match bar {
        SkillsBar::Level => level_percent.map(|percent| {
            lfmt!(
                "You have {} percent to go",
                f64::from(10_000 - percent.min(10_000)) / 100.
            )
        }),
        SkillsBar::Stamina => link
            .hud_stamina_minutes()
            .map(|minutes| stamina_hint(minutes, link.own_stamina_rate())),
        SkillsBar::OfflineTraining => link.offline_training_minutes().map(|minutes| {
            lfmt!(
                "You have {} percent",
                100 * i64::from(minutes) / OFFLINE_FULL
            )
        }),
        SkillsBar::Skill(_) => None,
    }
}
fn setup(mut commands: Commands, skins: Res<Skins>) {
    commands
        .spawn((
            Tooltip,
            source::text("", source::font(skins.font.clone(), false)),
            sheet::styled(
                "Skills tooltip",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
            sheet::background("Skills tooltip"),
            GlobalZIndex(120),
        ))
        .try_insert(TextLayout::default());
}
fn hover(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    time: Res<Time<Real>>,
    hovered: Query<(Entity, &Hovered, Has<Header>), SkillRows>,
    mut state: ResMut<State>,
) {
    let target = hovered
        .iter()
        .filter(|(entity, hover, _)| hover.get() && guard.allows(*entity))
        // The stamina and offline training rows lie in the header and have their own tooltip.
        .min_by_key(|(.., header)| *header);
    state.hover = target
        .filter(|_| !owner.modal_active() && owner.settings.preferences.tooltips_enabled)
        .map(|(entity, ..)| match state.hover {
            Some((previous, since)) if previous == entity => (entity, since),
            _ => (entity, time.elapsed()),
        });
}
// The tooltip reads the pointer, the scale and the values of the hovered row.
#[allow(clippy::too_many_arguments)]
fn project(
    owner: NonSend<HostOwner>,
    #[cfg(feature = "live-ui")] preview: Option<Res<Preview>>,
    time: Res<Time<Real>>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut state: ResMut<State>,
    (slots, heads, capacity): (
        Query<&Slot>,
        Query<&HeadRow>,
        Query<(), With<super::CapacityRow>>,
    ),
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
        play.link.poll_skill_progress(Duration::from_secs(5));
    }
    if !offline
        && (headers.iter().any(|header| header.get())
            || state
                .hover
                .is_some_and(|(entity, _)| slots.get(entity).is_err()))
        && state
            .details_refresh
            .is_none_or(|last| now.saturating_sub(last) >= Duration::from_secs(30))
        && play.link.quiet_read()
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
        let mut lines = vec![format!(
            "{name}{}",
            bonus(row.trained, row.current.or(row.loyalty.map(u32::from)))
        )];
        if let Some(p) = row.progress {
            let left = f64::from(10_000 - p.min(10_000)) / 100.;
            lines.push(format!("{}.{:02}% complete", p / 100, p % 100));
            lines.push(lfmt!("You have {} percent to go", left));
        }
        match row.counts {
            Some((_, 0)) => lines.push("No next level".into()),
            Some((current, required)) => {
                lines.push(format!("{}/{}", grouped(current), grouped(required)));
                lines.push(format!(
                    "{} training points to next level",
                    grouped(required.saturating_sub(current))
                ));
            }
            None => {}
        }
        lines.join("\n")
    } else if let Some(hint) = heads
        .get(entity)
        .ok()
        .and_then(|head| {
            let percent = state.latest.map(|(.., percent)| percent);
            head_hint(&play.link, head.0, percent)
        })
        .or_else(|| {
            let (free, all) = play.link.capacity_ounces()?;
            capacity.contains(entity).then(|| {
                lfmt!(
                    "You have {} of {} capacity left",
                    grouped(free),
                    grouped(all)
                )
            })
        })
    {
        hint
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
            ("% complete", "% postępu"),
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
    fn the_stamina_tooltip_names_what_the_time_left_does() {
        for (minutes, rate, effect) in [
            (0, Some(0), Some("You gain no experience")),
            (840, Some(50), Some("You gain only half")),
            (841, Some(100), None),
            (2340, Some(100), None),
            (2341, Some(150), Some("You now gain 50%")),
            (2341, Some(100), Some("You do not gain 50%")),
            (2341, None, None),
        ] {
            let hint = stamina_hint(minutes, rate);
            assert!(hint.starts_with(&format!(
                "You have {} hours and {} minutes left",
                minutes / 60,
                minutes % 60
            )));
            let second = hint.lines().nth(1);
            assert_eq!(second.is_some(), effect.is_some(), "{hint}");
            assert!(effect.is_none_or(|text| second.is_some_and(|line| line.starts_with(text))));
        }
    }
    #[test]
    fn a_skill_tooltip_tells_the_level_and_its_bonus() {
        assert_eq!(bonus(80, Some(85)), " 80 +5");
        assert_eq!(bonus(80, Some(77)), " 80 -3");
        assert_eq!(bonus(80, Some(80)), "");
        assert_eq!(bonus(80, None), "");
    }
    #[test]
    fn levels_start_where_the_public_formula_says() {
        for (level, experience) in [(1, 0), (2, 100), (3, 200), (8, 4200), (100, 15_694_800)] {
            assert_eq!(experience_of(level), experience, "level {level}");
        }
    }
    #[test]
    fn xp_estimates_reset_on_idle_loss_and_manual_reset() {
        let mut state = State::default();
        let minute = |n: u64| Duration::from_secs(60 * n);
        state.observe(minute(0), 9_300, 10, 0);
        let text = state.estimate(minute(0));
        let missing = experience_of(11) - 9_300;
        assert!(
            text.contains(&format!("{} XP for next level", grouped(missing))),
            "{text}"
        );
        assert!(
            !text.contains("Next level in"),
            "nothing was gained: {text}"
        );
        state.observe(minute(1), 9_900, 10, 1000);
        let text = state.estimate(minute(1));
        assert!(text.contains("Session XP: 600"), "{text}");
        assert!(text.contains("XP/hour: 36,000"), "{text}");
        assert!(text.contains("Next level in 0 hours and"), "{text}");
        state.reset(minute(2));
        assert!(state.estimate(minute(2)).contains("Session XP: 0"));
        state.observe(minute(3), 10_500, 10, 2000);
        state.observe(minute(18), 10_500, 10, 2000);
        assert!(state.estimate(minute(18)).contains("XP/hour: 0"));
        state.observe(minute(19), 11_000, 10, 3000);
        state.observe(minute(20), 9_000, 9, 9000);
        assert!(state.estimate(minute(20)).contains("Session XP: 0"));
    }
}
