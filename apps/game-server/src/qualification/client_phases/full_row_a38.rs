//! A38. A new player from zero until the start island is left, once per vocation.
//!
//! The start island is Newhaven. Oressa stands on Dawnport, which the owner excludes, so this row
//! chooses the vocation on the tutorial card and never goes to her.
//!
//! `OTERYN_E2E_A38_BATCH=start:len` (default `0:1`) selects journeys: 0 knight, 1 paladin,
//! 2 sorcerer, 3 druid, 4 monk, 5 a player without a vocation who dies on the island and leaves
//! with the seagull. The node must start at the islet temple (32534,32513,7).
//!
//! Crystal is zimbadev/crystalserver 201189f8; `newhaven/` below is
//! `data-global/scripts/quests/newhaven/`.
//!
//! Seeded, and declared in the log: the bootstrap character loses its creation vocation; the
//! experience from the earned levels to 4199; the places beside Anna; the demon of the one death.
use super::*;
use full_row_a17::{Steps, require, within};
use oteryn_dev_client::client_runtime::tutorial_notices::{Notice, tutorial};
use oteryn_dev_client::client_ui::tutorial_vocation as panel;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::{
    actor_spell::ActorVitals,
    cyclopedia_character::{GeneralStats, vocation_id},
    item_look,
    tutorial_notices::TutorialNotice,
    tutorial_vocation as card,
    world_spatial::StepDisposition,
};
use seen::Seen;
use sqlx::Connection;
use std::num::NonZeroU32;

#[path = "full_row_a38_more.rs"]
mod more;

const ROW: &str = "A38.full";
const SETTLE: Duration = Duration::from_millis(1_500);

const fn pos(x: u16, y: u16) -> TilePos {
    TilePos { x, y, floor: -7 }
}

/// newhaven/on_login_newhaven.lua:10 and docs/agents/tasks/archive/TUTORIAL-1.md:57.
const ISLET: TilePos = pos(32534, 32513);
/// newhaven/movement_select_vocation.lua:27, the landing of the forcefield (32538,32514,7).
const ARRIVAL: TilePos = pos(32544, 32515);
/// newhaven/movement_update_tutorial_hunting.lua: both tiles give the hunting hint, once.
const HUNTING: [TilePos; 2] = [pos(32561, 32485), pos(32562, 32485)];

pub(super) struct Vocation {
    name: &'static str,
    account: &'static str,
    /// The card id: knight, sorcerer, druid, paladin, monk.
    card: u8,
    /// Client tutorial hint after the vocation (TUTORIAL-1.md: the owner keeps one hint for each
    /// base vocation; Crystal sends hint 3 to everybody).
    hint: u8,
    hint_text: &'static str,
    spell: Spell,
}

/// The level-1 attack spell, from Crystal data/scripts/spells/attack/. The effect and sound
/// numbers are those of tools/qualification/cue_audit/a26.tsv.
#[derive(Clone, Copy)]
pub(super) struct Spell {
    words: &'static str,
    mana: u32,
    aimed: bool,
    effect: u32,
    missile: u32,
    sound: u32,
}

const VOCATIONS: [Vocation; 5] = [
    Vocation {
        name: "knight",
        account: "NODE_BOOT_C19B_KNIGHT_ACCOUNT",
        card: 1,
        hint: 3,
        hint_text: "Knight tutorial: approach a creature and attack with your melee weapon.",
        // lesser_front_sweep.lua
        spell: Spell {
            words: "exori infir min",
            mana: 6,
            aimed: false,
            effect: 10,
            missile: 0,
            sound: 1059,
        },
    },
    Vocation {
        name: "paladin",
        account: "NODE_BOOT_C19B_PALADIN_ACCOUNT",
        card: 4,
        hint: 4,
        hint_text: "Paladin tutorial: equip your distance weapon and attack a creature.",
        // lesser_ethereal_spear.lua
        spell: Spell {
            words: "exori infir con",
            mana: 6,
            aimed: true,
            effect: 10,
            missile: 28,
            sound: 1111,
        },
    },
    Vocation {
        name: "sorcerer",
        account: "NODE_BOOT_C19B_SORCERER_ACCOUNT",
        card: 2,
        hint: 5,
        hint_text: "Mage tutorial: select a creature and use your spells.",
        // buzz.lua
        spell: Spell {
            words: "exori infir vis",
            mana: 6,
            aimed: false,
            effect: 38,
            missile: 5,
            sound: 1177,
        },
    },
    Vocation {
        name: "druid",
        account: "NODE_BOOT_C19B_DRUID_ACCOUNT",
        card: 3,
        hint: 6,
        hint_text: "Mage tutorial: select a creature and use your spells.",
        // mud_attack.lua
        spell: Spell {
            words: "exori infir tera",
            mana: 6,
            aimed: false,
            effect: 47,
            missile: 39,
            sound: 1172,
        },
    },
    Vocation {
        name: "monk",
        account: "NODE_BOOT_C19B_MONK_ACCOUNT",
        card: 5,
        hint: 11,
        hint_text: "Monk tutorial: approach a creature and practice your attacks.",
        // swift_jab.lua:59 casts with SPELL_SWIFT_JAB, whose number no local source gives; the sound
        // is not checked.
        spell: Spell {
            words: "exori infir pug",
            mana: 3,
            aimed: true,
            effect: 282,
            missile: 0,
            sound: 0,
        },
    },
];
const SEAGULL_ACCOUNT: &str = "NODE_BOOT_S16A_ACCOUNT";

