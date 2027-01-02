//! What the probes read of the game, and the uses and presses of the player that they repeat.
//! Everything goes through the same functions as the player's own clicks.
use super::{Eyes, Job, MenuOf, Probes, Stage, tile};
use crate::{
    automation::{
        deeds::Using,
        probe::Evidence,
        rules::{Around, OWN_KINDS, Thing, leave_button, one_of_each},
        survey::{Verdict, nearest_monster},
    },
    bevy_shell::{automation::Controls, game_ui::actions::ActionControl, owner::ActivePlay},
    play::{BarAction, GroundItem, PlayLink},
};
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::world_interaction::menu::{Action, Menu, Target};
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorPosition, EntityDetail, EntityKind, ItemEntry};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// The part of the map that a player sees around the character.
const VIEW: (i32, i32) = (7, 5);
/// How long the server gets to confirm the attack before the first button is pressed.
const TARGET: Duration = Duration::from_secs(1);

type Begun = Result<(), (Verdict, String)>;

/// The top item of the tile: definition, appearance and count.
fn top(play: &ActivePlay, at: TileCoord) -> Option<(u32, u16, u32)> {
    let item = play.view.scene().item_target_at(at)?;
    let appearance = match item {
        GroundItem::Map { item, .. } => item.appearance_id,
        GroundItem::Entity { reference, .. } => play
            .view
            .visible_entities()
            .iter()
            .find(|row| row.entity == reference)
            .and_then(|row| match row.detail {
                EntityDetail::ObjectWithAppearance { appearance_id, .. } => {
                    Some(appearance_id.get())
                }
                _ => None,
            })
            .unwrap_or_default(),
    };
    Some((item.definition(), appearance, item.quantity()))
}

/// A look at this tile finds a creature or the character and not the item under it.
fn covered(play: &ActivePlay, at: ActorPosition) -> bool {
    at == play.view.own_position()
        || matches!(
            play.view.world_context_target(tile(at)),
            Some(Target::Creature(_))
        )
}

/// What is on the map around the character. A tile with a creature on it is left out.
fn things(play: &ActivePlay) -> Vec<Thing> {
    let own = play.view.own_position();
    let mut things = Vec::new();
    for y in -VIEW.1..=VIEW.1 {
        for x in -VIEW.0..=VIEW.0 {
            let at = ActorPosition {
                x: own.x + x,
                y: own.y + y,
                floor: own.floor,
            };
            if covered(play, at) {
                continue;
            }
            let Some((definition, appearance, _)) = top(play, tile(at)) else {
                continue;
            };
            things.push(Thing {
                at,
                definition,
                appearance,
                usable: play
                    .view
                    .scene()
                    .smart_item_action(appearance)
                    .is_some_and(uses),
            });
        }
    }
    things
}

const fn uses(action: Action) -> bool {
    matches!(action, Action::Open | Action::Use | Action::UseWith)
}

pub(super) fn containers(play: &ActivePlay) -> Vec<(u8, u64)> {
    play.link
        .container_panel()
        .views
        .map(|open| {
            open.views
                .iter()
                .map(|view| (view.view_id, view.container_handle.get()))
                .collect()
        })
        .unwrap_or_default()
}

/// The text of an earlier look may stay on the screen and is no answer to a use.
pub(super) fn drop_look(play: &ActivePlay, said: &mut Vec<String>) {
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(look) = play.link.look_message() {
        let look = words(&look.text);
        said.retain(|line| words(line) != look);
    }
}

/// The thing is on its tile, as it was when the survey looked around.
pub(super) fn there(play: &ActivePlay, thing: &Thing) -> bool {
    top(play, tile(thing.at)).is_some_and(|(definition, appearance, _)| {
        (definition, appearance) == (thing.definition, thing.appearance)
    })
}

/// A creature came onto the thing after the survey looked around.
fn uncovered(play: &ActivePlay, thing: &Thing) -> Begun {
    if covered(play, thing.at) {
        return Err((Verdict::NotTested, "somebody stands on it".into()));
    }
    Ok(())
}

/// Chooses the use of the thing from its menu, as the player does.
pub(super) fn use_thing(play: &ActivePlay, thing: &Thing) -> Begun {
    uncovered(play, thing)?;
    let mut menu = play.view.world_context(tile(thing.at), &play.link);
    if let Some(menu) = &mut menu {
        play.view.one_use_entry(tile(thing.at), menu);
    }
    let action = menu
        .iter()
        .flat_map(|menu| &menu.entries)
        .map(|(_, action)| *action)
        .find(|action| uses(*action));
    let (Some(menu), Some(action)) = (menu, action) else {
        return Err(if thing.usable {
            (Verdict::Broken, "its menu offers no use".into())
        } else {
            (Verdict::NotTested, "it has no use".into())
        });
    };
    if play.view.world_context_choose(&play.link, &menu, action) {
        Ok(())
    } else {
        Err(unsent(play))
    }
}

