//! A35 part 0. Window operations that change something: stash, quick loot,
//! inspection, VIP consent, Task Board, and what an observer sees of a kill.
use super::*;
use oteryn_dev_client::client_runtime::task_board::decode_full_reply;
use oteryn_gameplay_quests::quest::task_board as board_tracks;
use oteryn_protocol_oteryn::{
    charm_progression::{
        CharmProgressionAction, CharmProgressionOutcome, CharmProgressionReply,
        CharmRemoveDisposition,
    },
    highscores_catalogue as scores, inspection,
    presentation::PresentationValueKind as Kind,
    quick_loot::{
        self as loot, QuickLootAction, QuickLootCategory, QuickLootFilterMode, QuickLootRecipient,
        QuickLootRequest,
    },
    raid_schedule as raid,
    stash::{self, StashAction, StashIntent, StashOutcome, StashReply},
    task_board as board,
    vip::{self, Operation},
};

const ROW: &str = "A35.full";
const HEALTH_POTION: u32 = 266;
const MANA_POTION: u32 = 268;
/// Not stowable: it is no stackable ware.
const KEPT: u32 = SHOVEL;
/// 300 for the second list slot and 10 to clear a race.
const POINTS: i64 = 310;
/// items.xml:6192-6214: the pools that blood leaves and their decay stages.
const POOLS: [u32; 6] = [2886, 2887, 2888, 2889, 2890, 2891];

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "two level 100 knights, potions, a shovel, 310 bounty points",
        "the windows need goods and points that take days to earn",
    );
    let ready = steps
        .check("window-players", 260, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let (accounts, characters) = prep::dedicated_slots(
                clients,
                &[(0, "NODE_BOOT_C10_ACCOUNT"), (1, "NODE_BOOT_W16_ACCOUNT")],
            )
            .await?;
            let scope = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            for slot in [0, 1] {
                prep::prepare_build(scope, slot, 100, "knight").await?;
            }
            // One admission may be given at most 100 pieces.
            kit(scope, 0, &[(HEALTH_POTION, 100)]).await?;
            let goods = [(HEALTH_POTION, 50), (MANA_POTION, 20), (KEPT, 1)];
            kit(scope, 0, &goods).await?;
            prep::seed_quest_track(
                scope,
                0,
                board_tracks::QUEST,
                board_tracks::BOUNTY_POINTS,
                POINTS,
            )
            .await?;
            let centre = square(world, prep::home_temple(scope, 0, world).await?, true)?;
            let p = pair(scope, centre, beside(centre, 1)?).await?;
            Ok((p, accounts, characters, world))
        })
        .await;
    let Some((mut p, accounts, characters, world)) = ready else {
        steps.blocked(
            &[
                "inspect-player",
                "vip-consent",
                "bounty-lists",
                "charm-remove",
                "raid-notices",
                "battleye-worlds",
                "loot-filter",
                "loot-containers",
                "filter-after-relog",
                "stow",
                "kill-seen",
            ],
            "window-players",
        );
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    steps.check("inspect-player", 40, inspect(&mut p)).await;
    steps.check("vip-consent", 60, consent(&mut p)).await;
    steps
        .check("bounty-lists", 60, keep_alive(&mut p.b, bounty(&mut p.a)))
        .await;
    steps
        .check("raid-notices", 20, keep_alive(&mut p.b, raids(&mut p.a)))
        .await;
    steps
        .check(
            "battleye-worlds",
            15,
            keep_alive(&mut p.b, battleye(&mut p.a, scope.world)),
        )
        .await;
    steps
        .check("loot-filter", 30, keep_alive(&mut p.b, filter(&mut p.a)))
        .await;
    steps
        .check(
            "loot-containers",
            30,
            keep_alive(&mut p.b, containers(&mut p.a)),
        )
        .await;
    steps
        .check("kill-seen", 200, Box::pin(kill(&mut p, world)))
        .await;
    if steps.check("window-logout", 90, p.leave()).await.is_none() {
        steps.blocked(
            &["filter-after-relog", "stow", "charm-remove"],
            "window-logout",
        );
        return;
    }
    steps
        .check("filter-after-relog", 60, async {
            let mut c = connect_character(scope, 0x3a, 0).await?;
            let kept = saved(&mut c);
            harness_support::seed_logout(&mut c).await?;
            let (skip, accept, mode) = kept?;
            let mana = item(MANA_POTION)?.get();
            require(
                skip == BTreeSet::from([mana])
                    && accept.is_empty()
                    && mode == QuickLootFilterMode::Accept,
                (
                    "saved filters expected: skip mana potion, accept nothing, mode Accept",
                    mana,
                    skip,
                    accept,
                    mode,
                ),
            )
        })
        .await;
    steps.check("stow", 150, Box::pin(stow(scope, world))).await;
    steps
        .check("charm-remove", 120, Box::pin(charm(scope)))
        .await;
}