pub(super) struct Map {
    world: &'static BundleWorld,
    npcs: oteryn_world_bundle::npc::Table,
    spawns: oteryn_world_bundle::spawn::Table,
}

pub(super) struct Game<'a> {
    clients: &'a SeamClients<'a>,
    map: &'a Map,
    client: DevClientSession,
    log: Log,
}

/// Everything the server showed, with the two notices that `Seen` does not keep.
#[derive(Debug, Default)]
pub(super) struct Log {
    seen: Seen,
    notices: Vec<TutorialNotice>,
    /// Capacity and free capacity in hundredths of an ounce.
    capacity: Option<(u32, u32)>,
}

impl Log {
    fn note(&mut self, events: &[SessionEvent]) {
        self.seen.note(events);
        for event in events {
            match event {
                SessionEvent::TutorialNotice(delta) => self.notices.push(delta.value.clone()),
                SessionEvent::InventoryCapacity(delta) => {
                    self.capacity = Some((delta.value.capacity, delta.value.free));
                }
                _ => {}
            }
        }
    }

    fn hints(&self) -> Vec<u8> {
        self.notices
            .iter()
            .filter_map(|notice| match notice {
                TutorialNotice::Hint(id) => Some(*id),
                TutorialNotice::StatusText(_) => None,
            })
            .collect()
    }

    /// The words that the client shows for the notices.
    fn shown(&self) -> Vec<String> {
        self.notices
            .iter()
            .filter_map(|notice| match tutorial(notice.clone()) {
                Notice::Tutorial(text) => Some(text),
                Notice::ServerSave { .. } => None,
            })
            .collect()
    }

    fn says(&self, text: &str) -> bool {
        self.seen
            .texts
            .iter()
            .any(|(_, shown)| plain(shown) == plain(text))
    }
}

/// An NPC line without the braces that only colour its keywords.
fn plain(text: &str) -> String {
    text.replace(['{', '}'], "")
}

/// What a new admission must keep.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Kept {
    at: TilePos,
    experience: u64,
    level: u32,
    vocation: Option<u8>,
    maxima: (u32, u32),
    gold: (u64, u64),
    backpack: Vec<(u32, u32)>,
    worn: Vec<(String, u32, u32)>,
}

