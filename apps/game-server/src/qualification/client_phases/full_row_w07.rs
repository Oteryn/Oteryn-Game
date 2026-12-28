//! W07 Soulpit waves, Soul Core and prism crafting and the survival reward, derived from the
//! Soulpit owners (`domain/soulpit.rs`, `gameplay_transport/soulpit/entry.rs`,
//! `durability/item_craft/soulpit.rs`).
//!
//! 1. USE of a Soul Core on a Soul Prism is no recipe and changes nothing.
//! 2. USE of a Soul Core on another core takes two cores and gives one core or, rarely, a prism.
//! 3. USE of a Soul Prism on a core takes the prism and gives one core.
//! 4. USE of a rat Soul Core on the obelisk from the entry tile takes the core and moves the
//!    character into the arena.
//! 5. Four waves of seven rats fall. Only the final boss gives experience, 28 times the
//!    experience of a rat.
//! 6. The arena sends the character back to the exit tile with the victory text; the survival
//!    reward is stored once and a new login finds the same items.
//!
//! The strong Knight and the cores are declared fixtures. The arena helpers serve W08 and G36 too.
use super::*;
use crate::map::view::MapFacts;
use full_row_w19b::{await_carried, carried, changed, handle, report_items, use_item, use_settled};
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_gameplay_domain::domain::soulpit::{
    self, MONSTERS_PER_WAVE, PassageTrigger, SoulpitPassage, WAVE_COUNT, soulpit_passage,
};
use oteryn_protocol_oteryn::activity_scope::ActivityScope;
use oteryn_protocol_oteryn::analyser::AnalyserFact;
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightModes};
use oteryn_protocol_oteryn::world_object::{
    self, MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

pub(super) const RAT_CORE: u32 = 47398;
pub(super) const MINOTAUR_CORE: u32 = 47402;
const PRISM: u32 = soulpit::SOUL_PRISM_SOURCE_ID;
/// The dedicated Soulpit character takes this slot of the row's own clients.
pub(super) const FIGHTER: usize = 1;
const RAT_XP: u64 = 5;
const BOSS_XP_FACTOR: u64 = 28;
const OBELISK_KEY: &str = "oteryn:item.tibia.i47367";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report_items(
        "W07.full",
        "cores-crafted-four-waves-won-reward-kept",
        Duration::from_secs(1200),
        async {
            let (accounts, characters) = fighter_slots(clients).await?;
            journey(&SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            })
            .await
        },
    )
    .await;
}

pub(super) async fn fighter_slots(
    clients: &SeamClients<'_>,
) -> TestResult<(Vec<String>, Vec<[u8; 16]>)> {
    character_prep::dedicated_slots(clients, &[(FIGHTER, "NODE_BOOT_SOULPIT_ACCOUNT")]).await
}

/// The strong Knight of the three Soulpit rows. The first of them builds it.
pub(super) async fn prepare_fighter(clients: &SeamClients<'_>, row: &str) -> TestResult {
    use crate::node::serve::{W11_BOSS_LEVEL, W11_BOSS_PROFILE};
    character_prep::declare_seeded(
        row,
        &format!("level {W11_BOSS_LEVEL} Knight with axe, and Soul Cores"),
        "The arena is won by fighting; no level-8 character survives its boss",
    );
    let mut client = connect_character(clients, 0xe4, FIGHTER).await?;
    let built = client
        .actor_vitals()
        .is_some_and(|vitals| vitals.max_health > 1_000);
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    if !built {
        character_prep::prepare_build(clients, FIGHTER, W11_BOSS_LEVEL, W11_BOSS_PROFILE).await?;
    }
    Ok(())
}

/// The world, the obelisk outside the arena and the exit object inside it.
pub(super) struct Arena {
    pub(super) world: &'static BundleWorld,
    obelisk: WorldObjectTarget,
    exit: WorldObjectTarget,
}

/// The last base item with an accepted key on one tile, as a map USE target.
fn map_target(
    bytes: &[u8],
    world: &BundleWorld,
    at: TilePos,
    accepts: impl Fn(&str) -> bool,
) -> TestResult<WorldObjectTarget> {
    let mut found = None;
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        if sector.floor != at.floor {
            return Ok(());
        }
        for tile in sector
            .tiles
            .iter()
            .filter(|tile| tile.x == at.x && tile.y == at.y)
        {
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                if accepts(&manifest.palette[item.palette as usize].key) {
                    found = u8::try_from(ordinal).ok();
                }
            }
        }
        Ok(())
    })?;
    let ordinal = found.ok_or_else(|| format!("step=bundle need=map-object-at-{at:?}"))?;
    let key = crate::map::view::placement_key(at, ordinal).ok_or("step=bundle need=key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: world.facts().object_revision(key),
    })
}

