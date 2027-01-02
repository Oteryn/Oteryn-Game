//! What the player does with the thing of an A33 case, one function for each family of
//! tools/qualification/cue_audit/a33_use.tsv, and what both players must see then.
use super::*;
use full_row_a17::require;
use full_row_a32::{ARRIVAL, Client, SHOWN, amount, arrive, here};
use full_row_a33::{Memory, Stage, again, landing};
use full_row_m08::Object;
use oteryn_protocol_oteryn::{
    item_rotate as rotate,
    item_view::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, WorldTilePosition},
    refusal_detail::{split_command_refusal_detail, split_refusal_detail},
    world_map::{MapItem, MapOrigin},
    world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
};
use seen::Seen;

/// Pearls and gems to throw: one of each, granted together.
pub(super) const THROWN: [u32; 8] = [3026, 3027, 3028, 3029, 3030, 3032, 3033, 3034];
/// ACTION_EAT, src/creatures/creatures_definitions.hpp:1436 of Crystal.
const EAT: u32 = 2803;
/// The chance of one blow is at least 7 in 10 (register_actions.lua:277), so this many
/// misses in a row happen once in millions of runs.
const BLOWS: usize = 12;
/// The world takes one use in 200 ms.
const PAUSE: Duration = Duration::from_millis(250);
/// A thing that changes by itself sooner than this is not looked at after a new login.
const LASTING: u64 = 60;

type Faults = Vec<String>;

/// The player and the second player with everything they were shown.
struct Scene<'a> {
    stage: &'a Stage<'a>,
    walker: &'a mut Client,
    witness: &'a mut Client,
    seen: Seen,
    other: Seen,
    faults: Faults,
}

pub(super) async fn act(
    stage: &Stage<'_>,
    walker: &mut Client,
    witness: &mut Client,
    memory: &mut Memory,
) -> TestResult<Faults> {
    let seen = Seen::start(walker);
    let other = Seen::start(witness);
    let mut scene = Scene {
        stage,
        walker,
        witness,
        seen,
        other,
        faults: Vec::new(),
    };
    let done = match stage.case.family {
        "switch" => scene.switch().await,
        "rotate" => scene.turn().await,
        "rotate_refused" => scene.turn_refused().await,
        "tool" => scene.tool().await,
        "swamp" => scene.swamp(memory).await,
        "vein" => scene.vein().await,
        "squelcher" => scene.squelcher().await,
        "break" => scene.smash().await,
        "food" => scene.eat().await,
        "mirror" => scene.mirror(memory).await,
        "music" => scene.music().await,
        "trap" => scene.trap().await,
        "trash" | "fall" | "wall" => scene.throw().await,
        family => Err(format!("unknown family {family}").into()),
    };
    if let Err(error) = done {
        scene.faults.push(error.to_string());
    }
    if !scene.faults.is_empty() {
        scene.faults.push(format!(
            "player saw texts {:?} effects {:?} sounds {:?}; second player texts {:?} effects {:?}",
            scene.seen.texts,
            scene.seen.effects,
            scene.seen.sounds,
            scene.other.texts,
            scene.other.effects
        ));
    }
    Ok(scene.faults)
}

/// The things shown on one tile.
fn things(client: &mut Client, at: TilePos) -> TestResult<Vec<MapItem>> {
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("expected a world map, absent")?;
    Ok(map
        .tiles
        .into_iter()
        .find(|shown| tile(shown.position).ok() == Some(at))
        .map(|shown| shown.items)
        .unwrap_or_default())
}

fn total(items: &[MapItem], id: u16) -> u32 {
    items
        .iter()
        .filter(|item| item.appearance_id == id)
        .map(|item| item.count)
        .sum()
}

fn ids(items: &[MapItem]) -> Vec<(u16, u32)> {
    items
        .iter()
        .map(|item| (item.appearance_id, item.count))
        .collect()
}