impl Game<'_> {
    /// Forgets what was shown before the next action.
    fn fresh(&mut self) {
        self.client.take_events();
        self.log = Log::default();
    }

    async fn watch(&mut self, time: Duration) -> TestResult {
        let until = tokio::time::Instant::now() + time;
        loop {
            let events = self.client.take_events();
            self.log.note(&events);
            if tokio::time::Instant::now() >= until {
                return Ok(());
            }
            self.client
                .service_liveness(Duration::from_millis(50))
                .await?;
        }
    }

    fn at(&self) -> TestResult<TilePos> {
        tile(self.client.world_spatial().actor_position)
    }

    fn require_at(&self, expected: TilePos) -> TestResult {
        let at = self.at()?;
        require(at == expected, ("expected tile", expected, "player at", at))
    }

    fn vitals(&self) -> TestResult<ActorVitals> {
        self.client
            .actor_vitals()
            .copied()
            .ok_or_else(|| "the client shows no health and mana".into())
    }

    async fn stats(&mut self) -> TestResult<(GeneralStats, Option<u8>)> {
        general_stats::query(&mut self.client, 1).await
    }

    async fn kept(&mut self) -> TestResult<Kept> {
        let (stats, vocation) = self.stats().await?;
        let money = npc_sweep::balances(&mut self.client).await?;
        let vitals = self.vitals()?;
        let view = self.client.inventory().ok_or("the client shows no items")?;
        let mut backpack: Vec<_> = view
            .entries
            .iter()
            .map(|item| (item.item_definition_ref.get(), item.count.get()))
            .collect();
        backpack.sort_unstable();
        let mut worn: Vec<_> = view
            .equipment
            .iter()
            .map(|worn| {
                (
                    format!("{:?}", worn.slot),
                    worn.item.item_definition_ref.get(),
                    worn.item.count.get(),
                )
            })
            .collect();
        worn.sort_unstable();
        Ok(Kept {
            at: self.at()?,
            experience: stats.experience,
            level: stats.level,
            vocation,
            maxima: (vitals.max_health, vitals.max_mana),
            gold: (money.bank_gold, money.carried_gold),
            backpack,
            worn,
        })
    }

    async fn leave(&mut self) -> TestResult {
        full_e2ef5::player_logout(&mut self.client).await?;
        wait_character_released(self.clients, 0).await
    }

    async fn enter(&mut self) -> TestResult {
        self.client = connect_character(self.clients, 0xa3, 0).await?;
        self.log = Log::default();
        self.watch(SETTLE).await
    }

    async fn relog(&mut self) -> TestResult {
        let before = self.kept().await?;
        self.leave().await?;
        self.enter().await?;
        let after = self.kept().await?;
        require(
            after == before,
            ("expected the same after the relog", before, "saw", after),
        )
    }

    /// Put the released character on a declared tile.
    async fn place(&mut self, at: TilePos, purpose: &str) -> TestResult {
        self.leave().await?;
        character_prep::place_released_character(self.clients, 0, ROW, at, purpose).await?;
        self.enter().await?;
        self.require_at(at)
    }

    /// Walk as a player and keep everything that is shown on the way.
    async fn walk_to(
        &mut self,
        goal: impl Fn(TilePos) -> bool,
        available: impl Fn(TilePos) -> bool,
    ) -> TestResult {
        let from = self.at()?;
        let actions = town_action_route_avoiding(self.map.world, from, goal, true, available)
            .ok_or_else(|| format!("no way for a player from {from:?}"))?;
        let log = &mut self.log;
        town_actions::walk_town_actions_observed(
            &mut self.client,
            self.map.world,
            &actions,
            None,
            |event| log.note(std::slice::from_ref(event)),
        )
        .await?;
        self.watch(Duration::from_millis(300)).await
    }

    async fn cross(&mut self, direction: StepDirection, landing: TilePos) -> TestResult {
        let from = self.at()?;
        let step = self.client.step_retrying(direction).await?;
        self.watch(SETTLE).await?;
        let at = self.at()?;
        require(
            step.disposition == StepDisposition::Moved && at == landing,
            (
                "step", direction, "from", from, "expected", landing, "saw", step, at,
            ),
        )
    }

    /// The vocation cards: empty asks for the offer, one id chooses.
    async fn card(
        &mut self,
        payload: &[u8],
    ) -> TestResult<(CommandStatus, Option<card::Observation>)> {
        let reply = character_prep::command_unless_busy(
            &mut self.client,
            card::CAPABILITY_TUTORIAL_VOCATION_V1,
            card::COMMAND_TYPE_TUTORIAL_VOCATION,
            payload,
        )
        .await?;
        if character_prep::is_busy_refusal(reply.status, &reply.payload) {
            return Err(format!("vocation card {payload:?}: the server stayed busy").into());
        }
        Ok((reply.status, card::Observation::decode(&reply.payload)))
    }

    /// The offer and the cards that the client draws for it.
    async fn offer(&mut self, offered: bool, chosen: u8) -> TestResult<Vec<(u8, &'static str)>> {
        let (status, observation) = self.card(&[]).await?;
        let expected = card::Observation { offered, chosen };
        require(
            status == CommandStatus::Accepted && observation == Some(expected),
            (
                "vocation cards expected",
                expected,
                "saw",
                status,
                observation,
            ),
        )?;
        Ok(panel::choices(&panel::VocationPanel {
            selected: true,
            observation,
            ..panel::VocationPanel::default()
        }))
    }

    async fn card_refused(&mut self, id: u8) -> TestResult {
        let before = self.stats().await?.1;
        let (status, observation) = self.card(&[id]).await?;
        let after = self.stats().await?.1;
        require(
            status == CommandStatus::Rejected && after == before,
            (
                "card",
                id,
                "expected a refusal and vocation",
                before,
                "saw",
                status,
                observation,
                after,
            ),
        )
    }

    fn npc(&self, key: &str) -> TestResult<oteryn_world_bundle::npc::Npc> {
        self.map
            .npcs
            .npcs
            .iter()
            .find(|npc| npc.key == key)
            .cloned()
            .ok_or_else(|| format!("{key} has no place in the world").into())
    }

    /// Walk to an NPC and stand where it hears the player.
    async fn visit(&mut self, key: &str) -> TestResult<EntityRef> {
        let npc = self.npc(key)?;
        let here = self.at()?;
        let near = |at: TilePos| {
            npc.placements.iter().any(|p| {
                within(
                    at,
                    TilePos {
                        x: p.x,
                        y: p.y,
                        floor: p.floor,
                    },
                    3,
                )
            })
        };
        if !near(here) {
            self.walk_to(near, |_| true).await?;
        }
        npc_lookup::live_npc(&mut self.client, self.map.world, &npc).await
    }

    /// One line said to an NPC and its answer. A player may speak four lines each second.
    async fn talk(&mut self, actor: EntityRef, text: &str) -> TestResult<Vec<String>> {
        self.watch(Duration::from_millis(300)).await?;
        let sequence = full_row_a05::send_talk(
            &mut self.client,
            actor,
            text,
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Ok,
        )
        .await?;
        Ok(full_row_a05::conversation_after(&mut self.client, sequence)
            .await?
            .lines)
    }

    /// Every spoken line must get its Crystal answer; all wrong answers are reported together.
    async fn dialogue(&mut self, actor: EntityRef, lines: &[(&str, &str)]) -> TestResult {
        let mut wrong = Vec::new();
        for &(said, expected) in lines {
            match self.talk(actor, said).await {
                Ok(answer) if answer.iter().any(|line| plain(line) == plain(expected)) => {}
                answer => wrong.push(format!(
                    "said {said:?}: expected {expected:?}, heard {:?}",
                    answer.map_err(|error| error.to_string())
                )),
            }
        }
        require(wrong.is_empty(), wrong)
    }

    /// Greet, compare the greeting, and close the conversation again.
    async fn greeting(&mut self, key: &str, expected: &str) -> TestResult {
        let actor = self.visit(key).await?;
        let heard = self.dialogue(actor, &[("hi", expected)]).await;
        npc_lookup::say_goodbye(&mut self.client, actor).await?;
        heard
    }

    async fn self_look(&mut self) -> TestResult<String> {
        let view = self.client.world_entities().ok_or("no creature view")?;
        let own = view
            .iter()
            .find(|entry| &entry.entity.identity == view.own_identity())
            .ok_or("the player does not see itself")?
            .entity;
        let selection = item_look::ItemLookSelection { extended: true };
        let payload = item_look::encode_item_look_intent_for(
            item_look::ItemLookIntent {
                target: item_look::ItemLookTarget::Creature(own),
            },
            selection,
        )
        .map_err(|error| format!("self look: {error:?}"))?;
        let reply = self
            .client
            .session_mut()
            .settled_reply(
                item_look::ITEM_LOOK_CAPABILITY_ID.ok_or("no look capability")?,
                item_look::ITEM_LOOK_COMMAND_ID.ok_or("no look command")?,
                &payload,
            )
            .await?;
        match item_look::decode_item_look_result_for(&reply.payload, selection) {
            Ok(item_look::ItemLookResult::Text(text)) => Ok(text),
            other => Err(format!("self look: {:?} {other:?}", reply.status).into()),
        }
    }
}