pub(super) fn look(play: &ActivePlay, thing: &Thing) -> Begun {
    uncovered(play, thing)?;
    let Some(menu) = play.view.world_context(tile(thing.at), &play.link) else {
        return Err((Verdict::NotTested, "the server gave it no identity".into()));
    };
    if play
        .view
        .world_context_choose(&play.link, &menu, Action::Look)
    {
        Ok(())
    } else {
        Err(unsent(play))
    }
}

fn unsent(play: &ActivePlay) -> (Verdict, String) {
    let why = play.link.world_context_feedback().unwrap_or_default();
    (
        Verdict::Broken,
        format!("the client did not send it: {why:?}"),
    )
}

fn own_menu(item: &ItemEntry) -> Menu {
    Menu::new(Target::Item(item.handle), true, false).with_targeting(true)
}

pub(super) fn look_own(play: &ActivePlay, item: &ItemEntry) -> Begun {
    if play
        .view
        .world_context_choose(&play.link, &own_menu(item), Action::Look)
    {
        Ok(())
    } else {
        Err(unsent(play))
    }
}

/// How the player uses an own item, and whether that takes a piece of it. `None` for a thing that
/// is not made to be used and for a container that is open already.
pub(super) fn own_use(play: &ActivePlay, item: &ItemEntry) -> Option<(Action, bool)> {
    let number = PlayLink::definition_appearance(item.item_definition_ref.get());
    match number.and_then(Using::of) {
        Some(Using::Potion) => return Some((Action::UseWith, true)),
        Some(Using::Food) => return Some((Action::Use, true)),
        Some(Using::Torch) => return Some((Action::Use, false)),
        None => {}
    }
    let appearance = match item.appearance_id {
        0 => number?,
        known => known,
    };
    let action = play
        .view
        .scene()
        .smart_item_action(appearance)
        .filter(|action| uses(*action))?;
    let open = containers(play)
        .iter()
        .any(|(_, handle)| *handle == item.handle.get());
    (!open).then_some((action, action == Action::Use))
}

/// A potion is drunk; any other thing that is used on something only asks for the target.
pub(super) fn use_own(play: &ActivePlay, item: &ItemEntry) -> Begun {
    let Some((action, consumed)) = own_use(play, item) else {
        return Err((Verdict::NotTested, "it has no use".into()));
    };
    if !play
        .view
        .world_context_choose(&play.link, &own_menu(item), action)
    {
        return Err(unsent(play));
    }
    if action == Action::UseWith && consumed {
        let own = play.view.own_position();
        if !play.view.use_with_click(tile(own), &play.link) {
            return Err((Verdict::Broken, "no crosshair to aim with".into()));
        }
    }
    Ok(())
}

/// What the finding calls a button of the action bar.
fn caption(slot: usize, action: &BarAction) -> String {
    let what = match action {
        BarAction::Spell { words, .. } => words.clone(),
        BarAction::Use { definition, .. } => format!("item {definition}"),
        other => format!("{other:?}").chars().take(40).collect(),
    };
    format!("{} {what}", slot + 1)
}

impl Probes {
    /// Fills the queue with the next part of the work.
    pub(super) fn plan(
        &mut self,
        now: Instant,
        part: usize,
        play: &ActivePlay,
        controls: &Controls<'_, '_>,
    ) {
        self.part = part;
        self.stage = Stage::Next { at: None };
        match part {
            0 => {
                let own = play.view.own_position();
                self.queue = one_of_each(things(play), own)
                    .into_iter()
                    .map(Job::Look)
                    .collect();
            }
            1 => {
                let mut kinds = BTreeSet::new();
                self.queue = play
                    .link
                    .carried_shortcut_items()
                    .into_iter()
                    .filter(|item| kinds.insert(item.item_definition_ref))
                    .take(OWN_KINDS)
                    .map(Job::LookOwn)
                    .collect();
            }
            2 => {
                let mut slots = controls
                    .sights
                    .slots
                    .iter()
                    .filter(|(entity, ..)| controls.screen.drawn(*entity))
                    .filter_map(|(_, control, _)| match control {
                        ActionControl::Slot(slot) => Some(*slot),
                        _ => None,
                    })
                    .filter(|slot| {
                        play.link
                            .slot_snapshot(*slot)
                            .is_some_and(|shown| shown.action.is_some())
                    })
                    .collect::<Vec<_>>();
                slots.sort_unstable();
                slots.dedup();
                self.queue = slots.into_iter().map(Job::Button).collect();
                self.attack(play);
                self.stage = Stage::Next {
                    at: Some(now + TARGET),
                };
            }
            3 => {
                if let Some(victim) = self.victim.take()
                    && play.link.attack_confirmed(victim)
                {
                    play.link.request_context_combat(victim, true);
                }
                self.queue = MenuOf::ALL.into_iter().map(Job::Menu).collect();
            }
            _ => self.stage = Stage::Done,
        }
    }

    /// Attacks the nearest monster, so that the attack spells have a target.
    fn attack(&mut self, play: &ActivePlay) {
        let own = play.view.own_position();
        if !self.queue.is_empty()
            && let Some(target) = nearest_monster(play.view.visible_entities(), own)
            && let Some((_, false)) = play.view.row_attack_target(target, &play.link)
            && play.link.request_context_combat(target, false)
        {
            self.victim = Some(target);
        }
    }

