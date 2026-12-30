//! Tabs, filters, search and card choice of the boss window.
use super::*;

pub(super) fn close(
    event: On<Activate>,
    targets: Query<&Close>,
    mut owner: NonSendMut<HostOwner>,
    guard: WindowAccess,
) {
    if guard.allows(event.entity)
        && targets
            .get(event.entity)
            .is_ok_and(|c| c.0 == owner.generation())
        && owner.phase == Phase::Playing
        && owner.settings.preferences.panel_visible("bosstiary")
    {
        use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
        open_toolbar(&mut owner, Control::Panel("bosstiary"));
    }
}

pub(in crate::bevy_shell::game_ui) fn bind_tab(
    commands: &mut Commands,
    id: Entity,
    generation: u64,
    section: BossTab,
) {
    commands
        .entity(id)
        .try_insert(TabButton(generation, section))
        .observe(change_tab);
}

pub(super) fn change_tab(
    event: On<Activate>,
    buttons: Query<&TabButton>,
    guard: WindowAccess,
    mut owner: NonSendMut<HostOwner>,
    mut removal: ResMut<Removal>,
) {
    if let Ok(button) = buttons.get(event.entity)
        && guard.allows(event.entity)
        && owner.generation() == button.0
        && owner.phase == Phase::Playing
        && !owner.modal_active()
        && owner.settings.preferences.panel_visible("bosstiary")
        && owner.boss_tab != button.1
    {
        removal.0 = None;
        owner.boss_tab = button.1;
        owner.boss_slots_due = button.1 == BossTab::Slots
            && owner
                .play
                .as_ref()
                .is_some_and(|p| p.link.boss_encounter_panel().slots.is_none());
        owner.poll_boss_slots();
    }
}

pub(super) fn select_card(
    event: On<Activate>,
    cards: Query<&SelectCard>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
    mut removal: ResMut<Removal>,
) {
    if let Ok(card) = cards.get(event.entity)
        && card.generation == owner.generation()
        && owner.phase == Phase::Playing
        && !owner.modal_active()
        && owner.settings.preferences.panel_visible("bosstiary")
        && guard.allows(event.entity)
        && let Some(play) = &owner.play
    {
        let panel = play.link.boss_encounter_panel();
        if panel.selected
            && !panel.pending
            && panel.fields[0] != card.key
            && catalogue_cards(&panel).iter().any(|e| e.key == card.key)
        {
            removal.0 = None;
            play.link.boss_encounter_edit(0, card.key.clone());
        }
    }
}

pub(super) fn filter_change(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    mut commands: Commands,
    controls: Query<(&Action, Has<bevy::ui::Checked>), Without<bevy::ui::InteractionDisabled>>,
) {
    if event.is_final
        && let Ok((action, checked)) = controls.get(event.source)
        && matches!(action.kind, Kind::Stage(_) | Kind::Rarity(_))
        && event.value != checked
    {
        commands.trigger(Activate {
            entity: event.source,
        });
    }
}

pub(super) fn filter_row(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    label: &str,
    action: Action,
    checked: bool,
    disabled: bool,
) {
    use oteryn_client_ui_bevy as source;
    let mut node = source::checkbox_row(false);
    node.min_width = px(if matches!(action.kind, Kind::Rarity(_)) {
        100.
    } else {
        0.
    });
    let filter = commands
        .spawn((ChildOf(parent), source::checkbox(node), action))
        .observe(activate)
        .observe(filter_change)
        .id();
    if checked {
        commands.entity(filter).try_insert(bevy::ui::Checked);
    }
    if disabled {
        commands
            .entity(filter)
            .try_insert(bevy::ui::InteractionDisabled);
    }
    commands.spawn((
        ChildOf(filter),
        source::checkbox_indicator(if checked {
            skins.checked.clone()
        } else {
            skins.unchecked.clone()
        }),
    ));
    commands.spawn((
        ChildOf(filter),
        source::text(label, source::font(skins.font.clone(), false)),
    ));
}

pub(super) fn switch_sheet(
    event: On<Activate>,
    buttons: Query<&SheetButton>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
    mut page: ResMut<CardPage>,
) {
    if let Ok(button) = buttons.get(event.entity)
        && guard.allows(event.entity)
        && owner.generation() == button.generation
        && owner.phase == Phase::Playing
        && !owner.modal_active()
        && owner.settings.preferences.panel_visible("bosstiary")
    {
        page.0 = button.page;
    }
}

// Wait for typing to settle before requesting a fresh server catalogue.
pub(super) fn live_search(
    owner: NonSend<HostOwner>,
    fields: Query<&bevy::text::EditableText, With<BossSearch>>,
    snapshot: Res<Snapshot>,
    mut draft: Local<Option<(u64, String, std::time::Instant)>>,
) {
    let (Ok(field), Some((generation, panel, ..)), Some(play)) =
        (fields.single(), snapshot.0.as_ref(), owner.play.as_ref())
    else {
        *draft = None;
        return;
    };
    let value = field.value().to_string();
    let value = value.trim();
    if owner.phase != Phase::Playing
        || owner.boss_tab != BossTab::Catalogue
        || *generation != owner.generation()
        || !panel.selected
        || value.len() > 48
        || value == panel.browser_search
        || owner.modal_active()
    {
        *draft = None;
        return;
    }
    let Some((_, _, since)) = draft
        .as_ref()
        .filter(|(g, q, _)| g == generation && q == value)
    else {
        *draft = Some((*generation, value.into(), std::time::Instant::now()));
        return;
    };
    if !panel.pending && since.elapsed() >= std::time::Duration::from_millis(350) {
        play.link
            .boss_encounter_browse(value, BossCategory::All, false);
        play.link.boss_encounter_request(Intent::Catalogue);
        *draft = None;
    }
}