pub(super) fn arena(clients: &SeamClients<'_>) -> TestResult<Arena> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    Ok(Arena {
        world,
        obelisk: map_target(&bytes, world, soulpit::OBELISK_POSITION, |key| {
            key == OBELISK_KEY
        })?,
        exit: map_target(&bytes, world, soulpit::ARENA_EXIT_POSITION, |_| true)?,
    })
}

/// The first entry tile: directly south of the obelisk.
pub(super) fn entry_tile() -> TilePos {
    TilePos {
        y: soulpit::OBELISK_POSITION.y + 1,
        ..soulpit::OBELISK_POSITION
    }
}

/// Walk to a tile. The three lobby passages carry the character on when it steps on them.
pub(super) async fn walk_to(
    client: &mut DevClientSession,
    world: &BundleWorld,
    step: &str,
    goal: TilePos,
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    let path = route(world, here, |at| at == goal)
        .ok_or_else(|| format!("step={step} observed=no-route from={here:?} to={goal:?}"))?;
    walk_with_landings(client, &path, |at, direction| {
        let entered = destination(world, at, direction)?;
        match soulpit_passage(PassageTrigger::StepIn, entered) {
            Some(SoulpitPassage::Lobby(landing)) => Some(landing),
            _ => Some(entered),
        }
    })
    .await
}

/// USE a Soul Core on the obelisk, by definition as the hotkey does.
pub(super) async fn use_core_on_obelisk(
    client: &mut DevClientSession,
    arena: &Arena,
    core: u32,
) -> TestResult<(CommandStatus, UseDisposition)> {
    let definition = provisioning::item_reference(&provisioning::item_index()?, core)?;
    let payload = world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(arena.obelisk.clone())),
        use_with_position: None,
    })
    .map_err(|error| format!("step=use-core observed=encode-{error:?}"))?;
    use_settled(client, &payload).await
}

/// USE the exit object inside the arena.
pub(super) async fn use_exit(
    client: &mut DevClientSession,
    arena: &Arena,
) -> TestResult<(CommandStatus, UseDisposition)> {
    let payload = world_object::encode_use_intent(&arena.exit)
        .map_err(|error| format!("step=use-exit observed=encode-{error:?}"))?;
    use_settled(client, &payload).await
}

pub(super) type SessionId = [u8; 16];

pub(super) fn session_id(client: &DevClientSession) -> SessionId {
    *client.join_snapshot().game_session_id.as_bytes()
}

/// Serve frames until the character plays another session than `from`.
pub(super) async fn await_other_session(
    client: &mut DevClientSession,
    from: SessionId,
    step: &str,
) -> TestResult<SessionId> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    verdict::Harness::global().bounded_wait(deadline, "soulpit-handoff");
    while session_id(client) == from {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step={step} observed=no-handoff-in-60s").into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    Ok(session_id(client))
}

/// Enter with one core and return the arena session.
pub(super) async fn enter(
    client: &mut DevClientSession,
    arena: &Arena,
    core: u32,
) -> TestResult<SessionId> {
    let items = carried(client)?;
    let origin = session_id(client);
    let (status, disposition) = use_core_on_obelisk(client, arena, core).await?;
    if disposition != UseDisposition::Committed {
        return Err(format!("step=enter observed={status:?}/{disposition:?}").into());
    }
    let instance = await_other_session(client, origin, "enter").await?;
    let scope = client
        .session_mut()
        .activity_scope()
        .ok_or("step=enter observed=no-activity-scope")?;
    if !matches!(scope.scope, ActivityScope::Instance { .. }) {
        return Err(format!("step=enter observed={scope:?}").into());
    }
    let at = tile(client.world_spatial().actor_position)?;
    if !soulpit::is_arena_position(at) {
        return Err(format!("step=enter observed=outside-arena-{at:?}").into());
    }
    await_carried(client, "enter-core", &changed(&items, &[(core, -1)])?).await?;
    evidence(&format!("SOULPIT entered core={core} tile={at:?}"));
    Ok(instance)
}

/// What one won fight showed to the player.
pub(super) struct Victory {
    pub(super) kills: usize,
    pub(super) raw_xp: Vec<u64>,
    pub(super) texts: Vec<String>,
}