fn reference(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A38");
    Box::pin(run(&mut steps, clients)).await;
    steps.finish("from-zero-to-the-mainland");
}

/// `start:len`; a journey needs about half an hour, so one job plays one.
fn batch() -> TestResult<std::ops::Range<usize>> {
    match std::env::var("OTERYN_E2E_ROW_PART") {
        Err(std::env::VarError::NotPresent) => {}
        Ok(part) if part == "0" => {}
        other => return Err(format!("OTERYN_E2E_ROW_PART: expected 0, saw {other:?}").into()),
    }
    let value = match std::env::var("OTERYN_E2E_A38_BATCH") {
        Err(std::env::VarError::NotPresent) => "0:1".to_owned(),
        value => value?,
    };
    let (start, length) = value
        .split_once(':')
        .ok_or("OTERYN_E2E_A38_BATCH: expected start:len")?;
    let (start, length): (usize, usize) = (start.parse()?, length.parse()?);
    let end = start.checked_add(length).ok_or("A38 batch too long")?;
    require(
        length > 0 && end <= VOCATIONS.len() + 1,
        ("OTERYN_E2E_A38_BATCH expected journeys 0..6, saw", &value),
    )?;
    Ok(start..end)
}

async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(batch) = steps.check("batch", 1, async { batch() }).await else {
        return;
    };
    let Some(map) = steps
        .check("map", 120, async {
            let served = served_walk(&std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?)?;
            Ok(Map {
                world: full_e2ef7::qualification_world(clients)?,
                npcs: served.npcs,
                spawns: served.spawns,
            })
        })
        .await
    else {
        return;
    };
    for journey in batch {
        let vocation = VOCATIONS.get(journey);
        let account = vocation.map_or(SEAGULL_ACCOUNT, |vocation| vocation.account);
        evidence(&format!(
            "A38_JOURNEY index={journey} vocation={}",
            vocation.map_or("none-seagull", |vocation| vocation.name)
        ));
        let Some((accounts, characters)) = steps
            .check(
                "new-player",
                60,
                character_prep::dedicated_slots(clients, &[(0, account)]),
            )
            .await
        else {
            continue;
        };
        let clients = &SeamClients {
            accounts: &accounts,
            characters: &characters,
            ..*clients
        };
        if steps
            .check("vocationless-seed", 60, without_vocation(clients))
            .await
            .is_none()
        {
            continue;
        }
        let Some(client) = steps
            .check("first-login", 90, connect_character(clients, 0xa3, 0))
            .await
        else {
            continue;
        };
        let mut game = Game {
            clients,
            map: &map,
            client,
            log: Log::default(),
        };
        if !Box::pin(islet(steps, &mut game)).await {
            continue;
        }
        if let Some(vocation) = vocation {
            if Box::pin(choose(steps, &mut game, vocation)).await {
                Box::pin(more::island(steps, &mut game, vocation)).await;
            }
        } else {
            Box::pin(more::seagull(steps, &mut game)).await;
        }
        steps.check("last-logout", 100, game.leave()).await;
    }
}

