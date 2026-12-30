//! One setting: every player plays from memory while the saver writes, and then the figures.
use super::seed::{
    self, CONTENT, Channel, Content, MAP, PLACE, Player, RULESET, SIMULATION, World,
};
use super::{Outcome, text};
use oteryn_foundation::CancellationToken;
use oteryn_game_server::domain::progression::ProgressionRevisionContext;
use oteryn_game_server::domain::progression::{FiniteProgressionPolicy, LevelThreshold};
use oteryn_game_server::durability::channel_batch::{
    DurableChannelStore, GroupLimits, KillFacts, KillMember, PositionValue,
};
use oteryn_game_server::durability::character_authority::ReconciledCharacterAuthority;
use oteryn_game_server::durability::character_last_position::{
    LastPositionCell, LastPositionRecord, LastVitals,
};
use oteryn_game_server::durability::character_progression::ExperienceRewardOccurrence;
use oteryn_game_server::durability::character_revision_sequencer::CharacterRevisionSequencer;
use oteryn_game_server::durability::hunting_xp::HuntingXpModifiers;
use oteryn_game_server::durability::item_decay_retire::CorpseDecayFence;
use oteryn_game_server::durability::item_loop_move::queued::{
    CarriedMove, MoveIds, plan_carried_move, plan_dropped_pickup,
};
use oteryn_game_server::durability::item_loop_move::{
    LoopDestination, LoopGround, LoopMoveRequest,
};
use oteryn_game_server::durability::item_mint::queued::{PlannedKillCorpse, UnsavedRoots};
use oteryn_game_server::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, CorpseContainerPlacement, CorpseLootMintRequest,
    ItemMintCause, ItemMintError, ItemMintRequest, TypedDefinitionRef,
};
use oteryn_game_server::durability::item_queue::QueuedItem;
use oteryn_game_server::durability::item_transfer::queued::{
    CorpseLoot, LastingCapacity, LootFacts, LootIds, carried_limit, plan_corpse_loot,
};
use oteryn_game_server::durability::item_use::queued::QueuedUse;
use oteryn_game_server::durability::item_use::{
    ItemUseFlaskPlan, ItemUseInventory, ItemUseKind, ItemUseRequest,
};
use oteryn_game_server::durability::item_weight_lookup::TEST_WEIGHTS;
use oteryn_game_server::durability::spell_owner_commit::{SpellLane, SpellLanePermit};
use oteryn_game_server::durability::{DurabilityRoot, WriteCounts, WriteSettings};
use oteryn_game_server::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_dispatch::gameplay_transport::channel_journal::{
    ChannelJournal, ChannelOwner, Figures, NotRecorded, RunEnd, SaveReport, Timing,
};
use oteryn_simulation_determinism::{ExactI64, RoundingMode};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// The hunter kills one monster with a corpse in this time. Forty corpses are the most that one
/// Channel makes from memory, so more would only fill it earlier.
const HUNT: Duration = Duration::from_millis(1_500);

#[derive(Clone, Copy)]
pub struct Setting {
    pub connections: u32,
    pub group: usize,
    pub time: Duration,
    /// Actions of one player in a second.
    pub rate: u32,
}

// ---- the table ----

pub struct Header;
pub const HEADER: Header = Header;

/// One line of the table: every cell to the right, in the width of its column.
fn line(f: &mut fmt::Formatter<'_>, cells: [&str; 17]) -> fmt::Result {
    const WIDTHS: [usize; 17] = [2, 3, 5, 7, 7, 6, 13, 13, 6, 10, 13, 9, 6, 5, 5, 6, 6];
    for (cell, width) in cells.iter().zip(WIDTHS) {
        write!(f, "{cell:>width$} ")?;
    }
    Ok(())
}

impl fmt::Display for Header {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        line(
            f,
            [
                "Ch",
                "W",
                "group",
                "rec/s",
                "saved/s",
                "items",
                "lag 50/99 ms",
                "tx 50/99 ms",
                "old s",
                "used/id/qu",
                "wait 50/99 ms",
                "commits/s",
                "locks",
                "dead",
                "40001",
                "not",
                "bodies",
            ],
        )
    }
}