fn record(victory: &mut Victory, event: SessionEvent) {
    let facts = match event {
        SessionEvent::ServerMessage(delta) => {
            if let ServerMessage::Advance(text) = delta.value {
                victory.texts.push(text);
            }
            return;
        }
        SessionEvent::AnalyserFacts(delta) => delta.value,
        SessionEvent::AnalyserAttributedFacts(delta) => {
            delta.value.into_iter().map(|fact| fact.fact).collect()
        }
        _ => return,
    };
    for fact in facts {
        match fact {
            AnalyserFact::Kill { .. } => victory.kills += 1,
            AnalyserFact::Experience { raw, .. } => victory.raw_xp.push(raw),
            _ => {}
        }
    }
}

/// Fight every creature of the arena until the server sends the character back.
pub(super) async fn fight(
    client: &mut DevClientSession,
    instance: SessionId,
) -> TestResult<Victory> {
    fight_until(client, instance, usize::MAX).await
}

/// As `fight`, but lay down the weapon after `enough` kills and stay inside.
pub(super) async fn fight_until(
    client: &mut DevClientSession,
    instance: SessionId,
    enough: usize,
) -> TestResult<Victory> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(660);
    verdict::Harness::global().bounded_wait(deadline, "soulpit-waves");
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    let set = client.session_mut().set_fight_modes(&modes).await?;
    if set.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=chase-mode observed={set:?}").into());
    }
    let mut victory = Victory {
        kills: 0,
        raw_xp: Vec::new(),
        texts: Vec::new(),
    };
    let mut target = None;
    while session_id(client) == instance {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=waves observed=timeout-kills-{}", victory.kills).into());
        }
        let at = client.world_spatial().actor_position;
        let next = client.world_entities().and_then(|entities| {
            if target.is_some_and(|target| entities.get(&target).is_some()) {
                return None;
            }
            entities
                .iter()
                .filter(|entity| entity.kind == EntityKind::Creature)
                .min_by_key(|entity| {
                    let dx = entity.position.x.abs_diff(at.x);
                    dx.max(entity.position.y.abs_diff(at.y))
                })
                .map(|entity| entity.entity)
        });
        if let Some(next) = next {
            // The creature can die or the arena can close between the look and the command.
            let attack = client.session_mut().attack_target(Some(&next)).await?;
            target = (attack.disposition == AttackIntentDisposition::Ok).then_some(next);
        }
        client.service_liveness(Duration::from_millis(200)).await?;
        for event in client.take_events() {
            record(&mut victory, event);
        }
        if victory.kills >= enough && session_id(client) == instance {
            client.session_mut().attack_target(None).await?;
            return Ok(victory);
        }
    }
    let settled = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < settled {
        client.service_liveness(Duration::from_millis(200)).await?;
        for event in client.take_events() {
            record(&mut victory, event);
        }
    }
    evidence(&format!(
        "SOULPIT fight kills={} raw_xp={:?} texts={:?}",
        victory.kills, victory.raw_xp, victory.texts
    ));
    Ok(victory)
}

/// The character stands on the exit tile in a Channel session again.
pub(super) fn require_outside(client: &mut DevClientSession) -> TestResult {
    let scope = client.session_mut().activity_scope();
    if scope.is_some_and(|scope| matches!(scope.scope, ActivityScope::Instance { .. })) {
        return Err(format!("step=return observed={scope:?}").into());
    }
    let at = tile(client.world_spatial().actor_position)?;
    if at != soulpit::EXIT_POSITION {
        return Err(format!(
            "step=return observed={at:?} need={:?}",
            soulpit::EXIT_POSITION
        )
        .into());
    }
    Ok(())
}

/// How often this character survived the Soulpit of one species.
pub(super) async fn survivals(clients: &SeamClients<'_>, species: &str) -> TestResult<i64> {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let count = sqlx::query_scalar(
        "SELECT count(*) FROM game_soulpit_survival_rewards
         WHERE character_id=encode($1,'hex')::uuid AND species_key=$2",
    )
    .bind(clients.characters[FIGHTER].as_slice())
    .bind(species)
    .fetch_one(&mut db)
    .await?;
    db.close().await?;
    Ok(count)
}

fn cores(items: &std::collections::BTreeMap<u32, u64>) -> u64 {
    items
        .iter()
        .filter(|(id, _)| soulpit::is_soul_core(**id))
        .map(|(_, count)| count)
        .sum()
}

