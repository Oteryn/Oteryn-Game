//! A34 part 3. A fight between players in the Open PvP World: who sees which
//! skull, who is healed or hurt, and what is left of a player who lost the
//! connection and then the fight.
use super::setup::Trio;
use super::*;
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatSpeechMode};
use oteryn_protocol_oteryn::{
    attack::{AttackIntentDisposition, FightModes},
    party_skull,
    presentation::{PresentationColor, PresentationValueKind},
    pvp_expert as expert,
};
use pvp_fixture::{CONSUMPTION_VICTIM, KILLER, PvpWorld, RUNE_CASTER};

// party_skull.rs: none/yellow/green/white/red/black/orange.
const NONE: u8 = 0;
const YELLOW: u8 = 1;
const GREEN: u8 = 2;
const WHITE: u8 = 3;
/// data/scripts/actions/items/potions.lua: health potion and its empty flask.
const POTION: u32 = 266;
const FLASK: u32 = 285;
const AVALANCHE: u32 = 3161;
const GOODS: (u32, u32) = (MUSHROOM, 50);

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "a level 100 knight and druid, a level 25 sorcerer, potions, runes, mushrooms",
        "a fight to the death; the PvP killer and the consumption victim are reused",
    );
    let ready = steps
        .check("pvp-players", 260, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let fixture =
                PvpWorld::prepared(clients, ROW, &[KILLER, RUNE_CASTER, CONSUMPTION_VICTIM])
                    .await?;
            let scope = &fixture.clients(clients);
            let supplies: [&[(u32, u32)]; 2] = [&[(POTION, 2), (AVALANCHE, 2)], &[GOODS]];
            for (slot, items) in [1, 2].into_iter().zip(supplies) {
                let mut c = connect_character(scope, 0x34, slot).await?;
                prep::grant_items_at(pvp_fixture::control_socket_env(scope.world), &c, items)
                    .await?;
                harness_support::seed_logout(&mut c).await?;
            }
            let temple = prep::home_temple(scope, 0, world).await?;
            let centre = square(world, temple, false)?;
            let at = [centre, beside(centre, -1)?, beside(centre, 1)?];
            let mut all = Trio::login(scope, at).await?;
            // The protection after an admission lasts 10 s.
            all.rest(Duration::from_secs(11)).await?;
            Ok((all, fixture, temple))
        })
        .await;
    let Some((Trio { a, b, mut c }, fixture, temple)) = ready else {
        steps.blocked(
            &[
                "white-skull",
                "yellow-skull",
                "potion-on-other",
                "heal-friend",
                "area-spares-party",
                "lost-body-stays",
                "dead-player-loot",
                "return-after-death",
            ],
            "pvp-players",
        );
        return;
    };
    let scope = &fixture.clients(clients);
    let mut p = Pair { a, b };
    steps
        .check("white-skull", 60, white_skull(&mut p, &mut c))
        .await;
    steps
        .check("yellow-skull", 40, yellow_skull(&mut p, &mut c))
        .await;
    steps
        .check("potion-on-other", 60, potion(&mut p, &mut c))
        .await;
    steps
        .check("heal-friend", 60, heal_friend(&mut p, &mut c))
        .await;
    steps
        .check("area-spares-party", 40, area(&mut p, &mut c))
        .await;
    let fallen = steps
        .check("lost-body-stays", 120, lost_body(&mut p, c))
        .await;
    let Some(corpse) = fallen else {
        steps.blocked(
            &["dead-player-loot", "return-after-death"],
            "lost-body-stays",
        );
        return;
    };
    steps
        .check("dead-player-loot", 60, loot(&mut p, corpse))
        .await;
    // The killer is locked for 15 minutes (pvp_fixture.rs), so both fighters
    // only drop their connections.
    steps
        .check("return-after-death", 120, back(scope, temple))
        .await;
    drop(p);
}

async fn rest(p: &mut Pair, c: &mut Client, time: Duration) -> TestResult {
    let (pair, third) = tokio::join!(p.rest(time), c.service_liveness(time));
    pair?;
    third?;
    Ok(())
}

pub(super) async fn secure(c: &mut Client, on: bool) -> TestResult {
    let modes = expert::ExpertFightModes {
        modes: FightModes {
            secure: on,
            ..FightModes::DEFAULT
        },
        expert: expert::ExpertMode::RedFist,
    };
    let reply = c
        .session_mut()
        .settled_reply(
            expert::CAPABILITY_PVP_EXPERT_V1,
            expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
            &expert::encode_expert_fight_modes(&modes),
        )
        .await?;
    require(
        reply.status == CommandStatus::Accepted,
        ("fight mode expected Accepted", on, reply),
    )
}

