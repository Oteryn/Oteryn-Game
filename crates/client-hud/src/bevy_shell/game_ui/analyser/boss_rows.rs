//! One row per boss with its cooldown; a click opens the boss in the Bosstiary.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::{portraits::Portrait, species::species},
    ui::{Control as Toolbar, toolbar},
};
use oteryn_client_ui::boss_encounter::BossEncounterPanel;
use oteryn_client_ui_bevy as source;

/// The height of a boss and the side of its portrait.
const ROW: f32 = 36.;
const PICTURE: f32 = 32.;

#[derive(Component)]
pub struct BossLink(pub u64, pub String);

/// Any text shorter than two letters lists every boss, as in OTClient.
pub fn search(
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

/// The X of the search field.
#[derive(Component)]
pub struct ClearSearch(pub Entity);

pub(super) fn clear_search(
    event: On<Activate>,
    buttons: Query<&ClearSearch>,
    guard: ModalGuard,
    mut fields: Query<&mut bevy::text::EditableText>,
) {
    if guard.allows(event.entity)
        && let Ok(button) = buttons.get(event.entity)
        && let Ok(mut field) = fields.get_mut(button.0)
    {
        let mut empty = bevy::text::EditableText::new("");
        empty.max_characters = field.max_characters;
        *field = empty;
    }
}

/// A boss that is ready is grey, the others count in orange.
pub(super) fn time_colour(ready: bool) -> Color {
    if ready {
        Color::srgb_u8(0xc0, 0xc0, 0xc0)
    } else {
        Color::srgb_u8(0xff, 0x98, 0x54)
    }
}

/// A boss: its key, its name and the creature that stands for it.
pub type Line = (String, String, Option<Portrait>);

/// The creature of a boss room, from the boss list or the shipped species.
pub(super) fn portrait(bosses: &BossEncounterPanel, key: &str) -> Option<Portrait> {
    let creature = key.replacen("oteryn:boss.", "oteryn:creature.", 1);
    bosses
        .catalogue
        .iter()
        .flat_map(|page| &page.entries)
        .find(|entry| entry.key == creature)
        .map(|entry| Portrait::new(entry.object, entry.look))
        .or_else(|| species(&creature).map(|known| Portrait::new(known.object, known.look)))
}

pub(super) fn replace(
    commands: &mut Commands,
    root: Entity,
    skins: &Skins,
    generation: u64,
    rows: &[Line],
) -> Vec<(Entity, String)> {
    commands.entity(root).despawn_children();
    let mut times = Vec::with_capacity(rows.len());
    for (key, label, portrait) in rows {
        let row = commands
            .spawn((
                source::button(skins.buttons.clone(), 150.),
                BossLink(generation, key.clone()),
                crate::bevy_shell::hints::Hint(label.clone()),
            ))
            .observe(open)
            .id();
        commands.entity(row).entry::<Node>().and_modify(|mut node| {
            node.width = percent(100.);
            node.height = px(ROW);
            node.overflow = Overflow::clip();
        });
        if let Some(portrait) = portrait {
            commands.spawn((
                ChildOf(row),
                *portrait,
                Pickable::IGNORE,
                sheet::styled(
                    "analyser.boss.picture",
                    Node {
                        position_type: PositionType::Absolute,
                        width: px(PICTURE),
                        height: px(PICTURE),
                        ..default()
                    },
                ),
            ));
        }
        let mut line = |text: &str, top: f32| {
            commands
                .spawn(source::button_caption(text, skins.font.clone()))
                .try_insert((
                    ChildOf(row),
                    sheet::styled(
                        "analyser.boss.text",
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(PICTURE + 6.),
                            top: px(top),
                            ..default()
                        },
                    ),
                ))
                .id()
        };
        line(label, 3.);
        let time = line("", 17.);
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
