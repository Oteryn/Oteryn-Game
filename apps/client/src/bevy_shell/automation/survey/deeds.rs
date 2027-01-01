//! What a player does besides fighting: speaks, casts a spell, uses and moves items, talks to an
//! NPC and buys from it. Every deed asks the server and waits for the state that it sends back.
use crate::{
    automation::{
        deeds::{TALK_RANGE, Using, cheapest, judged, npcs, own_spell, talk_tiles},
        survey::{Finding, Verdict, distance},
    },
    bevy_shell::owner::ActivePlay,
    combat_input::CombatCommand,
    play::PlayLink,
};
use oteryn_client_runtime::world_interaction::Action;
use oteryn_client_ui::{
    chat::{ComposerMode, ConsoleTab, Mode},
    equipment::Slot,
    inventory::movement::DragItem,
    npc_shop::Quote,
    world_interaction::menu::{Menu, Target},
};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, ChatLine, ChatSpeechMode, EntityRef, ItemEntry, ItemMoveDestination,
};
use std::{
    num::NonZeroU32,
    time::{Duration, Instant},
};

/// How long the server gets to answer one deed.
const ANSWER: Duration = Duration::from_secs(6);
/// How long it gets to move a worn item. The client waits ten seconds for such an answer, and an
/// item that comes off late still has to go back on.
const ITEM_ANSWER: Duration = Duration::from_secs(12);
/// How long the character may stand still on its way to an NPC before it tries another tile.
const STUCK: Duration = Duration::from_secs(4);
const TILES_PER_NPC: usize = 4;
const SPEECH: &str = "Live check";
/// Every check of this module, in the order of the deeds.
const CHECKS: [&str; 10] = [
    "chat_say",
    "spell_cast",
    Using::Potion.check(),
    Using::Food.check(),
    Using::Torch.check(),
    "item_take_off",
    "item_put_on",
    "npc_answers",
    "npc_trade_opens",
    "npc_sells",
];

enum Stage {
    Say,
    Cast,
    /// The next of `Using::ALL`.
    Use(usize),
    TakeOff,
    NextNpc,
    /// The chat before the speech, and the player's own chat mode.
    Said(Vec<ChatLine>, ComposerMode),
    Casting {
        name: String,
        mana: u32,
    },
    Using {
        step: usize,
        using: Using,
        before: u32,
    },
    TakingOff {
        slot: Slot,
        item: ItemEntry,
    },
    PuttingOn {
        slot: Slot,
        item: ItemEntry,
    },
    Walking {
        npc: EntityRef,
        tried: usize,
        from: ActorPosition,
    },
    Greeting {
        npc: EntityRef,
        /// What this NPC had said before the greeting.
        heard: Vec<String>,
    },
    Trading {
        npc: EntityRef,
    },
    Buying {
        npc: EntityRef,
        quote: Quote,
        owned: u64,
    },
    Done,
}

pub(super) struct Deeds {
    stage: Stage,
    since: Option<Instant>,
    met: Vec<EntityRef>,
    findings: Vec<Finding>,
    /// The backpack before the worn item went into it.
    pack: Vec<ItemEntry>,
}

impl Default for Deeds {
    fn default() -> Self {
        Self {
            stage: Stage::Say,
            since: None,
            met: Vec::new(),
            findings: Vec::new(),
            pack: Vec::new(),
        }
    }
}

fn worn(play: &ActivePlay, destination: ItemMoveDestination) -> Option<ItemEntry> {
    play.link
        .equipment_slots()
        .into_iter()
        .find(|slot| slot.destination == destination)?
        .item
}

fn backpack(play: &ActivePlay) -> Vec<ItemEntry> {
    play.link
        .inventory_panel()
        .inventory
        .map(|inventory| inventory.entries)
        .unwrap_or_default()
}