fn health(c: &Client) -> TestResult<u32> {
    Ok(c.actor_vitals().ok_or("expected own vitals, none")?.health)
}

/// The skull over `target` in this player's view.
async fn skull(c: &mut Client, target: EntityRef) -> TestResult<u8> {
    let reply = c
        .session_mut()
        .settled_reply(
            party_skull::CAPABILITY_PARTY_SKULL_V1,
            party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY,
            &[],
        )
        .await?;
    require(
        reply.status == CommandStatus::Accepted,
        ("skull query expected Accepted", &reply),
    )?;
    let icons = party_skull::decode_party_icons(&reply.payload)
        .map_err(|e| format!("skull answer: {e:?}"))?;
    Ok(icons
        .iter()
        .find(|icon| icon.entity == target)
        .map_or(NONE, |icon| icon.skull))
}

/// Attack until the victim lost at least `least` health, then stop.
async fn wound(p: &mut Pair, c: &mut Client, least: u32) -> TestResult {
    let (victim, start) = (own_actor(c)?, health(c)?);
    let answer = full_row_a18::attack(&mut p.a, Some(&victim)).await?;
    require(
        answer == AttackIntentDisposition::Ok,
        ("attack expected Ok", answer),
    )?;
    let limit = Instant::now() + Duration::from_secs(30);
    while health(c)? + least > start && Instant::now() < limit {
        rest(p, c, Duration::from_millis(100)).await?;
    }
    full_row_a18::attack(&mut p.a, None).await?;
    let now = health(c)?;
    require(
        now + least <= start,
        (
            "victim expected at least",
            least,
            "less health than",
            start,
            now,
        ),
    )
}

/// player.cpp:7090-7118 with an unmarked victim: everybody sees the attacker white.
async fn white_skull(p: &mut Pair, c: &mut Client) -> TestResult {
    let (attacker, victim) = (own_actor(&p.a)?, own_actor(c)?);
    let before = (
        skull(&mut p.b, attacker).await?,
        skull(c, attacker).await?,
        skull(&mut p.b, victim).await?,
    );
    secure(&mut p.a, false).await?;
    wound(p, c, 1).await?;
    rest(p, c, SETTLE).await?;
    let after = (
        skull(&mut p.a, attacker).await?,
        skull(&mut p.b, attacker).await?,
        skull(c, attacker).await?,
        skull(&mut p.b, victim).await?,
    );
    require(
        before == (NONE, NONE, NONE) && after == (WHITE, WHITE, WHITE, NONE),
        (
            "skulls before (observer, victim, of the victim) 0,0,0 and after (attacker, observer, victim, of the victim) 3,3,3,0 expected",
            before,
            after,
        ),
    )
}

/// player.cpp:7109: the victim who hits back is yellow for the attacker alone.
/// A marked target may be attacked in secure mode (combat.cpp:407).
async fn yellow_skull(p: &mut Pair, c: &mut Client) -> TestResult {
    let (attacker, victim) = (own_actor(&p.a)?, own_actor(c)?);
    secure(c, true).await?;
    let answer = full_row_a18::attack(c, Some(&attacker)).await?;
    require(
        answer == AttackIntentDisposition::Ok,
        (
            "attack on a marked player in secure mode expected Ok",
            answer,
        ),
    )?;
    rest(p, c, Duration::from_secs(5)).await?;
    full_row_a18::attack(c, None).await?;
    let seen = (
        skull(&mut p.a, victim).await?,
        skull(&mut p.b, victim).await?,
        skull(c, victim).await?,
    );
    require(
        seen == (YELLOW, NONE, NONE),
        (
            "defender expected yellow for the attacker only (1,0,0)",
            seen,
        ),
    )
}