fn item(id: u32) -> TestResult<std::num::NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

/// protocolgame.cpp asks the inspected player first; only a granted viewer
/// sees the worn things, and a revoked one sees nothing again.
async fn inspect(p: &mut Pair) -> TestResult {
    use inspection::Request;
    let (viewer, owner) = (own_actor(&p.a)?, own_actor(&p.b)?);
    let right = |action, target| Request::Permission {
        action,
        target: Some(target),
    };
    let before = look(&mut p.a, Request::Player(owner)).await?;
    let asked = look(&mut p.a, right(1, owner)).await?;
    let poll = Request::Permission {
        action: 6,
        target: None,
    };
    let waiting = look(&mut p.b, poll).await?;
    let granted = look(&mut p.b, right(2, viewer)).await?;
    p.rest(Duration::from_millis(1100)).await?;
    let open = look(&mut p.a, Request::Player(owner)).await?;
    let revoked = look(&mut p.b, right(3, viewer)).await?;
    p.rest(Duration::from_millis(1100)).await?;
    let after = look(&mut p.a, Request::Player(owner)).await?;
    // 6 permission denied, 7 request queued, 8 acknowledged, 1 success.
    let states = [
        before.status,
        asked.status,
        granted.status,
        open.status,
        revoked.status,
        after.status,
    ];
    require(
        states == [6, 7, 8, 1, 8, 6] && waiting.requests == [viewer],
        (
            "inspection expected denied, queued, granted, shown, revoked, denied = 6,7,8,1,8,6 and one waiting viewer",
            states,
            waiting,
        ),
    )?;
    let worn: BTreeSet<u32> =
        p.b.inventory()
            .ok_or("expected own inventory, none")?
            .equipment
            .iter()
            .map(|slot| slot.item.item_definition_ref.get())
            .collect();
    let shown: BTreeSet<u32> = open.items.iter().map(|i| i.definition_ref).collect();
    require(
        !shown.is_empty()
            && shown.is_superset(&worn)
            && before.items.is_empty()
            && after.items.is_empty(),
        (
            "inspection expected all worn things, only while granted",
            worn,
            open,
        ),
    )
}

async fn look(c: &mut Client, request: inspection::Request) -> TestResult<inspection::Reply> {
    let payload =
        inspection::encode_request(request).map_err(|e| format!("inspection request: {e:?}"))?;
    let reply = prep::command_unless_busy(
        c,
        inspection::CAPABILITY_INSPECTION_V1,
        inspection::COMMAND_TYPE_INSPECTION,
        &payload,
    )
    .await?;
    inspection::decode_reply(&reply.payload)
        .map_err(|e| format!("inspection answer {reply:?}: {e:?}").into())
}

