//! The menu of the skills and the left click on a row: `modules/game_skills/skills.lua`,
//! `showSkillsContextMenu` and `onSkillButtonClick`.
use super::super::*;
use super::State;
use crate::bevy_shell::game_ui::hud_panes::context_menu;
use crate::bevy_shell::gameplay_dialogs::popup::{self, context_caption};
use crate::play::feature_0274_loyalty_skills::view::SkillsLayout;
use bevy::picking::{events::PointerClick, pointer::PointerButton};
use oteryn_client_ui::skill_progress::SKILL_LABELS;

#[derive(Clone, Copy, Component)]
enum Choice {
    Reset,
    Bar(SkillsBar),
    AllBars,
    Group(usize),
    /// Hides or shows a whole skill row.
    Row(u8),
    Defaults,
}

/// The open menu and the session it belongs to.
#[derive(Resource, Default)]
struct Menu(Option<(Entity, u64)>);

pub(super) fn install(app: &mut App) {
    app.init_resource::<Menu>()
        .add_systems(Update, close)
        .add_observer(click);
}

fn items(layout: &SkillsLayout) -> Vec<(popup::Item, Option<Choice>)> {
    let mut rows = vec![
        (
            popup::Item::entry(context_caption(
                "Reset Experience Counter",
                "Wyzeruj licznik PD",
            )),
            Some(Choice::Reset),
        ),
        (popup::Item::Separator, None),
    ];
    let mut check = |label: String, checked: bool, choice: Choice| {
        rows.push((popup::Item::check(label, checked), Some(choice)));
    };
    for (label, bar) in [("Level", SkillsBar::Level), ("Stamina", SkillsBar::Stamina)] {
        check(
            skill_caption(label).to_owned(),
            layout.bar_shown(bar),
            Choice::Bar(bar),
        );
    }
    for (family, label) in (0..).zip(SKILL_LABELS) {
        let bar = SkillsBar::Skill(family);
        check(
            skill_caption(label).to_owned(),
            layout.bar_shown(bar),
            Choice::Bar(bar),
        );
    }
    rows.push((popup::Item::Separator, None));
    let groups = [
        context_caption("Offence Stats", "Atak"),
        context_caption("Defence Stats", "Obrona"),
        context_caption("Misc. Stats", "Pozostałe"),
    ];
    for (index, label) in groups.into_iter().enumerate() {
        let shown = layout.combat_groups & (1 << index) != 0;
        rows.push((popup::Item::check(label, shown), Some(Choice::Group(index))));
    }
    rows.push((popup::Item::Separator, None));
    rows.push((
        popup::Item::check(
            context_caption("Show all Skill Bars", "Pokaż wszystkie paski"),
            layout.all_bars_shown(),
        ),
        Some(Choice::AllBars),
    ));
    // Beside OTClient's entries: our skill rows can be hidden and moved.
    rows.push((popup::Item::Separator, None));
    let show = context_caption("Show row:", "Pokaż wiersz:");
    for (family, label) in (0..).zip(SKILL_LABELS) {
        rows.push((
            popup::Item::check(
                format!("{show} {}", skill_caption(label)),
                layout.order.contains(&family),
            ),
            Some(Choice::Row(family)),
        ));
    }
    rows.push((
        popup::Item::entry(context_caption(
            "Restore skill visibility",
            "Przywróć widoczność",
        )),
        Some(Choice::Defaults),
    ));
    rows
}