/// The value texts of game.cpp:7878-7913 with the same number at all three.
/// Natural regeneration may add up to 5 points to the gain.
fn healed(seen: [&Seen; 3], names: [&str; 2], gain: u32, what: &str) -> TestResult {
    let [healer, patient, other] = seen;
    let fits = |n: u32| {
        let amount = format!("{n} hitpoint{}.", if n == 1 { "" } else { "s" });
        let cues = [
            Cue::Text(format!("You heal {} for {amount}", names[1])),
            Cue::Text(format!("You were healed by {} for {amount}", names[0])),
            Cue::Text(format!("{} healed {} for {amount}", names[0], names[1])),
        ];
        [(healer, 0), (patient, 1), (other, 2)]
            .into_iter()
            .all(|(seen, i)| seen.missing(&cues[i..=i]).is_empty())
    };
    let own = [Cue::Value(
        PresentationValueKind::Healed,
        PresentationColor::PastelRed,
    )];
    let others = [Cue::Value(
        PresentationValueKind::HealedOthers,
        PresentationColor::PastelRed,
    )];
    require(
        gain > 0
            && (gain.saturating_sub(5).max(1)..=gain).any(fits)
            && healer.missing(&own).is_empty()
            && patient.missing(&own).is_empty()
            && other.missing(&others).is_empty(),
        (
            what,
            "expected \"You heal\", \"You were healed by\" and \"healed\" with a pastel red number and gain",
            gain,
            names,
            seen,
        ),
    )
}

async fn watch_all(p: &mut Pair, c: &mut Client, seen: &mut [Seen; 3]) -> TestResult {
    let time = Duration::from_secs(1);
    let [healer, patient, other] = seen;
    let (b, c, a) = tokio::join!(
        healer.watch(&mut p.b, time),
        patient.watch(c, time),
        other.watch(&mut p.a, time)
    );
    b?;
    c?;
    a
}

/// potions.lua:49,72-147: 125 to 175 health, effect 13, "Aaaah..." over the
/// drinker, the empty flask for the user.
async fn potion(p: &mut Pair, c: &mut Client) -> TestResult {
    wound(p, c, 20).await?;
    let names = (own_name(&p.b)?, own_name(c)?);
    let (at, patient) = (c.world_spatial().actor_position, own_actor(c)?);
    let missing = c
        .actor_vitals()
        .map(|v| v.max_health.saturating_sub(v.health))
        .ok_or("expected vitals of the victim")?;
    let (before, bag) = (health(c)?, carried(&p.b)?);
    let mut seen = [Seen::start(&mut p.b), Seen::start(c), Seen::start(&mut p.a)];
    let item = provisioning::item_reference(&provisioning::item_index()?, POTION)?;
    let (answer, _) = full_row_c06::use_rune(&mut p.b, item, Some(patient)).await?;
    watch_all(p, c, &mut seen).await?;
    let gain = health(c)?.saturating_sub(before);
    await_carried(
        &mut p.b,
        "potion-user",
        &changed(&bag, &[(POTION, -1), (FLASK, 1)])?,
    )
    .await?;
    let cues = [Cue::Text("Aaaah...".to_owned()), Cue::EffectAt(at, 13)];
    let range = missing.min(125)..=missing.min(175) + 5;
    require(
        answer == UseDisposition::Committed
            && range.contains(&gain)
            && seen.iter().all(|s| s.missing(&cues).is_empty()),
        (
            "potion expected Committed, a gain in",
            range,
            "and for all three",
            cues,
            answer,
            gain,
            &seen,
        ),
    )?;
    healed(
        [&seen[0], &seen[1], &seen[2]],
        [&names.0, &names.1],
        gain,
        "potion",
    )
}

/// heal_friend.lua: effect 13 at the druid and 15 at the friend.
async fn heal_friend(p: &mut Pair, c: &mut Client) -> TestResult {
    wound(p, c, 20).await?;
    rest(p, c, Duration::from_millis(1100)).await?;
    let names = (own_name(&p.b)?, own_name(c)?);
    let (from, to) = (
        p.b.world_spatial().actor_position,
        c.world_spatial().actor_position,
    );
    let before = health(c)?;
    let mut seen = [Seen::start(&mut p.b), Seen::start(c), Seen::start(&mut p.a)];
    let words = format!("exura sio \"{}\"", names.1);
    let reply =
        p.b.chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: words.clone(),
        })
        .await?;
    watch_all(p, c, &mut seen).await?;
    let gain = health(c)?.saturating_sub(before);
    let cues = [
        Cue::Text(words),
        Cue::EffectAt(from, 13),
        Cue::EffectAt(to, 15),
    ];
    require(
        reply.disposition == ChatDisposition::Ok
            && seen.iter().all(|s| s.missing(&cues).is_empty()),
        (
            "heal friend expected Ok and for all three",
            cues,
            reply,
            &seen,
        ),
    )?;
    healed(
        [&seen[0], &seen[1], &seen[2]],
        [&names.0, &names.1],
        gain,
        "exura sio",
    )
}

