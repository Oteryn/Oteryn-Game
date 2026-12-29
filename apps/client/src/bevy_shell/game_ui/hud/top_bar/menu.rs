//! The right button on the status bar: `openDropMenu` of `widgets/statsbar.lua`. Each entry writes
//! the setting that the Options window has.
use super::*;
use crate::{
    bevy_shell::{
        game_ui::hud_panes::context_menu,
        gameplay_dialogs::popup::{Item, context_caption as caption},
    },
    play::ReferencePreferences,
};
use bevy::picking::{events::PointerClick, pointer::PointerButton};

#[derive(Component, Clone, Copy)]
enum Change {
    Style(u8),
    Bottom(bool),
    Experience(bool),
    /// A skill, by its place in the saved settings, and whether it shows.
    Skill(usize, bool),
    Hide,
}

/// By the saved number of the style.
const STYLES: [(&str, &str); 4] = [
    ("Switch to Default Style", "Zmień styl na domyślny"),
    ("Switch to Compact Style", "Zmień styl na zwarty"),
    ("Switch to Large Style", "Zmień styl na duży"),
    ("Switch to Parallel Style", "Zmień styl na równoległy"),
];

/// The skills in the order of `skillsTuples`, each by its place in the saved settings.
const SKILLS: [(usize, &'static str, &'static str); 8] = [
    (0, "Magic Level", "poziom magiczny"),
    (4, "Axe Fighting Skill", "walkę toporem"),
    (2, "Club Fighting Skill", "walkę obuchem"),
    (5, "Distance Fighting Skill", "walkę na dystans"),
    (1, "Fist Fighting Skill", "walkę wręcz"),
    (6, "Shielding Fighting Skill", "obronę tarczą"),
    (3, "Sword Fighting Skill", "walkę mieczem"),
    (7, "Fishing Fighting Skill", "wędkowanie"),
];

fn show_or_hide(shown: bool, en: &'static str, pl: &'static str) -> Item {
    let verb = if shown {
        caption("Hide", "Ukryj")
    } else {
        caption("Show", "Pokaż")
    };
    Item::entry(format!("{verb} {}", caption(en, pl)))
}

fn rows(prefs: &ReferencePreferences) -> Vec<(Item, Option<Change>)> {
    let mut rows: Vec<_> = STYLES
        .into_iter()
        .zip(0..)
        .filter(|(_, style)| *style != prefs.status_bar_style.min(3))
        .map(|((en, pl), style)| (Item::entry(caption(en, pl)), Some(Change::Style(style))))
        .collect();
    let place = if prefs.status_bar_bottom {
        caption("Switch to Top Style", "Przenieś na górę")
    } else {
        caption("Switch to Bottom Style", "Przenieś na dół")
    };
    rows.push((
        Item::entry(place),
        Some(Change::Bottom(!prefs.status_bar_bottom)),
    ));
    rows.push((Item::Separator, None));
    let experience = prefs.status_bar_experience;
    rows.push((
        show_or_hide(experience, "Level", "poziom"),
        Some(Change::Experience(!experience)),
    ));
    rows.extend(SKILLS.into_iter().map(|(skill, en, pl)| {
        let shown = prefs.status_bar_skills[skill];
        (
            show_or_hide(shown, en, pl),
            Some(Change::Skill(skill, !shown)),
        )
    }));
    rows.push((Item::Separator, None));
    rows.push((
        Item::entry(caption(
            "Hide Customisable Status Bars",
            "Ukryj konfigurowalne paski stanu",
        )),
        Some(Change::Hide),
    ));
    rows
}

pub(super) fn open(
    mut event: On<PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if event.button != PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.modal_active()
    {
        return;
    }
    event.propagate(false);
    let place = (event.pointer.location().position, scale.as_deref());
    let rows = rows(&owner.settings.preferences);
    context_menu::open_with(&mut commands, &skins, place, rows, choose);
}

fn choose(event: On<Activate>, changes: Query<&Change>, mut owner: NonSendMut<HostOwner>) {
    let Ok(change) = changes.get(event.entity) else {
        return;
    };
    if owner.modal_active() {
        return;
    }
    let mut prefs = owner.settings.preferences.clone();
    match *change {
        Change::Style(style) => prefs.status_bar_style = style,
        Change::Bottom(bottom) => prefs.status_bar_bottom = bottom,
        Change::Experience(shown) => prefs.status_bar_experience = shown,
        Change::Skill(skill, shown) => prefs.status_bar_skills[skill] = shown,
        Change::Hide => prefs.status_bar_visible = false,
    }
    owner.settings.apply(prefs);
}