async fn friend(
    c: &mut Client,
    operation: Operation,
    number: u64,
    text: &str,
) -> TestResult<vip::ResultView> {
    let request = vip::Request {
        operation,
        number,
        text: text.to_owned(),
        icon: 0,
        notify: false,
        groups: Vec::new(),
    };
    let (kind, payload) =
        vip::encode_request(&request).map_err(|e| format!("VIP request: {e:?}"))?;
    let reply = prep::command_unless_busy(c, vip::CAPABILITY_VIP_V1, kind, &payload).await?;
    let result = vip::decode_result(&reply.payload).map_err(|e| format!("VIP answer: {e:?}"))?;
    require(
        reply.status == CommandStatus::Accepted && result.code == 1,
        (
            "VIP operation expected Accepted, code 1",
            operation,
            &result,
        ),
    )?;
    Ok(result)
}

/// The waiting question of `name` in this player's VIP window.
async fn question(c: &mut Client, name: &str) -> TestResult<Option<u64>> {
    let list = friend(c, Operation::Query, 0, "").await?;
    let view: serde_json::Value = serde_json::from_str(&list.view)?;
    Ok(view["consents"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["name"].as_str() == Some(name))
        .and_then(|entry| entry["handle"].as_u64()))
}

/// The asked player refuses the presence question; nothing stays in the window.
async fn consent(p: &mut Pair) -> TestResult {
    let (asker, asked) = (own_name(&p.a)?, own_name(&p.b)?);
    let entry = friend(&mut p.a, Operation::Add, 0, &asked).await?.number;
    let waiting = question(&mut p.b, &asker)
        .await?
        .ok_or("VIP question expected at the asked player, none")?;
    friend(&mut p.b, Operation::Reject, waiting, "").await?;
    let left = question(&mut p.b, &asker).await?;
    let presence =
        p.a.session_mut()
            .vip_presence()
            .and_then(|batch| batch.entries.into_iter().find(|e| e.entry == entry))
            .map(|e| format!("{:?}", e.status));
    friend(&mut p.a, Operation::Remove, entry, "").await?;
    require(
        left.is_none() && presence.as_deref().is_none_or(|s| s == "Unconfirmed"),
        (
            "refused VIP question expected gone and presence still unconfirmed",
            left,
            presence,
        ),
    )
}

async fn task(
    c: &mut Client,
    action: u8,
    selection: u16,
    race: &str,
) -> TestResult<board::full::Reply> {
    let payload = board::full::encode_request(&board::full::Request {
        action,
        selection,
        race: race.to_owned(),
    })
    .map_err(|e| format!("Task Board request: {e:?}"))?;
    let reply = prep::command_unless_busy(
        c,
        board::CAPABILITY_TASK_BOARD_V1,
        board::COMMAND_TYPE_TASK_BOARD,
        &payload,
    )
    .await?;
    decode_full_reply(&reply.payload, c.selected_capabilities())
        .map_err(|e| format!("Task Board answer {:?}: {e:?}", reply.status).into())
}

/// game.cpp:10061-10115: difficulty, a paid second list slot, preferred and
/// unwanted creatures, and the paid removal of one.
async fn bounty(c: &mut Client) -> TestResult {
    let open = task(c, 7, 0, "").await?;
    let race = open
        .bounty
        .offers
        .first()
        .ok_or("expected bounty offers, none")?
        .race
        .clone();
    let harder = task(c, 10, 1, "").await?;
    require(
        open.refusal == 0
            && harder.refusal == 0
            && harder.bounty.difficulty == 1
            && harder.bounty_points == 310,
        ("bounty difficulty expected 1 for no points", &harder),
    )?;
    let locked = task(c, 13, 1, &race).await?;
    require(
        locked.refusal != 0 && locked.bounty.lists == harder.bounty.lists,
        (
            "locked list slot expected a refusal without a change",
            &locked,
        ),
    )?;
    let unlocked = task(c, 15, 0, "").await?;
    let slots: Vec<_> = unlocked.bounty.lists.iter().map(|l| l.unlocked).collect();
    require(
        unlocked.refusal == 0
            && unlocked.bounty_points == 10
            && slots == [true, true, false, false, false],
        ("second list slot expected for 300 points", slots, &unlocked),
    )?;
    let poor = task(c, 15, 0, "").await?;
    require(
        poor.refusal != 0 && poor.bounty_points == 10 && poor.bounty.lists == unlocked.bounty.lists,
        ("third list slot expected a refusal with 10 points", &poor),
    )?;
    let wanted = task(c, 13, 1, &race).await?;
    let unwanted = task(c, 14, 0, &race).await?;
    let state = |r: &board::full::Reply| {
        let lists = &r.bounty.lists;
        (
            lists.get(1).map(|l| l.preferred.clone()),
            lists.first().map(|l| l.unwanted.clone()),
            r.bounty_points,
        )
    };
    require(
        wanted.refusal == 0
            && unwanted.refusal == 0
            && state(&unwanted) == (Some(race.clone()), Some(race.clone()), 10),
        (
            "preferred and unwanted race expected free",
            &race,
            &unwanted,
        ),
    )?;
    let cleared = task(c, 13, 1, "").await?;
    let fresh = task(c, 4, 0, "").await?;
    require(
        cleared.refusal == 0
            && state(&cleared) == (Some(String::new()), Some(race.clone()), 0)
            && state(&fresh) == state(&cleared),
        (
            "removed race expected for 10 points",
            &race,
            &cleared,
            &fresh,
        ),
    )
}