/// party_protection.lua: a party member takes no damage from an area rune, the
/// unmarked neighbour does, and the caster turns white. A member without a
/// skull is green for the party alone (player.cpp:7113).
async fn area(p: &mut Pair, c: &mut Client) -> TestResult {
    form_party(&mut p.a, &mut p.b).await?;
    let (caster, target) = (own_actor(&p.b)?, own_actor(c)?);
    let green = (skull(&mut p.a, caster).await?, skull(c, caster).await?);
    secure(&mut p.b, false).await?;
    rest(p, c, Duration::from_millis(2100)).await?;
    let before = (health(&p.a)?, health(c)?, carried(&p.b)?);
    let rune = provisioning::item_reference(&provisioning::item_index()?, AVALANCHE)?;
    let (answer, _) = full_row_c06::use_rune(&mut p.b, rune, Some(target)).await?;
    rest(p, c, SETTLE).await?;
    let after = (health(&p.a)?, health(c)?);
    let marks = (skull(&mut p.a, caster).await?, skull(c, caster).await?);
    await_carried(
        &mut p.b,
        "area-rune",
        &changed(&before.2, &[(AVALANCHE, -1)])?,
    )
    .await?;
    full_row_a07::party_command(&mut p.b, Some(PartyIntent::Leave), PartyDisposition::Ok).await?;
    require(
        answer == UseDisposition::Committed && after.0 >= before.0 && after.1 < before.1,
        (
            "avalanche expected to hurt the neighbour only",
            answer,
            (before.0, before.1),
            after,
        ),
    )?;
    require(
        green == (GREEN, NONE) && marks == (WHITE, WHITE),
        (
            "caster expected green for the party, none outside, then white for both",
            green,
            marks,
        ),
    )
}

/// A player in a fight who loses the connection stays in the world and can be
/// killed (player.cpp canLogout, CONDITION_INFIGHT).
async fn lost_body(p: &mut Pair, mut c: Client) -> TestResult<ItemHandle> {
    wound(p, &mut c, 1).await?;
    let victim = own_actor(&c)?;
    let old = corpses(&p.b);
    drop(c);
    p.rest(Duration::from_secs(3)).await?;
    let stays = (
        full_row_a18::position_of(&p.a, victim).is_some(),
        full_row_a18::position_of(&p.b, victim).is_some(),
    );
    require(
        stays == (true, true),
        ("body expected to stay for 60 s at both", stays),
    )?;
    let answer = full_row_a18::attack(&mut p.a, Some(&victim)).await?;
    require(
        answer == AttackIntentDisposition::Ok,
        ("attack on the body expected Ok", answer),
    )?;
    let limit = Instant::now() + Duration::from_secs(50);
    while full_row_a18::position_of(&p.b, victim).is_some() && Instant::now() < limit {
        p.rest(Duration::from_millis(200)).await?;
    }
    corpse(&mut p.b, &old).await
}

/// blessing.lua:101: without a blessing the backpack is always lost. The corpse
/// of a player has no owner, so the druid may take it.
async fn loot(p: &mut Pair, corpse: ItemHandle) -> TestResult {
    let before = carried(&p.b)?;
    let (id, count) = GOODS;
    for _ in 0..12 {
        let Some(item) = keep_alive(&mut p.a, inside(&mut p.b, corpse)).await? else {
            break;
        };
        let taken = take(&mut p.b, item.handle, None).await?;
        require(
            taken.outcome == ItemMoveOutcome::Moved,
            ("loot of a dead player expected Moved", item, taken),
        )?;
        p.rest(Duration::from_millis(300)).await?;
    }
    let after = carried(&p.b)?;
    let number = |bag: &BTreeMap<u32, u64>| bag.get(&id).copied().unwrap_or(0);
    require(
        number(&after) == number(&before) + u64::from(count),
        (
            "looter expected the 50 mushrooms of the lost backpack",
            before,
            after,
        ),
    )
}

/// The dead player comes back at the temple, healthy, without the backpack goods.
async fn back(scope: &SeamClients<'_>, temple: TilePos) -> TestResult {
    wait_character_released(scope, 2).await?;
    let mut c = connect_character(scope, 0x44, 2).await?;
    let now = (here(&c)?, carried(&c)?.contains_key(&GOODS.0));
    let vitals = c.actor_vitals().map(|v| (v.health, v.max_health));
    let out = full_row_p05::logout_after_combat(&mut c).await;
    require(
        now == (temple, false) && vitals.is_some_and(|(health, max)| health == max),
        (
            "return expected at the temple, full health, no mushrooms",
            temple,
            now,
            vitals,
        ),
    )?;
    out
}