pub struct Row {
    pub channel: u32,
    setting: Setting,
    figures: Figures,
    /// How long the figures were counted.
    time: Duration,
    writes: Writes,
    refused: u64,
    bodies: u64,
}

/// The write connections of the process in one setting.
struct Writes {
    used: u64,
    idle: u64,
    queue: u64,
    counts: WriteCounts,
}

impl fmt::Display for Row {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let millis = self.time.as_millis().max(1);
        let rate = |count: u64| (u128::from(count) * 1_000 / millis).to_string();
        let both = |spread: &oteryn_game_server::durability::Spread| {
            let millis = |percent| spread.percentile(percent).as_secs_f64() * 1_000.0;
            format!("{:.1}/{:.1}", millis(50), millis(99))
        };
        let (figures, writes) = (&self.figures, &self.writes);
        let tenths = figures.mean_group_tenths();
        line(
            f,
            [
                &self.channel.to_string(),
                &self.setting.connections.to_string(),
                &self.setting.group.to_string(),
                &rate(figures.produced),
                &rate(figures.saved),
                &format!("{}.{}", tenths / 10, tenths % 10),
                &both(&figures.lag),
                &both(&figures.transaction),
                &format!("{:.1}", figures.oldest.as_secs_f64()),
                &format!("{}/{}/{}", writes.used, writes.idle, writes.queue),
                &both(&writes.counts.wait),
                &rate(writes.counts.commits),
                &writes.counts.lock_waits.to_string(),
                &writes.counts.deadlocks.to_string(),
                &writes.counts.serialization_failures.to_string(),
                &self.refused.to_string(),
                &self.bodies.to_string(),
            ],
        )
    }
}

// ---- the owner of the Channel ----

/// Levels 1 to 10, as the seed of the Characters names them.
fn rules() -> Outcome<FiniteProgressionPolicy<String, 10>> {
    const GLOBAL: [i64; 11] = [0, 100, 200, 400, 800, 1500, 2600, 4200, 6400, 9300, 13000];
    let mut thresholds = [LevelThreshold {
        level: 1,
        minimum_experience: ExactI64::new(0),
    }; 10];
    for ((threshold, level), least) in thresholds.iter_mut().zip(1..).zip(GLOBAL) {
        *threshold = LevelThreshold {
            level,
            minimum_experience: ExactI64::new(least),
        };
    }
    Ok(FiniteProgressionPolicy {
        context: ProgressionRevisionContext {
            profile: "profile-1".into(),
            ruleset: RULESET.into(),
            content: CONTENT.into(),
            simulation: "simulation-1".into(),
            evidence: "evidence-1".into(),
            declaration: "declaration-1".into(),
        },
        policy_revision: "policy-1".into(),
        reward_revision: "reward-1".into(),
        death_policy_revision: "death-1".into(),
        declared_difference_revision: "declaration-1".into(),
        thresholds,
        terminal_exclusive_experience: ExactI64::new(GLOBAL[10]),
        death_loss_numerator: 1,
        death_loss_denominator: 1,
        death_loss_rounding: RoundingMode::Floor,
    })
}

/// Every player stands somewhere else at each save, so each save has all of them.
struct Owner<'a> {
    channel: &'a Channel,
    /// The first thing that must not happen.
    fault: RefCell<Option<String>>,
}

impl Owner<'_> {
    fn walk(&self, journal: &ChannelJournal) -> Outcome {
        let written = self.channel.written.get() + 1;
        self.channel.written.set(written);
        for (x, player) in (0..).zip(&self.channel.players) {
            let position = PositionValue {
                write_sequence: written,
                record: LastPositionRecord {
                    world_id: seed::world_id()?,
                    cell: LastPositionCell {
                        x,
                        y: i32::try_from(written % 2_000).map_err(text)?,
                        floor: 7,
                    },
                    coordinate_frame_digest: [1; 32],
                    map_revision_digest: [2; 32],
                    server_artifact_digest: [3; 32],
                    vitals: LastVitals::new(90, 5),
                    rest: Some([1, 2, 3, 4]),
                },
            };
            // While the Channel is held nobody walks.
            let _ = journal.record_position(player.session, position);
        }
        Ok(())
    }

    fn fail(&self, fault: String) {
        self.fault.borrow_mut().get_or_insert(fault);
    }
}