/// iobestiary.cpp sendBuyCharmRune: taking an assigned charm back costs 100
/// gold a level; then the first full reset is free and returns all points.
async fn charm(clients: &SeamClients<'_>) -> TestResult {
    use CharmProgressionAction::{Assign, Query, Remove, ResetAll, Unlock};
    full_row_p01::charm_fixture::seed(clients, true).await?;
    full_row_e06::deposit_bank_gold(clients, 1, ROW, 20_000).await?;
    let mut c = connect_character(clients, 0x3c, 1).await?;
    let (_, _, start) = client_row_p01::charm_command(&mut c, &Query).await?;
    let charm = start
        .charms
        .charms
        .iter()
        .find(|s| s.unlocked_stage == 0 && s.next_stage_cost == 400)
        .ok_or("expected a locked charm for 400 points, none")?
        .charm;
    let race = start
        .bestiary
        .iter()
        .find(|r| r.is_complete())
        .ok_or("expected a complete Bestiary entry, none")?
        .race;
    let state = |reply: &CharmProgressionReply| {
        reply
            .charms
            .charms
            .iter()
            .find(|s| s.charm == charm)
            .map(|s| (s.unlocked_stage, s.assigned_race))
    };
    let expected_stage = 0;
    for action in [
        Unlock {
            charm,
            expected_stage,
        },
        Assign { charm, race },
    ] {
        client_row_p01::charm_command(&mut c, &action).await?;
    }
    let (_, _, held) = client_row_p01::charm_command(&mut c, &Query).await?;
    let gold = npc_sweep::balances(&mut c).await?;
    let (_, _, removed) = client_row_p01::charm_command(&mut c, &Remove { charm }).await?;
    let (_, _, again) = client_row_p01::charm_command(&mut c, &Remove { charm }).await?;
    let paid = npc_sweep::balances(&mut c).await?;
    let (_, _, reset) = client_row_p01::charm_command(&mut c, &ResetAll).await?;
    let last = npc_sweep::balances(&mut c).await?;
    harness_support::seed_logout(&mut c).await?;
    let money = [gold, paid, last].map(|b| b.bank_gold + b.carried_gold);
    require(
        state(&held) == Some((1, Some(race)))
            && removed.outcome == CharmProgressionOutcome::Remove(CharmRemoveDisposition::Removed)
            && removed.fee_gold == 10_000
            && state(&removed) == Some((1, None))
            && money[0] == money[1] + 10_000,
        (
            "assigned charm expected back for 10000 gold at level 100",
            state(&held),
            &removed.outcome,
            removed.fee_gold,
            state(&removed),
            money,
        ),
    )?;
    require(
        again.outcome == CharmProgressionOutcome::Remove(CharmRemoveDisposition::NotAssigned)
            && again.fee_gold == 0,
        (
            "second removal expected NotAssigned for nothing",
            &again.outcome,
            again.fee_gold,
        ),
    )?;
    require(
        reset.outcome == CharmProgressionOutcome::ResetAll(CharmRemoveDisposition::Removed)
            && reset.fee_gold == 0
            && money[1] == money[2]
            && state(&reset) == Some((0, None))
            && reset.charms.charm_points_available == start.charms.charm_points_available,
        (
            "first full reset expected free with all points back",
            &reset.outcome,
            reset.fee_gold,
            money,
            state(&reset),
            reset.charms.charm_points_available,
        ),
    )
}