/// The item in the main backpack. A move may give it a new handle, but never that of a copy
/// that lay there before.
fn packed(now: &[ItemEntry], before: &[ItemEntry], item: ItemEntry) -> Option<ItemEntry> {
    now.iter()
        .find(|entry| {
            entry.item_definition_ref == item.item_definition_ref
                && !before.iter().any(|old| old.handle == entry.handle)
        })
        .copied()
}

/// Whether `own` said the speech after the chat read `before`. A full chat drops its oldest
/// line for each new one, so the lines are compared and not counted.
fn spoke(before: &[ChatLine], now: &[ChatLine], own: [u8; 16]) -> bool {
    let kept = (0..=before.len().min(now.len()))
        .rev()
        .find(|kept| before[before.len() - kept..] == now[..*kept])
        .unwrap_or(0);
    now[kept..].iter().any(|line| {
        matches!(
            line,
            ChatLine::Local { speaker, mode: ChatSpeechMode::Say, text, .. }
                if speaker.identity == own && text == SPEECH
        )
    })
}

fn move_item(
    play: &ActivePlay,
    item: ItemEntry,
    equipped: bool,
    destination: ItemMoveDestination,
) -> bool {
    let begun = play.link.item_drag_begin(DragItem {
        equipped,
        handle: item.handle,
        count: item.count.get(),
    });
    if begun {
        play.link.drop_stack(Some(destination), true, false);
    }
    begun
}

/// Everything the character carries, each with the Tibia number of the item.
pub(super) fn carried(play: &ActivePlay) -> Vec<(u16, ItemEntry)> {
    play.link
        .carried_shortcut_items()
        .into_iter()
        .filter_map(|item| {
            PlayLink::definition_appearance(item.item_definition_ref.get()).map(|of| (of, item))
        })
        .collect()
}

impl Deeds {
    fn found(&mut self, check: &str, result: Verdict, detail: impl Into<String>) {
        self.findings.push(Finding::new(check, result, detail));
    }

    fn enter(&mut self, now: Instant, stage: Stage) {
        self.stage = stage;
        self.since = Some(now);
    }

    fn position(play: &ActivePlay, npc: EntityRef) -> Option<ActorPosition> {
        let rows = play.view.visible_entities();
        Some(rows.iter().find(|row| row.entity == npc)?.position)
    }

    /// The server had its time to answer the current deed.
    fn late(&self, now: Instant) -> bool {
        let answer = if self.item_off() { ITEM_ANSWER } else { ANSWER };
        self.since
            .is_some_and(|since| now.duration_since(since) >= answer)
    }