impl ChannelOwner for Owner<'_> {
    async fn collect(&self, journal: &ChannelJournal) {
        if let Err(error) = self.walk(journal) {
            self.fail(error);
        }
    }

    fn report(&self, report: SaveReport) {
        match report {
            SaveReport::Dropped { kinds, reason, .. } => {
                self.fail(format!("a save was dropped ({kinds}): {reason:?}"));
            }
            SaveReport::LostRight { site } => {
                self.fail(format!("the Channel lost its right: {site}"));
            }
            _ => {}
        }
    }
}

// ---- the play ----

struct Play<'a, 'f, 's> {
    root: &'a DurabilityRoot,
    authority: &'a ReconciledCharacterAuthority<'f, 's>,
    channel: &'a Channel,
    journal: &'a ChannelJournal,
    lane: SpellLane,
    refused: Cell<u64>,
    bodies: Cell<u64>,
}

fn new_id() -> Outcome<[u8; 16]> {
    seed::new_id().ok_or_else(|| "no id is left".into())
}

fn move_ids() -> Outcome<MoveIds> {
    Ok(MoveIds {
        transaction: new_id()?,
        event: new_id()?,
        fresh: new_id()?,
    })
}

/// The cell on which player number `index` drops its stone.
fn own_cell(index: usize) -> Outcome<Vec<u8>> {
    let x = u32::try_from(index).map_err(text)?;
    Ok(seed::cell(1_000 + x, 6, 7))
}

