//! Equipped-weapon progress and the shortcut's unspent-perk indicator.
use super::*;
use crate::bevy_shell::{local_art::controls::Sign, ui::sheet};

use super::super::{StatusBar, parts::HoverText};
use oteryn_client_runtime::weapon_proficiency::ProficiencyCatalogueEntry;
use oteryn_client_ui::weapon_proficiency::{mastery_target, progress_level, progress_percent};

#[derive(Component)]
struct Track(u64, u32);
#[derive(Component)]
struct TrackFill;
/// The sign on the bar while the held weapon itself has a perk to choose.
#[derive(Component)]
pub struct FreePerk;
type Badges<'w, 's> = Query<
    'w,
    's,
    (&'static mut Node, Has<FreePerk>),
    (Or<(With<Unused>, With<FreePerk>)>, Without<TrackFill>),
>;
use crate::bevy_shell::ui::toolbar::grid::UnusedPerk as Unused;

pub fn install(app: &mut App) {
    app.add_systems(Update, project);
}
#[allow(clippy::too_many_arguments)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    bar: Option<Res<StatusBar>>,
    skin: Res<Skins>,
    mut tracks: Query<(Entity, &mut Track)>,
    mut badges: Badges,
    mut fills: Query<&mut Node, With<TrackFill>>,
    mut captions: Query<&mut Text>,
    children: Query<&Children>,
) {
    let Some(bar) = bar else { return };
    let play = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing);
    let mut unused = false;
    let track = play.and_then(|play| {
        let slots = play.link.equipment_slots();
        use oteryn_client_ui::equipment::{EquipmentSlot as E, ItemMoveDestination as D};
        let hands = slots
            .iter()
            .filter(|s| {
                s.available && matches!(s.destination, D::Equipment(E::LeftHand | E::RightHand))
            })
            .filter_map(|s| s.item);
        let mut poll = false;
        let result = play.link.read_proficiency_track(|panel| {
            if !panel.selected {
                return None;
            }
            poll = !panel.open;
            let page = panel.catalogue.as_ref()?;
            unused = !panel.open
                && page
                    .entries
                    .iter()
                    .any(|entry| entry.definition != 0 && choice_open(entry));
            let entry = hands
                .filter_map(|hand| {
                    page.entries
                        .iter()
                        .find(|e| e.definition == hand.item_definition_ref.get())
                })
                .next()?;
            Some((
                entry.definition,
                lfmt!(
                    "{} · {} / {} XP ({}%)",
                    entry.name,
                    entry.experience,
                    mastery_target(entry),
                    progress_percent(entry)
                ),
                next_level_percent(entry),
                level_hint(entry),
                choice_open(entry),
            ))
        });
        // Release the mailbox guard before enqueuing a request.
        if poll {
            play.link.weapon_proficiency_tick(std::time::Instant::now());
        }
        result
    });
    let free = track.as_ref().is_some_and(|(.., free)| *free);
    for (mut node, held) in &mut badges {
        let display = shown(if held { free } else { unused });
        if node.display != display {
            node.display = display;
        }
    }
    let Some((definition, label, progress, hint, _)) = track else {
        for (entity, _) in &mut tracks {
            commands.entity(entity).despawn();
        }
        return;
    };
    if let Ok((entity, mut saved)) = tracks.single_mut() {
        for mut fill in &mut fills {
            let width = percent(progress as f32);
            if fill.width != width {
                fill.width = width;
            }
        }
        *saved = Track(owner.generation(), definition);
        if let Ok(children) = children.get(entity)
            && let Some(child) = children.first()
            && let Ok(mut text) = captions.get_mut(*child)
            && text.0 != label
        {
            text.0 = label;
            commands.entity(entity).try_insert(HoverText(hint));
        }
    } else {
        let button = commands
            .spawn((
                Track(owner.generation(), definition),
                oteryn_client_ui_bevy::button(skin.buttons.clone(), 240.),
            ))
            .try_insert(HoverText(hint))
            .observe(open)
            .id();
        let text = commands
            .spawn(oteryn_client_ui_bevy::button_caption(
                label,
                skin.font.clone(),
            ))
            .id();
        let fill = commands
            .spawn((
                TrackFill,
                sheet::styled(
                    "Progress to next weapon level",
                    Node {
                        width: percent(progress as f32),
                        ..default()
                    },
                ),
                sheet::background("Progress to next weapon level"),
                crate::bevy_shell::local_art::skin::Dress::Progress,
                bevy::picking::Pickable::IGNORE,
            ))
            .id();
        let sign = commands
            .spawn((
                FreePerk,
                Sign::new("images/icon-exclamationmark.png", 4, 9),
                sheet::styled(
                    "Unused weapon perk",
                    Node {
                        display: shown(free),
                        ..default()
                    },
                ),
                bevy::picking::Pickable::IGNORE,
            ))
            .with_child((
                Text::new("!"),
                oteryn_client_ui_bevy::font(skin.font.clone(), true),
                sheet::text_color("control_buttons.badge.sign"),
                bevy::picking::Pickable::IGNORE,
            ))
            .id();
        commands.entity(button).add_children(&[text, fill, sign]);
        commands.entity(bar.0).add_child(button);
    }
}
fn shown(wanted: bool) -> Display {
    if wanted { Display::Flex } else { Display::None }
}
/// Whether a reached level of the weapon has no perk yet.
fn choice_open(entry: &ProficiencyCatalogueEntry) -> bool {
    entry
        .levels
        .iter()
        .take(progress_level(entry))
        .any(|level| level.selected.is_none())
}
/// The experience inside the level and that of the whole level; nothing after the last one.
fn level_step(entry: &ProficiencyCatalogueEntry) -> Option<(u32, u32)> {
    let mut previous = 0;
    for &threshold in entry.thresholds.iter().take(entry.levels.len() + 2) {
        if entry.experience < threshold {
            return Some((entry.experience - previous, threshold - previous));
        }
        previous = threshold;
    }
    None
}
fn next_level_percent(entry: &ProficiencyCatalogueEntry) -> u32 {
    level_step(entry).map_or(100, |(gained, whole)| {
        (u64::from(gained) * 100 / u64::from(whole)) as u32
    })
}
fn level_hint(entry: &ProficiencyCatalogueEntry) -> String {
    level_step(entry).map_or_else(
        || tr!("The last level is reached.").into(),
        |(gained, whole)| {
            lfmt!(
                "Proficiency progress: {} / {}\n{} XP to the next level",
                gained,
                whole,
                whole - gained
            )
        },
    )
}
fn open(event: On<Activate>, owner: NonSend<HostOwner>, guard: ModalGuard, tracks: Query<&Track>) {
    let Some(play) = &owner.play else { return };
    let Ok(track) = tracks.get(event.entity) else {
        return;
    };
    if track.0 == owner.generation()
        && guard.allows(event.entity)
        && !owner.input_locked()
        && !play.view.gameplay_input_blocked(&play.link)
    {
        play.link.open_equipped_proficiency(track.1);
    }
}