/// Subscribe twice, acknowledge a notice nobody sent, and unsubscribe.
async fn raids(c: &mut Client) -> TestResult {
    let mut answers = Vec::new();
    for (command, payload) in [
        (raid::COMMAND_TYPE_RAID_SUBSCRIBE, vec![1]),
        (raid::COMMAND_TYPE_RAID_SUBSCRIBE, vec![1]),
        (
            raid::COMMAND_TYPE_RAID_NOTICE_ACK,
            u64::MAX.to_be_bytes().to_vec(),
        ),
        (raid::COMMAND_TYPE_RAID_SUBSCRIBE, vec![0]),
    ] {
        let reply =
            prep::command_unless_busy(c, raid::CAPABILITY_RAID_SCHEDULE_V1, command, &payload)
                .await?;
        answers.push((command, reply.status, reply.payload));
    }
    require(
        answers
            .iter()
            .all(|(_, status, _)| *status == CommandStatus::Accepted)
            && answers
                .get(2)
                .is_some_and(|(_, _, payload)| *payload == [0]),
        (
            "raid subscription expected Accepted, the unknown notice not acknowledged",
            answers,
        ),
    )
}

async fn battleye(c: &mut Client, world: [u8; 16]) -> TestResult {
    let reply = full_row_a10::accepted(
        c,
        scores::CAPABILITY_BATTLEYE,
        scores::COMMAND_BATTLEYE_CATALOGUE,
        &[],
    )
    .await?;
    let worlds =
        scores::decode_battleye_catalogue(&reply).map_err(|e| format!("BattlEye list: {e:?}"))?;
    require(
        worlds.iter().any(|w| *w.entry.world.as_bytes() == world),
        ("BattlEye filter expected this world", worlds),
    )
}

fn request(action: QuickLootAction) -> QuickLootRequest {
    QuickLootRequest {
        action,
        corpse: None,
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    }
}

/// player.cpp quick loot lists: two things on the skip list, one removed again;
/// the accept list is filled, emptied and stays the active one.
async fn filter(c: &mut Client) -> TestResult {
    use QuickLootAction::{FilterAdd, FilterClear, FilterRemove, FilterSelect};
    use QuickLootFilterMode::{Accept, Skip};
    let (health, mana) = (item(HEALTH_POTION)?.get(), item(MANA_POTION)?.get());
    for (action, mode, reference) in [
        (FilterAdd, Skip, Some(health)),
        (FilterAdd, Skip, Some(mana)),
        (FilterRemove, Skip, Some(health)),
        (FilterAdd, Accept, Some(health)),
        (FilterClear, Accept, None),
        (FilterSelect, Accept, None),
    ] {
        let asked = QuickLootRequest {
            filter_mode: Some(mode),
            filter_definition_ref: reference,
            ..request(action)
        };
        full_row_a10::accepted(
            c,
            loot::CAPABILITY_QUICK_LOOT_V1,
            loot::COMMAND_TYPE_QUICK_LOOT,
            &loot::encode_quick_loot_request(&asked)
                .map_err(|e| format!("filter request {asked:?}: {e:?}"))?,
        )
        .await?;
    }
    Ok(())
}