impl Play<'_, '_, '_> {
    /// The brake, a full list and a held Channel are what the figures are about. The end of a
    /// session is not.
    fn recorded(&self, answer: Result<(), NotRecorded>) -> Outcome {
        if !Self::accepted(answer)? {
            self.refuse();
        }
        Ok(())
    }

    fn accepted(answer: Result<(), NotRecorded>) -> Outcome<bool> {
        match answer {
            Ok(()) => Ok(true),
            Err(end @ (NotRecorded::Off | NotRecorded::Ended | NotRecorded::Closed)) => {
                Err(format!("the list takes nothing more: {end:?}"))
            }
            Err(_) => Ok(false),
        }
    }

    fn refuse(&self) {
        self.refused.set(self.refused.get() + 1);
    }

    fn carried(&self, player: &Player) -> Outcome<(Arc<ItemUseInventory>, u64)> {
        self.journal
            .carried_with_limit(player.session)
            .ok_or_else(|| "memory does not know what a player carries".into())
    }

    /// What every player carries and may carry, as after a login.
    async fn load(&self) -> Outcome {
        for player in &self.channel.players {
            let read = self
                .journal
                .begin_carried_read(player.session)
                .ok_or("something is unsaved before play")?;
            let node = &self.channel.node;
            let stored = self
                .root
                .read_item_use_inventory(self.authority, node, player.fence)
                .await
                .map_err(text)?;
            let capacity = self
                .root
                .read_inventory_capacity(
                    self.authority,
                    node,
                    player.fence,
                    None,
                    &LastingCapacity(&TEST_WEIGHTS),
                )
                .await
                .map_err(text)?
                .ok_or("a player has no capacity")?;
            let limit = carried_limit(&stored, capacity, &TEST_WEIGHTS)
                .ok_or("a player carries more than the list knows")?;
            if !self
                .journal
                .keep_carried_up_to(read, Arc::new(stored), Some(limit))
            {
                return Err("what a player carries changed while it was read".into());
            }
        }
        Ok(())
    }

    /// Everybody acts `rate` times in a second, evenly spread, whatever the saver does.
    async fn act(&self, setting: Setting, until: Instant) -> Outcome<Writes> {
        let start = Instant::now();
        let before = self.root.write_figures().counts;
        let (mut used, mut queue) = (0, 0);
        let players = self.channel.players.len();
        let in_a_second = u128::try_from(players).map_err(text)? * u128::from(setting.rate);
        let mut done = 0_u128;
        let mut look = start;
        while Instant::now() < until {
            let due = start.elapsed().as_micros() * in_a_second / 1_000_000;
            // A few at a time, so that the saver on this task has its turn.
            for _ in 0..(due - done).min(64) {
                let index = usize::try_from(done).map_err(text)? % players;
                self.step(index)?;
                done += 1;
            }
            if look <= Instant::now() {
                let now = self.root.write_figures();
                used = now.in_use.max(used);
                queue = now.waiting.max(queue);
                look += Duration::from_millis(100);
            }
            if done == due {
                tokio::time::sleep(Duration::from_millis(10)).await;
            } else {
                tokio::task::yield_now().await;
            }
        }
        let now = self.root.write_figures();
        Ok(Writes {
            used,
            idle: now.idle,
            queue,
            counts: now.counts.since(&before),
        })
    }

    /// The next action of one player. Eight of them are one round.
    fn step(&self, index: usize) -> Outcome {
        let player = &self.channel.players[index];
        let step = player.step.get();
        player.step.set((step + 1) % 8);
        match step {
            0 | 4 => self.move_stone(player),
            1 | 6 => self.use_rune(player),
            3 => self.drop_and_pick_up(player, own_cell(index)?),
            _ => self.kill(player),
        }
    }

    /// The first stone goes into the bag, or out of it.
    fn move_stone(&self, player: &Player) -> Outcome {
        let (from, _) = self.carried(player)?;
        let [stone, _] = player.stones;
        let in_the_bag = from
            .nested
            .iter()
            .any(|(_, entry)| entry.item.item_instance_id == stone);
        let request = LoopMoveRequest {
            item: stone,
            count: None,
            pickup_cell: None,
            destination: if in_the_bag {
                LoopDestination::MainBackpack
            } else {
                LoopDestination::Container(player.bag)
            },
        };
        let moved = plan_carried_move(&from, &Content, |_| true, (&request, None), move_ids()?);
        self.moved(player, &from, moved)
    }

    fn drop_and_pick_up(&self, player: &Player, cell: Vec<u8>) -> Outcome {
        let [_, stone] = player.stones;
        let (from, _) = self.carried(player)?;
        if from.holds(stone) {
            let request = LoopMoveRequest {
                item: stone,
                count: None,
                pickup_cell: None,
                destination: LoopDestination::Ground(LoopGround {
                    spatial_position: cell.clone(),
                    map_revision: MAP.into(),
                    content_revision: CONTENT.into(),
                    placement_context: PLACE.to_vec(),
                }),
            };
            let moved = plan_carried_move(&from, &Content, |_| true, (&request, None), move_ids()?);
            self.moved(player, &from, moved)?;
        }
        let lying = self
            .journal
            .unsaved_drops()
            .into_iter()
            .find(|lying| lying.item.item_instance_id == stone);
        let Some(lying) = lying else {
            // Its drop was refused, or it is saved already and stays on the Ground.
            self.refuse();
            return Ok(());
        };
        let (from, limit) = self.carried(player)?;
        let request = LoopMoveRequest {
            item: stone,
            count: None,
            pickup_cell: Some(cell),
            destination: LoopDestination::MainBackpack,
        };
        let moved = plan_dropped_pickup(
            (&from, limit),
            &lying,
            &Content,
            |_| true,
            (&request, None),
            move_ids()?,
        );
        self.moved(player, &from, moved)
    }

    fn moved(&self, player: &Player, from: &Arc<ItemUseInventory>, moved: CarriedMove) -> Outcome {
        let CarriedMove::Planned(planned) = moved else {
            self.refuse();
            return Ok(());
        };
        let (entry, after) = planned.into_queued(
            &player.fence,
            player.command()?,
            Arc::new(Content),
            &self.lane,
        );
        self.recorded(self.journal.record_item(entry, from, after))
    }

    fn use_rune(&self, player: &Player) -> Outcome {
        let (from, _) = self.carried(player)?;
        let entries = from.backpack.iter().flat_map(|backpack| &backpack.entries);
        let Some(rune) = entries
            .map(|entry| &entry.item)
            .find(|item| item.item_instance_id == player.rune)
        else {
            self.refuse();
            return Ok(());
        };
        let transaction_id = new_id()?;
        let request = ItemUseRequest {
            kind: ItemUseKind::RuneCharge,
            command_id: player.command()?.command_id().get(),
            content_revision: from.content_revision.clone(),
            ruleset_revision: from.ruleset_revision.clone(),
            sim_revision: SIMULATION.into(),
            transaction_id,
            event_id: new_id()?,
            occurred_at_unix_ms: 1_800_000_000_000,
            server_build_id: "channel-save-load".into(),
            source_item_instance_id: player.rune,
            source_definition: rune.definition.clone(),
            source_quantity_before: rune.quantity,
            flask: ItemUseFlaskPlan::None,
        };
        let queued = QueuedUse::new(request, false, false).ok_or("no use from memory")?;
        let after = queued.after(&from).ok_or("the rune is not as planned")?;
        let touches = queued.touches();
        let entry = QueuedItem::new(transaction_id, &player.fence, touches, Arc::new(queued));
        self.recorded(self.journal.record_item(entry, &from, after))
    }

    /// An ordinary kill with one point of experience.
    fn kill(&self, player: &Player) -> Outcome {
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = self.channel.scope
        else {
            return Err("the load plays on a Channel".into());
        };
        let mut death_key = world_id.as_bytes().to_vec();
        death_key.extend_from_slice(channel_id.as_bytes());
        death_key.extend_from_slice(&1_u64.to_be_bytes());
        death_key.extend_from_slice(&7_u32.to_be_bytes());
        death_key.extend_from_slice(&u64::from(seed::new_actor()).to_be_bytes());
        let (character, experience) = (player.session.character, player.experience.get());
        let occurrence = ExperienceRewardOccurrence::from_bytes(new_id()?).map_err(text)?;
        let facts = KillFacts {
            death_key,
            principal: character,
            creature: "rat".into(),
            base_xp: 1,
            death_at_us: 1_700_000_000_123_456,
            shared: false,
            party: None,
            members: vec![KillMember {
                session: player.session,
                raw_share: 1,
                shared: false,
                party: None,
                modifiers: HuntingXpModifiers {
                    prey_slot: None,
                    prey_epoch: None,
                    prey_grade: None,
                    prey_percent: 100,
                    xp_boost_percent: 0,
                    stamina_minutes: 2_520,
                    level: experience.level,
                },
                reward: Some((occurrence, 1)),
            }],
            bestiary: None,
        };
        let steps = self
            .journal
            .record_kill(facts, &[(character, experience)], None);
        self.recorded(steps.map(|steps| {
            for step in steps {
                player.experience.set(step.after);
            }
        }))
    }

    /// One after the other kills a monster that leaves a corpse, and takes what is in it.
    async fn hunt(&self, until: Instant) -> Outcome {
        for player in self.channel.players.iter().cycle() {
            tokio::time::sleep_until(until.min(Instant::now() + HUNT)).await;
            if Instant::now() >= until {
                break;
            }
            if let Some((corpse, item)) = self.leave_corpse(player).await? {
                self.bodies.set(self.bodies.get() + 1);
                self.loot(player, corpse, item)?;
            } else {
                self.refuse();
            }
        }
        Ok(())
    }

    /// The corpse with one stone in it. `None` when the Channel has no room or no time for it.
    async fn leave_corpse(&self, player: &Player) -> Outcome<Option<([u8; 16], [u8; 16])>> {
        let actor = seed::new_actor();
        let body = ItemMintRequest {
            cause: self.cause(actor, CORPSE_MATERIALIZATION_PURPOSE_KEY, 0)?,
            item: definition("ItemType", "fixture:corpse.rat", "corpse-r1"),
            quantity: 1,
            ground: seed::ground(seed::cell(20_000 + actor % 40_000, 9, 0)),
            content_revision: CONTENT.into(),
            ruleset_revision: RULESET.into(),
            sim_revision: SIMULATION.into(),
        };
        let until = Instant::now() + Duration::from_secs(2);
        let _place = self.root.holder_waiter_by(until);
        let permit = self.lane.acquire().await;
        let Ok(permit) = permit else {
            return Err("the lane of the Channel has an open COMMIT".into());
        };
        let character = player.session.character;
        let read =
            self.root
                .read_kill_corpse_room(self.authority, &self.channel.node, character, &body);
        let room = match DurabilityRoot::with_step_turns(until, read).await.0 {
            Ok(facts) => facts.room,
            // The holder had no turn in time.
            Err(ItemMintError::Unavailable(_)) => None,
            Err(error) => return Err(text(error)),
        };
        let unsaved = UnsavedRoots {
            corpses: self.journal.unsaved_corpses().len(),
            on_cell: 0,
        };
        let Some(room) = room.filter(|room| room.fits(unsaved)) else {
            return Ok(None);
        };
        let mut planned =
            PlannedKillCorpse::new(body, character, room, seed::new_id).map_err(text)?;
        let corpse = planned.corpse().item_instance_id;
        let item = planned
            .add(CorpseLootMintRequest {
                cause: self.cause(actor, "fixture:purpose.drop", 1)?,
                item: seed::definition("Item", seed::STONE),
                quantity: 1,
                placement: CorpseContainerPlacement {
                    corpse_item_instance_id: corpse,
                    placement_ordinal: 1,
                    fluid_subtype: None,
                },
                content_revision: CONTENT.into(),
                ruleset_revision: RULESET.into(),
                sim_revision: SIMULATION.into(),
            })
            .map_err(text)?;
        let entry = planned
            .into_queued(&player.fence, self.lane.clone())
            .map_err(text)?;
        let recorded = self.journal.record_kill_corpse(entry);
        drop(permit);
        // `hunt` counts a corpse that the list does not take.
        Ok(Self::accepted(recorded)?.then_some((corpse, item)))
    }

    fn cause(&self, actor: u32, purpose: &str, draw: u32) -> Outcome<ItemMintCause> {
        Ok(ItemMintCause::for_test_scope(
            self.channel.scope,
            seed::generation()?,
            actor,
            1,
            definition("LootTable", "fixture:loot.alpha", "loot-r1"),
            purpose.into(),
            draw,
        ))
    }

    fn loot(&self, player: &Player, corpse: [u8; 16], item: [u8; 16]) -> Outcome {
        let (carried, limit) = self.carried(player)?;
        let Some(held) = self.journal.corpse(corpse) else {
            self.refuse();
            return Ok(());
        };
        let planned = plan_corpse_loot(
            (&carried, &held),
            seed::to_backpack(player.command()?, item, seed::STONE),
            LootFacts {
                character: player.session.character,
                free: self.journal.corpse_is_free(corpse),
                limit,
            },
            &TEST_WEIGHTS,
            LootIds {
                transaction: new_id()?,
                event: new_id()?,
            },
        );
        let CorpseLoot::Planned(planned) = planned else {
            // The backpack is full.
            self.refuse();
            return Ok(());
        };
        let (entry, after, left) =
            planned.into_queued(&player.fence, self.lane.clone(), Arc::new(TEST_WEIGHTS));
        let looted = self
            .journal
            .record_loot(entry, (&carried, &held), (after, left));
        self.recorded(looted)
    }

    /// Give the runes back and clear the corpses away, so the next setting starts as this one did.
    async fn reset(&self, world: &World) -> Outcome {
        let pool = seed::admin(&world.url).await?;
        let RuntimeScopeRefV1::Channel { channel_id, .. } = self.channel.scope else {
            return Err("the load plays on a Channel".into());
        };
        let runes: Vec<Vec<u8>> = self
            .channel
            .players
            .iter()
            .map(|player| player.rune.to_vec())
            .collect();
        let refill = sqlx::query(
            "UPDATE game_item_instances SET quantity = $2 \
              WHERE lifecycle = 1 AND item_instance_id IN \
                    (SELECT encode(rune,'hex')::uuid FROM unnest($1::bytea[]) AS runes(rune))",
        )
        .bind(runes)
        .bind(i64::from(seed::RUNES));
        seed::outside_of_play(&pool, refill).await?;
        let age = sqlx::query(
            "UPDATE game_item_mint_receipts receipt \
                SET materialized_at = \
                    floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint - 3600000 \
               FROM game_item_ground_locations ground \
              WHERE receipt.loot_purpose_key = 'CORPSE_MATERIALIZATION' \
                AND ground.item_instance_id = receipt.item_instance_id \
                AND ground.channel_id = encode($1,'hex')::uuid",
        )
        .bind(channel_id.as_bytes().to_vec());
        seed::outside_of_play(&pool, age).await?;
        let fence = CorpseDecayFence {
            runtime_scope: self.channel.scope,
            scope_ownership_generation: seed::generation()?,
        };
        loop {
            let old: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(ground.item_instance_id) \
                   FROM game_item_ground_locations ground \
                   JOIN game_item_mint_receipts receipt USING (item_instance_id) \
                  WHERE receipt.loot_purpose_key = 'CORPSE_MATERIALIZATION' \
                    AND ground.channel_id = encode($1,'hex')::uuid \
                  ORDER BY ground.item_instance_id LIMIT 64",
            )
            .bind(channel_id.as_bytes().to_vec())
            .fetch_all(&pool)
            .await
            .map_err(text)?;
            if old.is_empty() {
                break;
            }
            let mut corpses = Vec::with_capacity(old.len());
            for corpse in old {
                corpses.push(<[u8; 16]>::try_from(corpse).map_err(text)?);
            }
            let permit = SpellLanePermit::of_fresh_scope(self.channel.scope)
                .await
                .map_err(text)?;
            let gone = self
                .root
                .retire_decayed_corpses(
                    &permit,
                    self.authority,
                    &self.channel.node,
                    fence,
                    &corpses,
                )
                .await
                .map_err(text)?;
            if gone.retired.is_empty() {
                return Err(format!("no old corpse can be cleared: {:?}", gone.reason));
            }
        }
        pool.close().await;
        Ok(())
    }
}