// The click reads the rows, the settings and the look of the menu.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn click(
    event: On<PointerClick>,
    heads: Query<&HeadRow>,
    slots: Query<&Slot>,
    menu_parts: Query<(), Or<(With<Slot>, With<Header>)>>,
    guard: ModalGuard,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut owner: NonSendMut<HostOwner>,
    mut menu: ResMut<Menu>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) || owner.modal_active() || owner.play.is_none() {
        return;
    }
    let preferences = &owner.settings.preferences;
    let swapped = (preferences.controls.mouse == crate::play::MousePreset::LeftHanded)
        ^ preferences.swap_mouse_buttons;
    let (primary, secondary) = if swapped {
        (PointerButton::Secondary, PointerButton::Primary)
    } else {
        (PointerButton::Primary, PointerButton::Secondary)
    };
    if event.button == primary {
        let bar = if let Ok(head) = heads.get(event.entity) {
            Some(head.0)
        } else {
            slots.get(event.entity).ok().and_then(|slot| {
                let play = owner.play.as_ref()?;
                let widget = play.link.skills_widget();
                Some(SkillsBar::Skill(widget.rows.get(slot.0)?.family))
            })
        };
        if let Some(bar) = bar {
            change(&mut owner, |layout| layout.toggle_bar(bar));
        }
        return;
    }
    if event.button != secondary || !menu_parts.contains(event.entity) {
        return;
    }
    let (items, choices): (Vec<_>, Vec<_>) = items(&preferences.skills_layout).into_iter().unzip();
    let look = popup::Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: Some(skins.checked.clone()),
        unchecked: Some(skins.unchecked.clone()),
    };
    if let Some((old, _)) = menu.0.take() {
        commands.entity(old).despawn();
    }
    let (opened, layer) = context_menu::spawn(
        &mut commands,
        &look,
        event.pointer.location().position,
        scale.as_deref(),
        &items,
    );
    commands.entity(opened.scrim).observe(dismiss);
    for (entry, choice) in opened.entries.iter().zip(choices.into_iter().flatten()) {
        commands.entity(*entry).try_insert(choice).observe(choose);
    }
    menu.0 = Some((layer, owner.generation()));
}

fn dismiss(_: On<PointerClick>, mut menu: ResMut<Menu>, mut commands: Commands) {
    if let Some((layer, _)) = menu.0.take() {
        commands.entity(layer).despawn();
    }
}

/// Escape or a new session closes the menu.
fn close(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    owner: NonSend<HostOwner>,
    mut menu: ResMut<Menu>,
    mut commands: Commands,
) {
    let Some((layer, generation)) = menu.0 else {
        return;
    };
    if keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
        || generation != owner.generation()
        || owner.play.is_none()
    {
        commands.entity(layer).despawn();
        menu.0 = None;
    }
}

fn change(owner: &mut HostOwner, edit: impl FnOnce(&mut SkillsLayout)) {
    let mut preferences = owner.settings.preferences.clone();
    edit(&mut preferences.skills_layout);
    owner.settings.apply(preferences);
    let HostOwner { settings, play, .. } = owner;
    if let Some(play) = play {
        settings.sync_skills_layout(&play.link);
    }
}

// The choice changes the settings or the experience counter and closes the menu.
#[allow(clippy::too_many_arguments)]
fn choose(
    event: On<Activate>,
    choices: Query<&Choice>,
    guard: ModalGuard,
    time: Res<Time<Real>>,
    mut state: ResMut<State>,
    mut menu: ResMut<Menu>,
    mut owner: NonSendMut<HostOwner>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let (Ok(choice), Some((layer, generation))) = (choices.get(event.entity), menu.0.take()) else {
        return;
    };
    commands.entity(layer).despawn();
    if generation != owner.generation() {
        return;
    }
    match *choice {
        Choice::Reset => {
            state.reset(time.elapsed());
            if let Some(play) = &owner.play {
                play.link
                    .action_bar_notice("Experience counter has been reset.");
            }
        }
        Choice::Bar(bar) => change(&mut owner, |layout| layout.toggle_bar(bar)),
        Choice::AllBars => change(&mut owner, |layout| layout.toggle_all_bars()),
        Choice::Group(index) => change(&mut owner, |layout| layout.combat_groups ^= 1 << index),
        Choice::Row(family) => change(&mut owner, |layout| {
            if layout.order.contains(&family) {
                layout.order.retain(|id| *id != family);
            } else {
                layout.order.push(family);
            }
        }),
        Choice::Defaults => change(&mut owner, |layout| *layout = default()),
    }
}