/// The filters this login was given: skip list, accept list, active list.
fn saved(c: &mut Client) -> TestResult<(BTreeSet<u32>, BTreeSet<u32>, QuickLootFilterMode)> {
    let snapshot = c
        .session_mut()
        .gated_snapshot(loot::STATE_DOMAIN_QUICK_LOOT)
        .ok_or("expected the saved quick loot filters at login, none")?;
    let filters = loot::decode_quick_loot_filter_snapshot(&snapshot.payload)
        .map_err(|e| format!("quick loot filters: {e:?}"))?;
    Ok((
        filters.skipped_definition_refs,
        filters.accepted_definition_refs,
        filters.active_mode,
    ))
}

async fn place(c: &mut Client, asked: QuickLootRequest) -> TestResult<Vec<u8>> {
    full_row_a10::accepted(
        c,
        loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
        asked.action.command_type(),
        &loot::encode_quick_loot_request(&asked)
            .map_err(|e| format!("container request {asked:?}: {e:?}"))?,
    )
    .await
}

/// One category for looting and one for obtaining, both taken back.
async fn containers(c: &mut Client) -> TestResult {
    use QuickLootAction::{
        AssignLoot, AssignObtain, ReviewDestinations, UnassignLoot, UnassignObtain,
    };
    let (gold, food) = (QuickLootCategory::Gold, QuickLootCategory::Food);
    let mut views = Vec::new();
    for (action, category, recipient) in [
        (AssignLoot, gold, Some(QuickLootRecipient::MainContainer)),
        (AssignObtain, food, Some(QuickLootRecipient::MainContainer)),
        (UnassignLoot, gold, None),
        (UnassignObtain, food, None),
    ] {
        let asked = QuickLootRequest {
            category: Some(category),
            recipient,
            ..request(action)
        };
        place(c, asked).await?;
        let bytes = place(c, request(ReviewDestinations)).await?;
        let view = loot::decode_quick_loot_destinations(&bytes)
            .map_err(|e| format!("container list: {e:?}"))?;
        let has = |rows: &[loot::QuickLootDestination], category| {
            rows.iter().any(|r| r.category == Some(category))
        };
        views.push((has(&view.loot, gold), has(&view.obtain, food)));
    }
    require(
        views == [(true, false), (true, true), (false, true), (false, false)],
        (
            "gold loot and food obtain container expected set one after the other, then taken back",
            views,
        ),
    )
}

/// This player sees blood on the floor at `at`.
fn blood(c: &mut Client, at: TilePos) -> bool {
    c.session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
        .filter(|t| tile(t.position).ok() == Some(at))
        .flat_map(|t| t.items)
        .any(|i| POOLS.contains(&u32::from(i.appearance_id)))
}

/// game.cpp:7416-7424 and player.cpp:3641-3655: blood on the floor and the
/// experience number over the hunter, both also for the watcher.
async fn kill(p: &mut Pair, world: &'static BundleWorld) -> TestResult {
    let rat = "oteryn:creature.rat";
    let prey = keep_alive(
        &mut p.b,
        full_row_p05::spawn_beside(&mut p.a, world, rat, ROW),
    )
    .await?;
    let at = here(&p.a)?;
    let path = route(world, here(&p.b)?, |q| {
        q.floor == at.floor && (2..=3).contains(&q.x.abs_diff(at.x).max(q.y.abs_diff(at.y)))
    })
    .ok_or("expected a way for the watcher, none")?;
    keep_alive(&mut p.a, walk(&mut p.b, world, &path)).await?;
    let mut fell = tile(prey.position)?;
    let mut seen = (Seen::start(&mut p.a), Seen::start(&mut p.b));
    let answer = full_row_a18::attack(&mut p.a, Some(&prey.entity)).await?;
    let limit = Instant::now() + Duration::from_secs(30);
    let time = Duration::from_millis(250);
    while let Some(now) = full_row_a18::position_of(&p.a, prey.entity)
        && Instant::now() < limit
    {
        fell = now;
        let (a, b) = tokio::join!(seen.0.watch(&mut p.a, time), seen.1.watch(&mut p.b, time));
        a?;
        b?;
    }
    let (a, b) = tokio::join!(
        seen.0.watch(&mut p.a, SETTLE),
        seen.1.watch(&mut p.b, SETTLE)
    );
    a?;
    b?;
    let splash = (blood(&mut p.a, fell), blood(&mut p.b, fell));
    let gained = |s: &Seen, wanted: Kind| {
        s.values
            .iter()
            .find(|(kind, _, _)| *kind == wanted)
            .map(|(_, n, _)| *n)
    };
    let numbers = (
        gained(&seen.0, Kind::Experience),
        gained(&seen.1, Kind::ExperienceOthers),
    );
    require(
        splash == (true, true),
        (
            "blood expected for both where the rat died",
            fell,
            answer,
            splash,
        ),
    )?;
    require(
        numbers.0.is_some() && numbers.0 == numbers.1,
        (
            "the same experience number expected for hunter and watcher",
            numbers,
            seen,
        ),
    )
}