    /// Goes on with the current deed; `true` when all of them are over.
    pub fn advance(&mut self, now: Instant, play: &ActivePlay) -> bool {
        let late = self.late(now);
        match &self.stage {
            Stage::Say => {
                // A player who has the chat switched off turns it on first.
                let mode = play.link.chat_panel().console.mode;
                play.link.chat_set_mode(ComposerMode::On);
                play.link.chat_console_tab(ConsoleTab::All);
                play.link.open_chat();
                let before = play.link.chat_panel().lines;
                play.link.chat_text(SPEECH.into());
                play.link.chat_request(Mode::Say, "");
                self.enter(now, Stage::Said(before, mode));
            }
            Stage::Said(before, mode) => {
                let mode = *mode;
                let chat = play.link.chat_panel();
                let own = play.view.scene().own_identity();
                if own.is_some_and(|own| spoke(before, &chat.lines, own)) {
                    self.found("chat_say", Verdict::Works, "the own line came back");
                    play.link.chat_set_mode(mode);
                    self.stage = Stage::Cast;
                } else if late {
                    let why = chat.feedback.unwrap_or_else(|| "no line came back".into());
                    self.found("chat_say", Verdict::Broken, why);
                    play.link.chat_set_mode(mode);
                    self.stage = Stage::Cast;
                }
            }
            Stage::Cast => self.cast(now, play),
            Stage::Casting { name, mana } => {
                let left = play.link.actor_vitals().map(|vitals| vitals.mana);
                let detail = format!(
                    "{name}: mana {mana} -> {left:?}; {}",
                    play.view.combat_answer()
                );
                if left.is_some_and(|left| left < *mana) {
                    self.found("spell_cast", Verdict::Works, detail);
                    self.stage = Stage::Use(0);
                } else if late {
                    self.found("spell_cast", judged(play.view.combat_answer()), detail);
                    self.stage = Stage::Use(0);
                }
            }
            &Stage::Use(step) => self.use_item(now, play, step),
            &Stage::Using {
                step,
                using,
                before,
            } => {
                let after = using.amount(&carried(play));
                let worked = using.worked(before, after);
                if worked || late {
                    let said = play.link.world_context_feedback().unwrap_or_default();
                    self.found(
                        using.check(),
                        if worked {
                            Verdict::Works
                        } else {
                            judged(&said)
                        },
                        format!("{before} -> {after}; {said}"),
                    );
                    self.stage = Stage::Use(step + 1);
                }
            }
            Stage::TakeOff => self.take_off(now, play),
            &Stage::TakingOff { slot, item } => {
                if worn(play, slot.destination).is_none()
                    && let Some(entry) = packed(&backpack(play), &self.pack, item)
                {
                    self.found("item_take_off", Verdict::Works, slot.label);
                    if move_item(play, entry, false, slot.destination) {
                        self.enter(now, Stage::PuttingOn { slot, item });
                    } else {
                        self.found("item_put_on", Verdict::Broken, "the client did not move it");
                        self.stage = Stage::NextNpc;
                    }
                } else if late {
                    let why = play.link.item_movement_status();
                    self.found(
                        "item_take_off",
                        // An empty slot says that the item went somewhere else.
                        if worn(play, slot.destination).is_some() {
                            judged(why)
                        } else {
                            Verdict::Broken
                        },
                        format!("{}: {why}", slot.label),
                    );
                    self.stage = Stage::NextNpc;
                }
            }
            &Stage::PuttingOn { slot, item } => {
                let back = worn(play, slot.destination)
                    .is_some_and(|worn| worn.item_definition_ref == item.item_definition_ref);
                if back || late {
                    let why = play.link.item_movement_status();
                    self.found(
                        "item_put_on",
                        if back {
                            Verdict::Works
                        } else {
                            Verdict::Broken
                        },
                        format!("{}: {why}", slot.label),
                    );
                    self.stage = Stage::NextNpc;
                }
            }
            Stage::NextNpc => self.next_npc(now, play),
            &Stage::Walking { npc, tried, from } => self.walk(now, play, npc, tried, from),
            Stage::Greeting { npc, heard } => {
                let npc = *npc;
                let panel = play.link.npc_dialogue_panel();
                if panel.target == Some(npc)
                    && panel.open
                    && !panel.lines.is_empty()
                    && panel.lines != *heard
                {
                    if !self.has("npc_answers") {
                        self.found("npc_answers", Verdict::Works, panel.lines.join(" "));
                    }
                    play.link.talk_to_npc(npc, "trade");
                    self.enter(now, Stage::Trading { npc });
                } else if late {
                    let why = panel.feedback.unwrap_or_else(|| "no answer".into());
                    if !self.has("npc_answers") {
                        self.found("npc_answers", judged(&why), why);
                    }
                    self.stage = Stage::NextNpc;
                }
            }
            &Stage::Trading { npc } => {
                let shop = play.link.npc_shop_panel().live;
                let theirs = shop.window.open.is_some_and(|(of, _)| of == npc);
                if theirs && play.link.npc_shop_is_open() {
                    let quotes = shop.quotes();
                    self.found(
                        "npc_trade_opens",
                        Verdict::Works,
                        format!("{} offers", quotes.len()),
                    );
                    let Some(quote) = cheapest(&quotes) else {
                        self.found("npc_sells", Verdict::NotTested, "the NPC only buys");
                        self.leave(play, npc);
                        return false;
                    };
                    let owned = shop.owned(quote.item);
                    play.link.npc_trade_request(quote, 1);
                    self.enter(now, Stage::Buying { npc, quote, owned });
                } else if late {
                    // Most NPCs have no shop, so the next one is asked.
                    play.link.talk_to_npc(npc, "bye");
                    self.stage = Stage::NextNpc;
                }
            }
            &Stage::Buying { npc, quote, owned } => {
                let shop = play.link.npc_shop_panel();
                let has = shop.live.owned(quote.item);
                if has > owned || late {
                    let poor = shop.live.balances.is_some_and(|gold| {
                        gold.bank_gold.saturating_add(gold.carried_gold) < u64::from(quote.price)
                    });
                    let result = match (has > owned, poor) {
                        (true, _) => Verdict::Works,
                        (false, true) => Verdict::NotTested,
                        (false, false) => judged(&shop.live.feedback),
                    };
                    let detail = format!(
                        "item {} for {} gold: {owned} -> {has}; {}",
                        quote.item, quote.price, shop.live.feedback
                    );
                    self.found("npc_sells", result, detail);
                    self.leave(play, npc);
                }
            }
            Stage::Done => {}
        }
        matches!(self.stage, Stage::Done)
    }