/// Record until the tile looks as expected. Returns whether it does, and what it holds.
async fn until(
    client: &mut Client,
    seen: &mut Seen,
    at: TilePos,
    goal: impl Fn(&[MapItem]) -> bool,
) -> TestResult<(bool, Vec<(u16, u32)>)> {
    let deadline = tokio::time::Instant::now() + ARRIVAL;
    loop {
        let events = client.take_events();
        seen.note(&events);
        let items = things(client, at)?;
        let reached = goal(&items);
        if reached || tokio::time::Instant::now() >= deadline {
            return Ok((reached, ids(&items)));
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn carried(client: &Client, id: u32) -> TestResult<u64> {
    Ok(full_row_w19b::carried(client)?
        .get(&id)
        .copied()
        .unwrap_or(0))
}

/// The reason in a refused answer, in Crystal's words.
fn told(payload: &[u8], seen: &mut Seen) {
    let detail = split_refusal_detail(payload)
        .ok()
        .and_then(|(_, detail)| detail)
        .or_else(|| {
            split_command_refusal_detail(payload)
                .ok()
                .and_then(|(_, detail)| detail)
        });
    if let Some(detail) = detail {
        seen.answered(detail.reference_message());
    }
}

impl Scene<'_> {
    /// The thing with this id on the tile, as a command names it.
    fn aim(&mut self, id: u16) -> TestResult<MapUseTarget> {
        let at = self.stage.at;
        let items = things(self.walker, at)?;
        let item = items
            .iter()
            .rev()
            .find(|item| item.appearance_id == id)
            .ok_or_else(|| format!("expected {id} on the tile, actual {:?}", ids(&items)))?;
        match item.origin {
            MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } => Ok(MapUseTarget::Object(full_row_m08::target(
                self.stage.atlas.world,
                Object {
                    at,
                    ordinal,
                    appearance: id,
                },
                object_revision,
            )?)),
            MapOrigin::Handle(handle) => Ok(MapUseTarget::Item(handle)),
            MapOrigin::DisplayOnly => Err(format!("{id} is shown without a handle").into()),
        }
    }

    /// Use the thing by hand, or the tool of the case on it. Returns the server's answer.
    async fn use_on(&mut self, id: u16) -> TestResult<String> {
        self.walker.service_liveness(PAUSE).await?;
        let aim = self.aim(id)?;
        let (target, use_with_map_item) = if self.stage.case.tool == 0 {
            let target = match aim {
                MapUseTarget::Object(target) => UseTarget::WorldObject(target),
                MapUseTarget::Item(handle) => UseTarget::Item(handle),
            };
            (target, None)
        } else {
            let tool = full_row_w19b::handle(self.walker, self.stage.case.tool)?;
            (UseTarget::Item(tool), Some(aim))
        };
        let payload = encode_item_use_intent(&UseIntent {
            target,
            use_with: None,
            use_with_map_item,
            use_with_position: None,
        })
        .map_err(|error| format!("use intent: {error:?}"))?;
        let reply = character_prep::use_payload_unless_busy(self.walker, &payload).await?;
        told(&reply.payload, &mut self.seen);
        Ok(format!("use of {id} answered {:?}", reply.status))
    }

    /// Whatever else belongs to the action, for both players.
    async fn watch(&mut self) -> TestResult {
        self.seen.watch(self.walker, SHOWN).await?;
        self.other.watch(self.witness, PAUSE).await
    }

    /// Nothing that was shown before counts for the next action.
    fn forget(&mut self) {
        self.seen = Seen::start(self.walker);
        self.other = Seen::start(self.witness);
    }

    /// Both players see the new thing in place of the old one; 0 means that it is gone.
    async fn becomes(&mut self, old: u16, new: u16, step: &str) -> TestResult<bool> {
        let at = self.stage.at;
        let goal = |items: &[MapItem]| {
            if new == 0 {
                total(items, old) == 0
            } else {
                total(items, new) > 0 && total(items, old) == 0
            }
        };
        let (mine, held) = until(self.walker, &mut self.seen, at, goal).await?;
        if !mine {
            self.faults
                .push(format!("{step}: expected {old} -> {new}, actual {held:?}"));
        }
        let (theirs, held) = until(self.witness, &mut self.other, at, goal).await?;
        if mine && !theirs {
            self.faults.push(format!(
                "{step}: the second player sees {held:?} instead of {new}"
            ));
        }
        Ok(mine)
    }

    /// Both players see the effect of the case.
    fn effect(&mut self, place: &str, effect: u32, step: &str) {
        let at = if place == "me" {
            self.stage.stand
        } else {
            self.stage.at
        };
        for (who, seen) in [("player", &self.seen), ("second player", &self.other)] {
            if !seen
                .effects
                .iter()
                .any(|&(position, id)| id == effect && tile(position).ok() == Some(at))
            {
                self.faults
                    .push(format!("{step}: {who} sees no effect {effect} at {at:?}"));
            }
        }
    }

    fn own_effect(&mut self, step: &str) {
        if let Some((place, effect)) = self.stage.case.effect {
            self.effect(place, effect, step);
        }
    }

    /// The number of the shown one among the possible texts.
    fn text(&mut self, texts: &[&str], step: &str) -> Option<usize> {
        let found = texts
            .iter()
            .position(|text| self.seen.texts.iter().any(|(_, shown)| shown == text));
        if found.is_none() && !texts.is_empty() {
            self.faults
                .push(format!("{step}: expected a text of {texts:?}, not shown"));
        }
        found
    }

    async fn gained(&mut self, id: u32, before: u64, change: i64, step: &str) -> TestResult {
        let expected = before
            .checked_add_signed(change)
            .ok_or_else(|| format!("item {id}: {before} carried, {change} expected"))?;
        let deadline = tokio::time::Instant::now() + ARRIVAL;
        loop {
            let now = carried(self.walker, id)?;
            if now == expected {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                self.faults.push(format!(
                    "{step}: expected {expected} carried of item {id}, actual {now}"
                ));
                return Ok(());
            }
            let events = self.walker.take_events();
            self.seen.note(&events);
            self.walker
                .service_liveness(Duration::from_millis(50))
                .await?;
        }
    }

    /// Let the clock of the world run until the thing must be the old one again.
    async fn returns(&mut self, from: u16, to: u16) -> TestResult {
        let Some(seconds) = self.stage.case.back else {
            return Ok(());
        };
        require(
            std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE").is_some(),
            (
                "return needs the clock control of the harness, seconds",
                seconds,
            ),
        )?;
        full_e2ef7::advance_qualification_time(Duration::from_secs(seconds + 1))?;
        self.becomes(from, to, "return after its time").await?;
        Ok(())
    }

    fn after(&self) -> TestResult<u16> {
        self.stage
            .case
            .after
            .first()
            .copied()
            .ok_or_else(|| "expected a result in the table".into())
    }

    /// Lamps, windows, ovens: there, still so for a player who comes back, and back again.
    async fn switch(&mut self) -> TestResult {
        let (before, after) = (self.stage.id, self.after()?);
        let answer = self.use_on(before).await?;
        let changed = self.becomes(before, after, &answer).await?;
        self.watch().await?;
        self.own_effect("use");
        let texts = &self.stage.case.texts;
        self.text(texts, "use");
        if !changed {
            return Ok(());
        }
        if self
            .stage
            .case
            .back
            .is_none_or(|seconds| seconds >= LASTING)
        {
            full_e2ef4::keep_alive(self.witness, again(self.stage.clients, self.walker)).await?;
            self.becomes(before, after, "after a new login").await?;
        }
        if !self.stage.case.product.is_empty() {
            let next = self.stage.case.product.parse()?;
            let answer = self.use_on(after).await?;
            self.becomes(after, next, &format!("second {answer}"))
                .await?;
        }
        Ok(())
    }

    async fn rotate(&mut self, id: u16) -> TestResult<String> {
        let target = match self.aim(id)? {
            MapUseTarget::Object(target) => UseTarget::WorldObject(target),
            MapUseTarget::Item(handle) => UseTarget::Item(handle),
        };
        let payload =
            rotate::encode(&target).map_err(|error| format!("rotate encoding: {error:?}"))?;
        let mut attempts = 0;
        loop {
            attempts += 1;
            self.walker.service_liveness(PAUSE).await?;
            let reply = character_prep::command_unless_busy(
                self.walker,
                rotate::CAPABILITY_ITEM_ROTATE_V1,
                rotate::COMMAND_TYPE_ITEM_ROTATE,
                &payload,
            )
            .await?;
            let answer = rotate::decode_use_result(&reply.payload);
            if answer == Ok(UseDisposition::Exhausted) && attempts < 8 {
                continue;
            }
            told(&reply.payload, &mut self.seen);
            return Ok(format!(
                "turn of {id} answered {:?} {answer:?}",
                reply.status
            ));
        }
    }

    async fn turn(&mut self) -> TestResult {
        let mut pose = self.stage.id;
        for &next in &self.stage.case.after {
            let answer = self.rotate(pose).await?;
            if !self.becomes(pose, next, &answer).await? {
                return Ok(());
            }
            pose = next;
        }
        Ok(())
    }

    async fn turn_refused(&mut self) -> TestResult {
        let id = self.stage.id;
        let answer = self.rotate(id).await?;
        self.watch().await?;
        let held = things(self.walker, self.stage.at)?;
        if total(&held, id) == 0 {
            self.faults.push(format!(
                "{answer}: expected {id} unturned, {:?}",
                ids(&held)
            ));
        }
        self.text(&self.stage.case.texts, &answer);
        Ok(())
    }

    /// A tool, or the hand on the blueberry bush.
    async fn tool(&mut self) -> TestResult {
        let (before, after) = (self.stage.id, self.after()?);
        let at = self.stage.at;
        let product = (!self.stage.case.product.is_empty())
            .then(|| amount(self.stage.case.product))
            .transpose()?;
        let spent = self.stage.case.noted("carry").map(amount).transpose()?;
        let mut counted = Vec::new();
        for (id, change) in product
            .map(|(id, count)| (id, i64::from(count)))
            .into_iter()
            .chain(spent.map(|(id, count)| (id, -i64::from(count))))
        {
            counted.push((id, carried(self.walker, id)?, change));
        }
        let lying = match self.stage.case.ground {
            Some((id, count)) => {
                let id = u16::try_from(id)?;
                Some((id, total(&things(self.walker, at)?, id) + count))
            }
            None => None,
        };
        let answer = self.use_on(before).await?;
        let changed = self.becomes(before, after, &answer).await?;
        self.watch().await?;
        self.own_effect("tool");
        if let Some((id, count)) = lying {
            let (there, held) = until(self.walker, &mut self.seen, at, |items| {
                total(items, id) == count
            })
            .await?;
            if !there {
                self.faults.push(format!(
                    "expected {count} of item {id} on the ground, actual {held:?}"
                ));
            }
        }
        for (id, before, change) in counted {
            self.gained(id, before, change, "tool").await?;
        }
        if changed {
            self.returns(after, before).await?;
        }
        Ok(())
    }

    /// The carried count of every product of the case.
    fn products(&self) -> TestResult<Vec<(u32, u64)>> {
        self.stage
            .case
            .product
            .split('|')
            .map(|product| {
                let (id, _) = amount(product)?;
                Ok((id, carried(self.walker, id)?))
            })
            .collect()
    }

    /// The first dig of the week finds something, every later one in any swamp only a puff.
    async fn swamp(&mut self, memory: &mut Memory) -> TestResult {
        let id = self.stage.id;
        if !memory.dug {
            let before = self.products()?;
            let answer = self.use_on(id).await?;
            self.watch().await?;
            self.own_effect(&answer);
            if let Some(found) = self.text(&self.stage.case.texts, &answer) {
                memory.dug = true;
                if let Some(&(id, count)) = before.get(found) {
                    self.gained(id, count, 1, "dig").await?;
                }
            }
            self.forget();
        }
        let before = self.products()?;
        let answer = self.use_on(id).await?;
        self.watch().await?;
        let puff = self
            .stage
            .case
            .noted("later")
            .ok_or("expected a later effect")?;
        self.effect("at", puff.parse()?, &format!("later dig, {answer}"));
        for (id, count) in before {
            self.gained(id, count, 0, "later dig").await?;
        }
        Ok(())
    }

    /// The silver vein: silver or nothing, and two minutes of rest either way.
    async fn vein(&mut self) -> TestResult {
        let &[nothing, silver, tired] = self.stage.case.texts.as_slice() else {
            return Err("expected three texts of the vein".into());
        };
        let before = self.products()?;
        let (id, after) = (self.stage.id, self.after()?);
        let answer = self.use_on(id).await?;
        self.watch().await?;
        let outcome = self.text(&[nothing, silver], &answer);
        for (product, count) in before {
            let change = i64::from(outcome == Some(1));
            self.gained(product, count, change, "vein").await?;
        }
        match outcome {
            Some(1) => {
                if self.becomes(id, after, "silver taken").await? {
                    self.returns(after, id).await?;
                }
            }
            Some(_) => {
                self.forget();
                let answer = self.use_on(id).await?;
                self.watch().await?;
                self.text(&[tired], &format!("second {answer}"));
            }
            None => {}
        }
        Ok(())
    }

    /// The chest takes the squelcher and gives the grench one time in ten.
    async fn squelcher(&mut self) -> TestResult {
        let tool = self.stage.case.tool;
        let tools = carried(self.walker, tool)?;
        let before = self.products()?;
        let answer = self.use_on(self.stage.id).await?;
        self.watch().await?;
        let outcome = self.text(&self.stage.case.texts, &answer);
        self.gained(tool, tools, -1, "squelcher").await?;
        for (product, count) in before {
            let change = i64::from(outcome == Some(0));
            self.gained(product, count, change, "chest").await?;
        }
        // Both outcomes show an effect (CONST_ME_BLUE_FIREWORKS, CONST_ME_WHITE_SMOKES).
        if !self
            .seen
            .effects
            .iter()
            .any(|&(position, _)| tile(position).ok() == Some(self.stage.at))
        {
            self.faults
                .push("expected an effect at the chest, none shown".to_owned());
        }
        Ok(())
    }

    /// Blows until it breaks, a puff with each.
    async fn smash(&mut self) -> TestResult {
        let (before, after) = (self.stage.id, self.after()?);
        for blow in 1..=BLOWS {
            self.forget();
            let answer = self.use_on(before).await?;
            self.watch().await?;
            self.own_effect(&format!("blow {blow}, {answer}"));
            if total(&things(self.walker, self.stage.at)?, before) == 0 {
                self.becomes(before, after, "broken").await?;
                return Ok(());
            }
            if !self.faults.is_empty() {
                break;
            }
        }
        self.faults
            .push(format!("expected {before} broken, it still stands"));
        Ok(())
    }

    async fn eat(&mut self) -> TestResult {
        let (id, at) = (self.stage.id, self.stage.at);
        let left = total(&things(self.walker, at)?, id).saturating_sub(1);
        let answer = self.use_on(id).await?;
        for (who, client, seen) in [
            ("player", &mut *self.walker, &mut self.seen),
            ("second player", &mut *self.witness, &mut self.other),
        ] {
            let (eaten, held) = until(client, seen, at, |items| total(items, id) == left).await?;
            if !eaten {
                self.faults.push(format!(
                    "{answer}: expected {left} of food {id} left, {who} sees {held:?}"
                ));
            }
        }
        self.watch().await?;
        self.text(&self.stage.case.texts, "meal");
        for (who, seen) in [("player", &self.seen), ("second player", &self.other)] {
            if !seen.sounds.iter().any(|&(_, sound)| sound == EAT) {
                self.faults.push(format!(
                    "expected sound {EAT} of the meal, {who} hears none"
                ));
            }
        }
        Ok(())
    }

    /// One kind word in 20 hours over all mirrors, then the other one.
    async fn mirror(&mut self, memory: &mut Memory) -> TestResult {
        if !memory.vain {
            let answer = self.use_on(self.stage.id).await?;
            self.watch().await?;
            memory.vain = self.text(&self.stage.case.texts, &answer).is_some();
            self.forget();
        }
        let answer = self.use_on(self.stage.id).await?;
        self.watch().await?;
        self.text(&[self.stage.case.note], &format!("later {answer}"));
        Ok(())
    }

    async fn music(&mut self) -> TestResult {
        let answer = self.use_on(self.stage.id).await?;
        self.watch().await?;
        self.own_effect(&answer);
        Ok(())
    }

    /// Step on the trap, take its damage, step off again.
    async fn trap(&mut self) -> TestResult {
        let (before, after, at) = (self.stage.id, self.after()?, self.stage.at);
        let damage = self
            .stage
            .case
            .noted("damage")
            .and_then(|damage| damage.split_once('-'))
            .ok_or("expected a damage range")?;
        let (least, most): (u32, u32) = (damage.0.parse()?, damage.1.parse()?);
        let health = self
            .walker
            .actor_vitals()
            .ok_or("expected own vitals, absent")?
            .health;
        self.walker.step_retrying(self.stage.direction).await?;
        // The lowest health counts: a knight heals a little every few seconds.
        let mut lowest = health;
        let deadline = tokio::time::Instant::now() + SHOWN;
        while tokio::time::Instant::now() < deadline {
            self.walker
                .service_liveness(Duration::from_millis(50))
                .await?;
            let events = self.walker.take_events();
            self.seen.note(&events);
            if let Some(vitals) = self.walker.actor_vitals() {
                lowest = lowest.min(vitals.health);
            }
        }
        let stands = arrive(self.walker, &mut self.seen, at).await?;
        require(stands == at, ("expected on the trap", at, "actual", stands))?;
        let taken = health - lowest;
        if !(least..=most).contains(&taken) {
            self.faults
                .push(format!("expected {least}-{most} damage, actual {taken}"));
        }
        if after == before {
            let (stays, held) = until(self.walker, &mut self.seen, at, |items| {
                total(items, before) > 0
            })
            .await?;
            if !stays {
                self.faults
                    .push(format!("expected {before} unchanged, actual {held:?}"));
            }
        } else {
            self.becomes(before, after, "step on").await?;
        }
        let path = route_avoiding(
            self.stage.atlas.world,
            here(self.walker)?,
            |goal| goal == self.stage.stand,
            |next| next == self.stage.stand,
        )
        .ok_or("no step off the trap")?;
        walk(self.walker, self.stage.atlas.world, &path).await?;
        if !self.stage.case.product.is_empty() {
            let shut = self.stage.case.product.parse()?;
            self.becomes(after, shut, "step off").await?;
        }
        Ok(())
    }

    /// Throw a pearl at the thing: gone, on the next floor, or still in the pack.
    async fn throw(&mut self) -> TestResult {
        let (family, at) = (self.stage.case.family, self.stage.at);
        let held = full_row_w19b::carried(self.walker)?;
        let (pearl, count) = THROWN
            .iter()
            .find_map(|id| Some((*id, *held.get(id)?)))
            .ok_or("expected something to throw, absent")?;
        let shown = u16::try_from(pearl)?;
        let source = full_row_w19b::handle(self.walker, pearl)?;
        self.walker.service_liveness(PAUSE).await?;
        let (moved, payload, _) = character_prep::move_item_unless_busy(
            self.walker,
            &ItemMoveIntent {
                source,
                destination: ItemMoveDestination::Ground(WorldTilePosition {
                    x: at.x.into(),
                    y: at.y.into(),
                    floor: -i16::from(at.floor),
                }),
            },
        )
        .await?;
        told(&payload, &mut self.seen);
        self.watch().await?;
        let step = format!("throw answered {:?}", moved.outcome);
        if (moved.outcome == ItemMoveOutcome::Moved) == (family == "wall") {
            self.faults.push(format!("unexpected answer, {step}"));
        }
        let change = if family == "wall" {
            0
        } else {
            -i64::try_from(count)?
        };
        self.gained(pearl, count, change, &step).await?;
        if family == "fall" {
            let to = landing(self.stage.case, at)?;
            let (landed, held) = until(self.witness, &mut self.other, to, |items| {
                total(items, shown) > 0
            })
            .await?;
            if !landed {
                self.faults.push(format!(
                    "{step}: expected item {pearl} at {to:?}, the player there sees {held:?}"
                ));
            }
            return Ok(());
        }
        let here = things(self.walker, at)?;
        if total(&here, shown) > 0 {
            self.faults.push(format!(
                "{step}: item {pearl} lies on the tile, {:?}",
                ids(&here)
            ));
        }
        self.own_effect(&step);
        self.text(&self.stage.case.texts, &step);
        Ok(())
    }
}