async fn put_away(
    c: &mut Client,
    action: StashAction,
    expected: StashOutcome,
) -> TestResult<StashReply> {
    let payload = stash::encode_stash_intent(StashIntent { page: 0, action })
        .map_err(|e| format!("stash request: {e:?}"))?;
    let reply = prep::command_unless_busy(
        c,
        stash::CAPABILITY_STASH_V1,
        stash::COMMAND_TYPE_STASH_INTENT,
        &payload,
    )
    .await?;
    let answer = c.session_mut().decode_stash_reply(&reply.payload)?;
    require(
        answer.outcome == expected,
        ("stash expected", action, expected, &answer),
    )?;
    Ok(answer)
}

fn stored(reply: &StashReply, id: u32) -> u32 {
    let key = format!("oteryn:item.tibia.i{id}");
    reply
        .rows
        .iter()
        .filter(|r| r.definition_key == key)
        .map(|r| r.quantity)
        .sum()
}

/// player.cpp:9551-9637: "stow all items of this type" takes both stacks of
/// 100 and 50; "stow container's content" takes the wares and leaves the rest.
async fn stow(clients: &SeamClients<'_>, world: &'static BundleWorld) -> TestResult {
    let mut c = connect_character(clients, 0x3b, 0).await?;
    full_row_a12::at_locker(&mut c, world, None).await?;
    let start = put_away(&mut c, StashAction::Browse, StashOutcome::Opened).await?;
    let bag = carried(&c)?;
    let stack = handle(&c, HEALTH_POTION)?;
    let all = put_away(
        &mut c,
        StashAction::StowMatching(stack),
        StashOutcome::Committed,
    )
    .await?;
    await_carried(
        &mut c,
        "stow-matching",
        &changed(&bag, &[(HEALTH_POTION, -150)])?,
    )
    .await?;
    // Crystal answers an empty selection with a text, never with success.
    let shovel = handle(&c, KEPT)?;
    put_away(&mut c, StashAction::Stow(shovel), StashOutcome::Unsupported).await?;
    let backpack = c
        .inventory()
        .and_then(|i| i.main_backpack)
        .ok_or("expected a worn backpack, none")?
        .handle;
    let rest = put_away(
        &mut c,
        StashAction::StowContents(backpack),
        StashOutcome::Committed,
    )
    .await?;
    let left = prep::await_state(&mut c, "the emptied backpack", |c, _| {
        carried(c)
            .ok()
            .filter(|now| !now.contains_key(&MANA_POTION))
    })
    .await?;
    let end = put_away(&mut c, StashAction::Browse, StashOutcome::Opened).await?;
    harness_support::seed_logout(&mut c).await?;
    require(
        all.message() == "Stowed 150 objects."
            && rest.stowed_quantity >= 20
            && left.get(&KEPT) == Some(&1)
            && stored(&end, HEALTH_POTION) == stored(&start, HEALTH_POTION) + 150
            && stored(&end, MANA_POTION) == stored(&start, MANA_POTION) + 20,
        (
            "stow expected 150 health and 20 mana potions in the stash, the shovel kept",
            all,
            rest,
            left,
            end,
        ),
    )
}