    fn has(&self, check: &str) -> bool {
        self.findings.iter().any(|row| row.check == check)
    }

    fn cast(&mut self, now: Instant, play: &ActivePlay) {
        self.stage = Stage::Use(0);
        let Some(mana) = play.link.actor_vitals().map(|vitals| vitals.mana) else {
            self.found("spell_cast", Verdict::Broken, "the server sent no mana");
            return;
        };
        let panel = play.link.spell_catalog_panel();
        let entries = panel.catalog.entries();
        if let Some(spell) = own_spell(entries, mana)
            && let Some(index) = NonZeroU32::new(spell.cast_index)
        {
            play.link.request_combat(CombatCommand::Cast(index));
            let name = spell.name.clone();
            self.enter(now, Stage::Casting { name, mana });
        } else {
            let ready = entries
                .iter()
                .filter(|spell| spell.available)
                .map(|spell| spell.words.as_str())
                .collect::<Vec<_>>();
            let detail = format!(
                "no light or healing in {} spells, mana {mana}; ready: {ready:?}",
                entries.len()
            );
            self.found("spell_cast", Verdict::NotTested, detail);
        }
    }

    /// Uses an item from its menu, as the player does; a potion is then aimed at the character.
    fn use_item(&mut self, now: Instant, play: &ActivePlay, step: usize) {
        let Some(&using) = Using::ALL.get(step) else {
            self.stage = Stage::TakeOff;
            return;
        };
        self.stage = Stage::Use(step + 1);
        let things = carried(play);
        let Some(item) = using.pick(&things) else {
            self.found(using.check(), Verdict::NotTested, "the character has none");
            return;
        };
        let menu = Menu::new(Target::Item(item.handle), true, false).with_targeting(true);
        let action = if using == Using::Potion {
            Action::UseWith
        } else {
            Action::Use
        };
        let mut sent = play.view.world_context_choose(&play.link, &menu, action);
        if sent && using == Using::Potion {
            let own = play.view.own_position();
            sent = play
                .view
                .use_with_click(TileCoord::new(own.x, own.y), &play.link);
        }
        if sent {
            let before = using.amount(&things);
            self.enter(
                now,
                Stage::Using {
                    step,
                    using,
                    before,
                },
            );
        } else {
            self.found(using.check(), Verdict::Broken, "the client did not use it");
        }
    }

    fn take_off(&mut self, now: Instant, play: &ActivePlay) {
        self.stage = Stage::NextNpc;
        let slot = play.link.equipment_slots().into_iter().find(|slot| {
            slot.available
                && slot.item.is_some()
                && matches!(slot.destination, ItemMoveDestination::Equipment(_))
        });
        let Some((slot, item)) = slot.and_then(|slot| Some((slot, slot.item?))) else {
            self.found(
                "item_take_off",
                Verdict::NotTested,
                "the character wears nothing",
            );
            return;
        };
        self.pack = backpack(play);
        if move_item(play, item, true, ItemMoveDestination::MainBackpack) {
            self.enter(now, Stage::TakingOff { slot, item });
        } else {
            self.found(
                "item_take_off",
                Verdict::Broken,
                "the client did not move it",
            );
        }
    }