/// The qualification Platform creates every character with a vocation. Take it from a character
/// that never played, as `bootstrap intent version 5` without a vocation would have stored it
/// (docs/contracts/OTERYN_GAME_CHARACTER_VOCATIONLESS_CREATION_V1_PROPOSAL.md; the binding is that
/// of character_authority/creation_integrity.rs:22-36, tag 3 and no vocation at the end).
async fn without_vocation(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        ROW,
        "a created character without a vocation",
        "the pinned Platform of the qualification stack creates only characters with a vocation",
    );
    wait_character_released(clients, 0).await?;
    let character = clients.characters[0].as_slice();
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let played: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_last_positions
                       WHERE character_id=encode($1,'hex')::uuid)
             OR EXISTS(SELECT 1 FROM game_character_starter_grants
                       WHERE character_id=encode($1,'hex')::uuid)",
    )
    .bind(character)
    .fetch_one(&mut *tx)
    .await?;
    if played {
        return Err("the account's character has already played; A38 needs a new one".into());
    }
    let mut written = Vec::new();
    for statement in [
        "UPDATE game_character_operation_receipts o
         SET command_binding=(CASE WHEN r.sex IS NULL THEN '\\x02'::bytea ELSE '\\x03'::bytea END)
                 || substring(o.command_binding FROM 2 FOR
                     octet_length(o.command_binding)-2-octet_length(r.creation_vocation)),
             intent_contract_version=5
         FROM game_character_roots r
         WHERE o.character_id=encode($1,'hex')::uuid AND r.character_id=o.character_id
           AND r.creation_vocation IS NOT NULL AND get_byte(o.command_binding,0)=4",
        "UPDATE game_character_roots SET creation_vocation=NULL
         WHERE character_id=encode($1,'hex')::uuid AND creation_vocation IS NOT NULL",
        "UPDATE game_character_bootstrap_intent_floors f SET intent_binding=o.command_binding
         FROM game_character_operation_receipts o
         WHERE o.character_id=encode($1,'hex')::uuid AND f.issuer_decision_id=o.issuer_decision_id
           AND f.source_revision=o.intent_source_revision",
        "DELETE FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid",
        "DELETE FROM game_character_creation_progression
         WHERE character_id=encode($1,'hex')::uuid",
        "DELETE FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid",
    ] {
        written.push(
            sqlx::query(statement)
                .bind(character)
                .execute(&mut *tx)
                .await?
                .rows_affected(),
        );
    }
    if !written.starts_with(&[1, 1]) {
        return Err(format!("vocationless seed wrote receipt and root rows {written:?}").into());
    }
    tx.commit().await?;
    Ok(())
}

