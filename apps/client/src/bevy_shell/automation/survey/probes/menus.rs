//! Opens the menus of a right click: the map, an own item, a chat tab, a row of the battle list.
use super::{Eyes, Job, MenuOf, PAUSE, Probes, Stage, tile};
use crate::{
    automation::survey::{Verdict, distance},
    bevy_shell::{
        automation::Controls,
        game_ui::{chat, hud},
        owner::HostOwner,
    },
    play::{MousePreset, MouseScheme},
};
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput},
    },
    picking::{
        backend::HitData,
        events::{Pointer, PointerClick, PointerPress},
        pointer::{Location, PointerButton, PointerId},
    },
    prelude::*,
};
use oteryn_client_ui::world_interaction::menu::Target;
use oteryn_session::{EntityKind, WorldSpatialEntity};
use std::time::{Duration, Instant};

/// In the classic mouse scheme a right click alone uses the item; with Ctrl it opens the menu.
pub(super) fn needs_control(owner: &HostOwner) -> bool {
    owner.settings.preferences.controls.scheme == MouseScheme::Classic
}

pub(super) fn control_key(controls: &mut Controls<'_, '_>, down: bool) {
    let Some(window) = controls.windows.iter().next() else {
        return;
    };
    controls.keys.write(KeyboardInput {
        key_code: KeyCode::ControlLeft,
        logical_key: Key::Control,
        state: if down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
        text: None,
        repeat: false,
        window,
    });
}

fn press_and_release(
    commands: &mut Commands<'_, '_>,
    entity: Entity,
    position: Vec2,
    button: PointerButton,
) {
    let pointer = Pointer::new(
        PointerId::Mouse,
        Location {
            target: bevy::camera::NormalizedRenderTarget::None {
                width: 1,
                height: 1,
            },
            position,
        },
    );
    let hit = HitData::new(Entity::PLACEHOLDER, 0., None, None);
    commands.trigger(PointerPress {
        entity,
        pointer: pointer.clone(),
        button,
        hit: hit.clone(),
        count: 1,
    });
    commands.trigger(PointerClick {
        entity,
        pointer,
        button,
        hit,
        duration: Duration::ZERO,
        count: 1,
    });
}

impl Probes {
    pub(super) fn open_menu(
        &mut self,
        now: Instant,
        of: MenuOf,
        owner: &mut HostOwner,
        controls: &Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
    ) {
        let Some(play) = owner.play.as_ref() else {
            return;
        };
        let eyes = Eyes {
            play,
            screen: &controls.screen,
            sights: &controls.sights,
        };
        let run = self.run(now, Job::Menu(of), eyes);
        let opened = match of {
            MenuOf::GroundItem | MenuOf::Creature | MenuOf::Npc => on_map(of, owner),
            MenuOf::OwnItem | MenuOf::ChatTab | MenuOf::BattleRow => {
                on_screen(of, owner, controls, commands)
            }
        };
        match opened {
            Ok(()) => self.stage = Stage::Waiting(Box::new(run)),
            Err(why) => {
                self.found("context_menu", &run.label, Verdict::NotTested, why);
                self.stage = Stage::Next {
                    at: Some(now + PAUSE),
                };
            }
        }
    }
}

fn on_map(of: MenuOf, owner: &mut HostOwner) -> Result<(), &'static str> {
    let play = owner.play.as_ref().ok_or("the session ended")?;
    let own = play.view.own_position();
    let place = if of == MenuOf::GroundItem {
        let mut places = (-5..=5)
            .flat_map(|y| (-7..=7).map(move |x| (x, y)))
            .map(|(x, y)| oteryn_session::ActorPosition {
                x: own.x + x,
                y: own.y + y,
                floor: own.floor,
            })
            .collect::<Vec<_>>();
        places.sort_by_key(|at| distance(*at, own));
        places.into_iter().find(|at| {
            matches!(
                play.view.world_context_target(tile(*at)),
                Some(Target::Item(_) | Target::Object(_))
            )
        })
    } else {
        let kind = if of == MenuOf::Npc {
            EntityKind::Npc
        } else {
            EntityKind::Creature
        };
        let wanted = |row: &&WorldSpatialEntity| {
            row.kind == kind
                && row.position.floor == own.floor
                && row.position.x.abs_diff(own.x) <= 7
                && row.position.y.abs_diff(own.y) <= 5
        };
        let rows = play.view.visible_entities().iter().filter(wanted);
        rows.map(|row| row.position)
            .min_by_key(|at| distance(*at, own))
    };
    let place = place.ok_or("none is in view")?;
    owner.request_world_context(tile(place));
    Ok(())
}

fn on_screen(
    of: MenuOf,
    owner: &HostOwner,
    controls: &Controls<'_, '_>,
    commands: &mut Commands<'_, '_>,
) -> Result<(), &'static str> {
    let sights = &controls.sights;
    let shown = |entity: &Entity| controls.screen.drawn(*entity) && controls.guard.allows(*entity);
    let entity = match of {
        MenuOf::OwnItem => sights
            .items
            .iter()
            .filter(|(_, slot)| slot.item.is_some())
            .map(|(entity, _)| entity)
            .find(shown),
        MenuOf::ChatTab => sights
            .tabs
            .iter()
            .filter(|(_, control)| matches!(control.action, chat::Action::Tab(_)))
            .map(|(entity, _)| entity)
            .find(shown),
        _ => sights
            .rows
            .iter()
            .filter(|(_, row)| matches!(row.command, hud::Command::Attack(_)))
            .map(|(entity, _)| entity)
            .find(shown),
    }
    .ok_or("none is on the screen")?;
    let preferences = &owner.settings.preferences;
    let swapped = (preferences.controls.mouse == MousePreset::LeftHanded)
        ^ preferences.swap_mouse_buttons
        && of == MenuOf::BattleRow;
    let button = if swapped {
        PointerButton::Primary
    } else {
        PointerButton::Secondary
    };
    press_and_release(commands, entity, sights.middle(entity), button);
    Ok(())
}