    fn next_npc(&mut self, now: Instant, play: &ActivePlay) {
        let own = play.view.own_position();
        let next = npcs(play.view.visible_entities(), own)
            .into_iter()
            .find(|npc| !self.met.contains(npc));
        let Some(npc) = next else {
            self.stage = Stage::Done;
            return;
        };
        self.met.push(npc);
        self.enter(
            now,
            Stage::Walking {
                npc,
                tried: 0,
                from: own,
            },
        );
    }

    fn walk(
        &mut self,
        now: Instant,
        play: &ActivePlay,
        npc: EntityRef,
        tried: usize,
        from: ActorPosition,
    ) {
        let own = play.view.own_position();
        let Some(position) = Self::position(play, npc).filter(|at| at.floor == own.floor) else {
            self.stage = Stage::NextNpc;
            return;
        };
        if distance(position, own) <= TALK_RANGE {
            let panel = play.link.npc_dialogue_panel();
            let heard = (panel.target == Some(npc)).then_some(panel.lines);
            if play.view.greet_npc(&play.link, npc) {
                let heard = heard.unwrap_or_default();
                self.enter(now, Stage::Greeting { npc, heard });
            } else if self
                .since
                .is_none_or(|since| now.duration_since(since) >= ANSWER)
            {
                // The farewell to the last NPC may still wait for its answer until then.
                if !self.has("npc_answers") {
                    let why = "the client did not send the greeting";
                    self.found("npc_answers", Verdict::Broken, why);
                }
                self.stage = Stage::NextNpc;
            }
            return;
        }
        let moving = own != from;
        let stuck = self
            .since
            .is_none_or(|since| now.duration_since(since) >= STUCK);
        if tried > 0 && moving {
            self.enter(
                now,
                Stage::Walking {
                    npc,
                    tried,
                    from: own,
                },
            );
        } else if tried == 0 || stuck {
            // Neighbouring tiles tend to be blocked together, so the next try is farther along.
            let tiles = talk_tiles(position, own);
            match tiles.get(tried * 3).filter(|_| tried < TILES_PER_NPC) {
                Some(&tile) => {
                    play.link.request_target_walk(tile);
                    self.enter(
                        now,
                        Stage::Walking {
                            npc,
                            tried: tried + 1,
                            from: own,
                        },
                    );
                }
                None => self.stage = Stage::NextNpc,
            }
        }
    }

    fn leave(&mut self, play: &ActivePlay, npc: EntityRef) {
        play.link.npc_shop_close();
        play.link.talk_to_npc(npc, "bye");
        play.link.npc_dialogue_close();
        self.stage = Stage::Done;
    }

    /// Something of the player's is changed and not put back yet: a worn item or the chat mode.
    pub fn restoring(&self) -> bool {
        self.item_off() || matches!(self.stage, Stage::Said(..))
    }

    /// A worn item was taken off and is not confirmed back on.
    fn item_off(&self) -> bool {
        matches!(
            self.stage,
            Stage::TakingOff { .. } | Stage::PuttingOn { .. }
        )
    }