/// The islet: first entry, hole, forcefield. `false` when nothing after it can be played.
async fn islet(steps: &mut Steps, game: &mut Game<'_>) -> bool {
    const AFTER: &[&str] = &[
        "entry-statistics",
        "entry-look",
        "entry-capacity",
        "entry-items",
        "entry-no-cards",
        "hole-pushes-back",
        "relog-after-creation",
        "forcefield",
        "forcefield-hint",
    ];
    if steps
        .check("entry-tile", 15, async {
            game.watch(SETTLE).await?;
            game.require_at(ISLET)
        })
        .await
        .is_none()
    {
        steps.blocked(
            AFTER,
            "the seeded vocationless character at the islet temple, which needs the node to start there",
        );
        return false;
    }
    // Level 1 has 150 health and 55 mana (Crystal data/XML/vocations.xml, vocation 0).
    steps
        .check("entry-statistics", 15, async {
            let (stats, vocation) = game.stats().await?;
            let vitals = game.vitals()?;
            require(
                stats.level == 1
                    && stats.experience == 0
                    && vocation == vocation_id("none")
                    && (vitals.health, vitals.max_health) == (150, 150)
                    && (vitals.mana, vitals.max_mana) == (55, 55),
                (
                    "expected level 1, none, 150/150, 55/55, saw",
                    stats,
                    vocation,
                    vitals,
                ),
            )
        })
        .await;
    // player.cpp getDescription: "You have no vocation." The Oteryn look names the vocation in
    // brackets (full_e2ef6.rs assert_build), so a player without one must not show another.
    steps
        .check("entry-look", 15, async {
            let text = game.self_look().await?;
            require(
                text.starts_with("You see yourself (Level 1")
                    && VOCATIONS.iter().all(|other| !text.contains(other.name)),
                ("expected a level 1 look without a vocation, saw", text),
            )
        })
        .await;
    // D1230l: 600 oz at level 2 and 20 oz for each level; 580 oz at level 1. Hundredths here.
    steps
        .check("entry-capacity", 5, async {
            let shown = game.log.capacity;
            require(
                shown.is_some_and(|(all, free)| all == 58_000 && free > 0 && free < all),
                (
                    "expected capacity 58000 with the backpack weighed, saw",
                    shown,
                ),
            )
        })
        .await;
    // content/starter/first-items.json: the backpack with rope and shovel; nothing is worn.
    steps
        .check("entry-items", 5, async {
            starter_inventory::check_starter(
                game.client.inventory().ok_or("the client shows no items")?,
                &starter_inventory::StarterLoadout {
                    backpack: reference(2854)?,
                    entries: vec![(reference(3003)?, 1), (reference(3457)?, 1)],
                    equipment: Vec::new(),
                },
            )
        })
        .await;
    // The cards open behind the forcefield (newhaven/movement_select_vocation.lua:29).
    steps
        .check("entry-no-cards", 20, async {
            let cards = game.offer(false, 0).await?;
            require(
                cards.is_empty(),
                ("no card expected on the islet, saw", cards),
            )?;
            game.card_refused(1).await
        })
        .await;
    // newhaven/movement_init_newhaven.lua:9-16
    steps
        .check("hole-pushes-back", 15, async {
            const TEXT: &str = "I should not climb down again but rather venture forth.";
            game.fresh();
            let step = game.client.step_retrying(StepDirection::West).await?;
            game.watch(SETTLE).await?;
            game.require_at(ISLET)?;
            require(
                game.log.shown() == [TEXT],
                ("hole expected once", TEXT, "saw", step, &game.log),
            )
        })
        .await;
    steps
        .check("relog-after-creation", 120, async {
            game.relog().await?;
            game.require_at(ISLET)
        })
        .await;
    let crossed = steps
        .check("forcefield", 40, async {
            game.walk_to(|at| at == pos(32537, 32514), |at| at != pos(32533, 32513))
                .await?;
            game.fresh();
            game.cross(StepDirection::East, ARRIVAL).await
        })
        .await;
    if crossed.is_none() {
        steps.blocked(&["forcefield-hint"], "forcefield");
        return false;
    }
    // movement_select_vocation.lua:29-30, sendTutorial(2).
    steps
        .check("forcefield-hint", 1, async {
            require(
                game.log.hints() == [2]
                    && game.log.shown()
                        == ["Tutorial: choose your vocation to begin your adventure."],
                ("expected hint 2 once, saw", &game.log),
            )
        })
        .await;
    true
}