/// Wait for the inventory after one craft: one of the allowed numbers of cores and prisms.
async fn await_craft(
    client: &mut DevClientSession,
    step: &str,
    allowed: [(u64, u64); 2],
) -> TestResult<(u64, u64)> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let items = carried(client)?;
        let now = (cores(&items), items.get(&PRISM).copied().unwrap_or(0));
        if allowed.contains(&now) {
            evidence(&format!("SOULPIT craft={step} cores_and_prisms={now:?}"));
            return Ok(now);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step={step} observed={now:?} need={allowed:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    prepare_fighter(clients, "W07.full").await?;
    let arena = arena(clients)?;
    let mut seed = connect_character(clients, 0xe4, FIGHTER).await?;
    let earlier = carried(&seed)?;
    character_prep::grant_items(&seed, &[(RAT_CORE, 6), (PRISM, 1)]).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    character_prep::place_released_character(
        clients,
        FIGHTER,
        "W07.full",
        entry_tile(),
        "soulpit-entry",
    )
    .await?;
    let mut client = connect_character(clients, 0xe4, FIGHTER).await?;
    let start = changed(&earlier, &[(RAT_CORE, 6), (PRISM, 1)])?;
    await_carried(&mut client, "seed", &start).await?;
    let (all_cores, prisms) = (cores(&start), start.get(&PRISM).copied().unwrap_or(0));

    let prism = handle(&client, PRISM)?;
    use_item(
        &mut client,
        RAT_CORE,
        Some(prism),
        UseDisposition::NothingToUse,
    )
    .await?;
    client.service_liveness(Duration::from_millis(300)).await?;
    await_carried(&mut client, "no-recipe", &start).await?;

    let core = handle(&client, RAT_CORE)?;
    use_item(&mut client, RAT_CORE, Some(core), UseDisposition::Committed).await?;
    // Two cores become one core or, rarely, one prism.
    let (all_cores, prisms) = await_craft(
        &mut client,
        "core-on-core",
        [(all_cores - 1, prisms), (all_cores - 2, prisms + 1)],
    )
    .await?;

    let core = handle(&client, RAT_CORE)?;
    use_item(&mut client, PRISM, Some(core), UseDisposition::Committed).await?;
    // The core becomes another one; the rare ominous result keeps it and adds one more.
    await_craft(
        &mut client,
        "prism-on-core",
        [(all_cores, prisms - 1), (all_cores + 1, prisms - 1)],
    )
    .await?;

    let species = "oteryn:creature.rat";
    let survived = survivals(clients, species).await?;
    let instance = enter(&mut client, &arena, RAT_CORE).await?;
    let inside = carried(&client)?;
    let victory = fight(&mut client, instance).await?;
    require_outside(&mut client)?;
    let expected = MONSTERS_PER_WAVE * usize::from(WAVE_COUNT);
    if victory.kills != expected || victory.raw_xp != [RAT_XP * BOSS_XP_FACTOR] {
        return Err(format!(
            "step=waves observed=kills:{},raw_xp:{:?} need={expected},[{}]",
            victory.kills,
            victory.raw_xp,
            RAT_XP * BOSS_XP_FACTOR
        )
        .into());
    }
    if !victory
        .texts
        .iter()
        .any(|text| text.contains("defeated the core of the") && text.contains("animus mastery"))
    {
        return Err(format!("step=victory-text observed={:?}", victory.texts).into());
    }
    let now = survivals(clients, species).await?;
    if now != survived + 1 {
        return Err(format!("step=survival-reward observed={survived}->{now}").into());
    }
    full_row_p05::logout_after_combat(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xe4, FIGHTER).await?;
    let kept = carried(&fresh)?;
    if cores(&kept) != cores(&inside) || kept.get(&PRISM) != inside.get(&PRISM) {
        return Err(format!("step=relog observed={kept:?} need={inside:?}").into());
    }
    if survivals(clients, species).await? != now {
        return Err("step=relog observed=survival-reward-changed".into());
    }
    harness_support::seed_logout(&mut fresh).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_tile_is_the_first_entry_slot() {
        assert_eq!(soulpit::entry_slot(entry_tile()), Some(0));
    }

    #[test]
    fn only_soul_cores_count_as_cores() {
        let items = std::collections::BTreeMap::from([(RAT_CORE, 4), (PRISM, 2), (3031, 9)]);
        assert_eq!(cores(&items), 4);
    }
}