    /// What the player sees now. `since` is when the action began.
    pub(in super::super) fn evidence(
        &self,
        since: Instant,
        eyes: Eyes<'_, '_, '_>,
        place: Option<ActorPosition>,
    ) -> Evidence {
        let Eyes {
            play,
            screen,
            sights,
        } = eyes;
        let shown = screen.shown();
        let own = play.view.own_position();
        let vitals = play.link.actor_vitals();
        let mut carried = BTreeMap::new();
        for item in play.link.carried_shortcut_items() {
            *carried.entry(item.item_definition_ref.get()).or_insert(0) +=
                u64::from(item.count.get());
        }
        let tiles = std::iter::once(own).chain(place).collect::<Vec<_>>();
        Evidence {
            thing: place.and_then(|at| top(play, tile(at))),
            windows: shown.windows.iter().map(|id| (*id).to_owned()).collect(),
            dialogs: shown.dialogs,
            containers: containers(play),
            carried,
            position: (own.x, own.y, own.floor),
            mana: vitals.map(|vitals| vitals.mana).unwrap_or_default(),
            soul: vitals.map(|vitals| vitals.soul).unwrap_or_default(),
            conditions: play
                .link
                .condition_status_panel()
                .snapshot
                .map(|status| {
                    status
                        .conditions
                        .iter()
                        .map(|row| ((row.icon, row.sub_id), row.remaining_ms))
                        .collect()
                })
                .unwrap_or_default(),
            aiming: play.view.aiming(&play.link),
            effects: play.view.effects_since(since, &tiles),
            said: sights.said(screen),
            heard: [
                play.view
                    .server_messages()
                    .last()
                    .map(|row| row.server_sequence)
                    .unwrap_or_default(),
                play.link
                    .look_message()
                    .map(|look| look.receipt)
                    .unwrap_or_default(),
                self.noticed,
            ],
        }
    }

    /// The client's own texts since the action, as they are before it puts them on the screen.
    pub(in super::super) fn told(
        &self,
        play: &ActivePlay,
        before: &Evidence,
        after: &Evidence,
    ) -> Vec<String> {
        let mut told = Vec::new();
        if before.heard[0] != after.heard[0] {
            use oteryn_session::ServerMessage::{Advance, StatusText, Warning};
            let texts = (play.view.server_messages()).filter_map(|message| match &message.value {
                StatusText(text) | Warning(text) | Advance(text) => Some(text),
                _ => None,
            });
            told.extend(texts.last().cloned());
        }
        if before.heard[1] != after.heard[1] {
            told.extend(play.link.look_message().map(|look| look.text));
        }
        if before.heard[2] != after.heard[2] {
            told.extend(self.news.iter().cloned());
        }
        told
    }

    /// Why the key of this button is not pressed.
    pub(in super::super) fn leave_slot(
        &self,
        slot: usize,
        play: &ActivePlay,
    ) -> Option<&'static str> {
        match play.link.slot_snapshot(slot).and_then(|shown| shown.action) {
            Some(action) => self.leave_action(&action, play),
            None => Some("the button is empty"),
        }
    }

    fn leave_action(&self, action: &BarAction, play: &ActivePlay) -> Option<&'static str> {
        let things = play.link.carried_shortcut_items();
        let players = play
            .view
            .visible_entities()
            .iter()
            .any(|row| row.kind == EntityKind::Player);
        let around = Around {
            carried: &|definition| {
                things
                    .iter()
                    .filter(|item| item.item_definition_ref.get() == definition)
                    .map(|item| u64::from(item.count.get()))
                    .sum()
            },
            rune: &|definition| play.link.is_rune(definition),
            may_attack: self.protected == Some(play.view.own_position())
                || !players
                || self
                    .victim
                    .is_some_and(|victim| play.link.attack_confirmed(victim)),
        };
        leave_button(action, &around)
    }

    /// Presses the button of the action bar. Gives its caption, and why it was not pressed.
    pub(super) fn press(
        &self,
        slot: usize,
        play: &ActivePlay,
        controls: &Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
    ) -> Result<String, (String, &'static str)> {
        let action = play
            .link
            .slot_snapshot(slot)
            .and_then(|shown| shown.action)
            .ok_or_else(|| (format!("{}", slot + 1), "the button is empty now"))?;
        let caption = caption(slot, &action);
        let Some((entity, _, disabled)) =
            controls.sights.slots.iter().find(|(entity, control, _)| {
                **control == ActionControl::Slot(slot) && controls.screen.drawn(*entity)
            })
        else {
            return Err((caption, "the button is not on the screen"));
        };
        if disabled {
            return Err((caption, "the button is disabled"));
        }
        if !controls.guard.allows(entity) {
            return Err((caption, "something covers the button"));
        }
        if let Some(why) = self.leave_action(&action, play) {
            return Err((caption, why));
        }
        commands.trigger(Activate { entity });
        Ok(caption)
    }
}