fn definition(family: &str, key: &str, revision: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        revision_ref: revision.into(),
        ..seed::definition(family, key)
    }
}

/// A new process of `channel` with `setting`: load everybody, play, save all of it and stop.
pub async fn run(world: &World, channel: &mut Channel, setting: Setting) -> Outcome<Row> {
    let channel = &*channel;
    let writes = WriteSettings {
        connections: setting.connections,
        member_lock: true,
        group: GroupLimits {
            items: setting.group,
            ..GroupLimits::default()
        },
        ..WriteSettings::default()
    };
    let root = seed::root(&world.url)?
        .with_test_writes(writes)
        .map_err(|_| "a number of connections or a group size is out of range")?;
    root.await_ready().await.map_err(text)?;
    let recovery = seed::recovery(world)?;
    let seal = recovery.seal_current().map_err(text)?;
    let authority = root.open_character_authority(&seal).await.map_err(text)?;
    let journal = ChannelJournal::new(
        true,
        channel.scope,
        seed::generation()?,
        Some(Arc::new(rules()?)),
        Timing {
            group_items: setting.group,
            ..Timing::default()
        },
    );
    let play = Play {
        root: &root,
        authority: &authority,
        channel,
        journal: &journal,
        lane: SpellLane::for_scope(channel.scope),
        refused: Cell::new(0),
        bodies: Cell::new(0),
    };
    play.load().await?;

    let owner = Owner {
        channel,
        fault: RefCell::new(None),
    };
    let store = DurableChannelStore::new(&root, &authority, &channel.node);
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let saver = journal.run(&store, &owner, &sequencer, &shutdown);
    let playing = async {
        journal.take_figures();
        let until = Instant::now() + setting.time;
        let hunt = DurabilityRoot::with_holder_owner(play.hunt(until));
        let played = tokio::try_join!(play.act(setting, until), hunt);
        let figures = journal.take_figures();
        // Also after an error: what was played is saved, and the saver ends.
        shutdown.cancel();
        played.map(|(writes, ())| (writes, figures))
    };
    let (end, played) = tokio::join!(DurabilityRoot::with_holder_owner(saver), playing);
    let fault = owner.fault.borrow_mut().take();
    if let Some(fault) = fault {
        return Err(fault);
    }
    let (writes, figures) = played?;
    if end != RunEnd::Saved {
        return Err(format!("the saver ended with {end:?}"));
    }
    play.reset(world).await?;
    let row = Row {
        channel: 1,
        setting,
        figures: figures.ok_or("the list has no figures")?,
        time: setting.time,
        writes,
        refused: play.refused.get(),
        bodies: play.bodies.get(),
    };
    root.close_test_pools().await;
    Ok(row)
}