/// The vocation card, its values and its kit.
async fn choose(steps: &mut Steps, game: &mut Game<'_>, vocation: &Vocation) -> bool {
    steps
        .check("cards", 15, async {
            let cards = game.offer(true, 0).await?;
            require(
                cards
                    == [
                        (1, "Knight"),
                        (2, "Sorcerer"),
                        (3, "Druid"),
                        (4, "Paladin"),
                        (5, "Monk"),
                    ],
                ("expected five vocation cards, saw", cards),
            )
        })
        .await;
    steps
        .check("unknown-card", 15, async {
            game.card_refused(6).await?;
            game.offer(true, 0).await.map(drop)
        })
        .await;
    let chosen = steps
        .check("vocation-choice", 20, async {
            game.fresh();
            let (status, observation) = game.card(&[vocation.card]).await?;
            game.watch(Duration::from_secs(3)).await?;
            let expected = card::Observation {
                offered: false,
                chosen: vocation.card,
            };
            require(
                status == CommandStatus::Accepted && observation == Some(expected),
                ("choice expected", expected, "saw", status, observation),
            )
        })
        .await;
    if chosen.is_none() {
        steps.blocked(
            &[
                "vocation-values",
                "vocation-capacity",
                "vocation-kit",
                "vocation-kit-text",
                "second-choice",
                "relog-after-vocation",
            ],
            "vocation-choice",
        );
        return false;
    }
    // All vocations keep the level-1 values until level 8 (Crystal data/XML/vocations.xml).
    steps
        .check("vocation-values", 15, async {
            let (stats, id) = game.stats().await?;
            let vitals = game.vitals()?;
            let look = game.self_look().await?;
            require(
                (stats.level, stats.experience) == (1, 0)
                    && id == vocation_id(vocation.name)
                    && (vitals.health, vitals.max_health) == (150, 150)
                    && (vitals.mana, vitals.max_mana) == (55, 55)
                    && look == format!("You see yourself (Level 1, {}).", vocation.name),
                ("expected", vocation.name, "saw", stats, id, vitals, look),
            )
        })
        .await;
    // D1199: the reference 400 oz and 200 oz more at level 1.
    steps
        .check("vocation-capacity", 1, async {
            let shown = game.log.capacity;
            require(
                shown.is_some_and(|(all, free)| all == 60_000 && free < all),
                ("expected capacity 60000 after the choice, saw", shown),
            )
        })
        .await;
    // content/starter/first-items.json, Crystal Newhaven.giveStarterItems.
    steps
        .check("vocation-kit", 5, async {
            let index = provisioning::item_index()?;
            starter_inventory::check_starter(
                game.client.inventory().ok_or("the client shows no items")?,
                &starter_inventory::newhaven_loadout(vocation.name, |id| {
                    provisioning::item_reference(&index, id)
                })?,
            )
        })
        .await;
    // docs/agents/evidence/newhaven/tutorial-audit-2026-10-19.md:249, from the same Crystal code.
    steps
        .check("vocation-kit-text", 1, async {
            require(
                game.log.says("You received your starter equipment."),
                ("expected the starter equipment text, saw", &game.log),
            )
        })
        .await;
    steps
        .check("second-choice", 20, async {
            let cards = game.offer(false, vocation.card).await?;
            require(cards.is_empty(), ("no second card expected, saw", cards))?;
            game.card_refused(vocation.card % 5 + 1).await
        })
        .await;
    steps.check("relog-after-vocation", 120, game.relog()).await;
    true
}
