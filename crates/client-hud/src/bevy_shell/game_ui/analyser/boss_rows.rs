//! One row per boss with its cooldown; a click opens the boss in the Bosstiary.
use super::*;
use crate::bevy_shell::ui::{Control as Toolbar, toolbar};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub struct BossLink(pub u64, pub String);

/// Any text shorter than two letters lists every boss, as in OTClient.
pub(super) fn search(
    owner: NonSend<HostOwner>,
    fields: Query<(&ConfigField, &bevy::text::EditableText), Changed<bevy::text::EditableText>>,
) {
    let Some(play) = &owner.play else { return };
    for (field, text) in &fields {
        if field.1 != Tool::Bosses {
            continue;
        }
        let value = text.value().to_string();
        let value = value.trim();
        let search = if value.chars().count() > 1 { value } else { "" };
        play.link.analyser_boss_search(search);
    }
}

pub(super) fn replace(
    commands: &mut Commands,
    root: Entity,
    skins: &Skins,
    generation: u64,
    rows: &[(String, String)],
) -> Vec<(Entity, String)> {
    commands.entity(root).despawn_children();
    let mut times = Vec::with_capacity(rows.len());
    for (key, label) in rows {
        let row = commands
            .spawn((
                source::button(skins.buttons.clone(), 150.),
                BossLink(generation, key.clone()),
            ))
            .observe(open)
            .id();
        let caption = commands
            .spawn(source::button_caption(label, skins.font.clone()))
            .id();
        let time = commands
            .spawn(source::button_caption("", skins.font.clone()))
            .id();
        commands.entity(row).add_children(&[caption, time]);
        commands.entity(row).entry::<Node>().and_modify(|mut node| {
            node.width = percent(100.);
            node.column_gap = px(4.);
            node.justify_content = JustifyContent::SpaceBetween;
        });
        commands.entity(root).add_child(row);
        times.push((time, String::new()));
    }
    times
}
fn open(
    event: On<Activate>,
    links: Query<&BossLink>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
) {
    let Ok(BossLink(generation, key)) = links.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity) || owner.input_locked() || owner.generation() != *generation {
        return;
    }
    let Some(play) = &owner.play else { return };
    let bosses = play.link.boss_encounter_panel();
    let panel = play.link.analyser_panel();
    if bosses.pending
        || !bosses.selected
        || !panel.open_tools.contains(&Tool::Bosses)
        || !oteryn_client_ui::analyser::bosses::rows(&panel, &bosses)
            .iter()
            .any(|(name, _)| name == key)
    {
        return;
    }
    if !play.link.tracked_boss_open(key) {
        return;
    }
    if !owner.settings.preferences.panel_visible("bosstiary") {
        toolbar::open_toolbar(&mut owner, Toolbar::Panel("bosstiary"));
    }
    owner.boss_tab = Default::default();
    owner.boss_slots_due = false;
}