    /// Every check with its result; one that the run never reached is `not_tested`.
    pub fn finish(mut self) -> Vec<Finding> {
        if self.item_off() {
            self.found("item_put_on", Verdict::Broken, "the item was not put back");
        }
        for check in CHECKS {
            if !self.has(check) {
                let detail = format!("not reached; {} NPCs approached", self.met.len());
                self.found(check, Verdict::NotTested, detail);
            }
        }
        self.findings
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_session::ChatSpeaker;

    #[test]
    fn a_survey_cut_off_with_an_item_off_is_broken() -> Result<(), Box<dyn std::error::Error>> {
        let item = ItemEntry {
            appearance_id: 0,
            handle: 7_u64.try_into()?,
            item_definition_ref: 42.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        };
        let slot = Slot {
            label: "Head",
            destination: ItemMoveDestination::MainBackpack,
            item: Some(item),
            available: true,
        };
        let put_on = |stage| {
            let deeds = Deeds {
                stage,
                ..Deeds::default()
            };
            let restoring = deeds.restoring();
            let row = deeds
                .finish()
                .into_iter()
                .find(|row| row.check == "item_put_on");
            (restoring, row.map(|row| row.result))
        };
        let broken = (true, Some(Verdict::Broken));
        assert_eq!(put_on(Stage::TakingOff { slot, item }), broken);
        assert_eq!(put_on(Stage::PuttingOn { slot, item }), broken);
        let untouched = Some(Verdict::NotTested);
        assert_eq!(put_on(Stage::NextNpc), (false, untouched));
        let speaking = Stage::Said(Vec::new(), ComposerMode::Off);
        assert_eq!(put_on(speaking), (true, untouched));
        Ok(())
    }

    fn item(handle: u64) -> Result<ItemEntry, Box<dyn std::error::Error>> {
        Ok(ItemEntry {
            appearance_id: 100,
            handle: handle.try_into()?,
            item_definition_ref: 7_u32.try_into()?,
            count: NonZeroU32::MIN,
            sub_type: 0,
        })
    }

    #[test]
    fn only_a_new_line_of_the_character_itself_shows_that_it_spoke()
    -> Result<(), Box<dyn std::error::Error>> {
        const OWN: [u8; 16] = [1; 16];
        let line = |identity, mode, text: &str| -> Result<_, Box<dyn std::error::Error>> {
            Ok(ChatLine::Local {
                speaker: ChatSpeaker {
                    identity,
                    generation: 1_u64.try_into()?,
                },
                speaker_name: "Someone".into(),
                mode,
                text: text.into(),
                position: ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            })
        };
        let said = line(OWN, ChatSpeechMode::Say, SPEECH)?;
        let before = [said.clone(), line([2; 16], ChatSpeechMode::Say, "hi")?];
        let after = |new: ChatLine| [before[0].clone(), before[1].clone(), new];
        assert!(!spoke(&before, &before, OWN));
        assert!(spoke(&before, &after(said.clone()), OWN));
        for (identity, mode) in [
            ([2; 16], ChatSpeechMode::Say),
            (OWN, ChatSpeechMode::Whisper),
            (OWN, ChatSpeechMode::Yell),
        ] {
            assert!(!spoke(&before, &after(line(identity, mode, SPEECH)?), OWN));
        }
        // A full chat drops its first line for the new one: the count stays.
        assert!(spoke(&before, &[before[1].clone(), said], OWN));
        Ok(())
    }

    #[test]
    fn an_item_that_comes_off_late_is_still_put_back() -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let item = item(7)?;
        let slot = Slot {
            label: "Head",
            destination: ItemMoveDestination::MainBackpack,
            item: Some(item),
            available: true,
        };
        let late = |stage, seconds| {
            let deeds = Deeds {
                stage,
                since: Some(start),
                ..Deeds::default()
            };
            deeds.late(start + Duration::from_secs(seconds))
        };
        // The client itself gives an answer up after ten seconds.
        for seconds in [7, 10] {
            assert!(!late(Stage::TakingOff { slot, item }, seconds));
            assert!(!late(Stage::PuttingOn { slot, item }, seconds));
        }
        assert!(late(Stage::TakingOff { slot, item }, 12));
        assert!(late(Stage::Said(Vec::new(), ComposerMode::Off), 7));
        Ok(())
    }

    #[test]
    fn the_item_taken_off_is_put_on_again_and_not_a_copy() -> Result<(), Box<dyn std::error::Error>>
    {
        let (copy, worn) = (item(1)?, item(2)?);
        assert_eq!(packed(&[copy, worn], &[copy], worn), Some(worn));
        assert_eq!(packed(&[copy], &[copy], worn), None);
        Ok(())
    }
}
