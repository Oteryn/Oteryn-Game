//! Disposable node-boot build provisioning. The node retains its incarnation
//! proof; the root-only control socket supplies only an admitted session id.
use super::*;
use crate::content::native_gameplay::NativeGameplayState;
#[cfg(feature = "qualification-spawn")]
use crate::foundation::MovementLocalPosition;
use crate::qualification_spell_character as qualification_build;
#[cfg(any(test, feature = "qualification-spawn"))]
use crate::qualification_wild_spawn as wild_spawn;
#[cfg(feature = "qualification-spawn")]
use oteryn_gameplay_domain::domain::forge_creature::ForgeCreature;
use oteryn_gameplay_quests::quest::{rotten_blood, soul_war};

/// P11 corridor leader: a level 1000 Knight who also holds `P11_LEADER_SWORD_SKILL`.
#[cfg(feature = "qualification-spawn")]
const P11_LEADER_PROFILE: &str = "p11-corridor-knight";
#[cfg(feature = "qualification-spawn")]
const P11_LEADER_SWORD_SKILL: u16 = 350;

pub(crate) const W11_BOSS_PROFILE: &str = "w11-boss-chains";
pub(crate) const W11_BOSS_LEVEL: u32 = if soul_war::MINIMUM_LEVEL > rotten_blood::REQUIRED_LEVEL {
    soul_war::MINIMUM_LEVEL
} else {
    rotten_blood::REQUIRED_LEVEL
};

#[cfg(feature = "qualification-spawn")]
fn p04_delivery_profile(profile: &str) -> Option<u32> {
    let id = profile.strip_prefix("p04-max-item-")?;
    if id.starts_with('0') || id.len() > 10 || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    id.parse().ok()
}

#[cfg(feature = "qualification-spawn")]
const P04_DELIVERY_ACCOUNTS: &[&str] = &[
    "01934f10-7c00-7000-8000-000000000025",
    "01934f10-7c00-7000-8000-000000000027",
];

fn request(bytes: &[u8]) -> Option<([u8; 16], &str)> {
    let text = std::str::from_utf8(bytes).ok()?.trim_end_matches('\n');
    let (session, profile) = text.strip_prefix("qualify ")?.split_once(' ')?;
    let session = parse_operation_id(session.as_bytes())?;
    match profile {
        "i12" | "premium" => {}
        #[cfg(feature = "qualification-spawn")]
        "w19a-shop" => {}
        #[cfg(feature = "qualification-spawn")]
        profile if p04_delivery_profile(profile).is_some() => {}
        _ if fixture_items(profile).is_some() => {}
        _ => {
            spell_build(profile)?;
        }
    }
    Some((session, profile))
}

/// The most Item entries one `items:` request grants; the control line stays within its bound.
pub(crate) const FIXTURE_ITEM_ENTRIES: usize = 8;
/// The most of one Item an `items:` request grants.
pub(crate) const FIXTURE_ITEM_QUANTITY: u32 = 100;
/// Reserved fixture command ids below the `i12` and `w19a-shop` slots.
const FIXTURE_ITEMS_COMMAND_BASE: u64 = u64::MAX - 32;

/// `items:<id>x<count>,...`: a canonical (ids strictly ascending, no leading zeros) list of
/// Items for the fixture character. Only `prepare_request` (the fixture gate) hands it to the
/// mint, and a malformed list is no profile at all.
fn fixture_items(profile: &str) -> Option<Vec<(u32, u32)>> {
    let list = profile.strip_prefix("items:")?;
    let canonical = |text: &str| {
        !text.is_empty()
            && text.len() <= 10
            && text.bytes().all(|byte| byte.is_ascii_digit())
            && !text.starts_with('0')
    };
    let mut items: Vec<(u32, u32)> = Vec::new();
    for entry in list.split(',') {
        let (id, quantity) = entry.split_once('x')?;
        if !canonical(id) || !canonical(quantity) {
            return None;
        }
        let (id, quantity) = (id.parse().ok()?, quantity.parse().ok()?);
        if !(1..=FIXTURE_ITEM_QUANTITY).contains(&quantity)
            || items.last().is_some_and(|&(last, _)| last >= id)
            || items.len() == FIXTURE_ITEM_ENTRIES
        {
            return None;
        }
        items.push((id, quantity));
    }
    Some(items)
}

/// A level 7 Knight one experience point short of level 8.
const NEAR_LEVEL_EIGHT_PROFILE: &str = "knight-near-level8";

fn spell_build(profile: &str) -> Option<(&str, u32, bool)> {
    match profile {
        "c05-exiva" => Some(("sorcerer", 8, true)),
        #[cfg(feature = "qualification-spawn")]
        "c10-soul" => Some(("sorcerer", 14, true)),
        "c12-monk-augment" => Some(("monk", 80, true)),
        "c16c-sorcerer" | "g23" => Some(("sorcerer", 100, false)),
        #[cfg(feature = "qualification-spawn")]
        "c20a" => Some(("sorcerer", 8, true)),
        #[cfg(feature = "qualification-spawn")]
        "p01-sorcerer" => Some(("sorcerer", 80, true)),
        #[cfg(feature = "qualification-spawn")]
        "p04-master-399" => Some(("sorcerer", 399, true)),
        #[cfg(feature = "qualification-spawn")]
        "p04-master-400" => Some(("sorcerer", 400, true)),
        #[cfg(feature = "qualification-spawn")]
        "p04-task-board" => Some(("knight", 650, true)),
        #[cfg(feature = "qualification-spawn")]
        P11_LEADER_PROFILE => Some(("knight", 1000, true)),
        #[cfg(feature = "qualification-spawn")]
        "p22d-sorcerer" => Some(("sorcerer", 150, true)),
        #[cfg(feature = "qualification-spawn")]
        "w09-aid-audit" => Some(("sorcerer", 300, true)),
        "w10-primal" => Some(("knight", 1000, false)),
        "rune-druid" => Some(("druid", 100, false)),
        "rune-sorcerer" => Some(("sorcerer", 100, false)),
        "w20b-sorcerer" => Some(("sorcerer", 26, true)),
        #[cfg(feature = "qualification-spawn")]
        "q_w13" => Some(("knight", crate::qualification_w13::W13_HUNTER_LEVEL, true)),
        W11_BOSS_PROFILE => Some(("knight", W11_BOSS_LEVEL, false)),
        "explorer" | "gem-use" => Some(("knight", 100, false)),
        "knight-underlevel" => Some(("knight", 66, false)),
        "knight-level8" => Some(("knight", 8, true)),
        NEAR_LEVEL_EIGHT_PROFILE => Some(("knight", 7, true)),
        "death-sorcerer" => Some(("sorcerer", 25, true)),
        "levitate" => Some(("sorcerer", 12, true)),
        "magic-rope" => Some(("sorcerer", 9, true)),
        // The item sweep wears every Item, so its characters meet every level requirement.
        "sweep-druid" => Some(("druid", 1000, false)),
        "sweep-knight" => Some(("knight", 1000, false)),
        "sweep-monk" => Some(("monk", 1000, false)),
        "sweep-paladin" => Some(("paladin", 1000, false)),
        "sweep-sorcerer" => Some(("sorcerer", 1000, false)),
        vocation if qualification_build::PLAYABLE_VOCATIONS.contains(&vocation) => {
            Some((vocation, 100, false))
        }
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum EarlyRefusal {
    FixtureDisabled,
    NativeUnavailable,
    MalformedRequest,
}

fn prepare_request<T>(
    enabled: bool,
    native: Option<T>,
    bytes: &[u8],
) -> Result<(T, [u8; 16], &str), EarlyRefusal> {
    if !enabled {
        return Err(EarlyRefusal::FixtureDisabled);
    }
    let native = native.ok_or(EarlyRefusal::NativeUnavailable)?;
    let (session, profile) = request(bytes).ok_or(EarlyRefusal::MalformedRequest)?;
    Ok((native, session, profile))
}

fn early_refusal_warning(reason: EarlyRefusal) -> oteryn_error_codes::Line<'static> {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let reason = match reason {
        EarlyRefusal::FixtureDisabled => "fixture_disabled",
        EarlyRefusal::NativeUnavailable => "native_unavailable",
        EarlyRefusal::MalformedRequest => "malformed_request",
    };
    Line::new(Level::Warn, "node", "qualification_fixture_refused")
        .field("reason", FieldValue::Token(reason))
}

#[allow(clippy::too_many_arguments)] // The control socket supplies the live owner.
pub(super) async fn prepare(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    config: &NodeConfig,
    native: Option<&NativeGameplayState>,
    premium: Option<&crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator>,
    bytes: &[u8],
) -> &'static str {
    let (native, session, profile) =
        match prepare_request(config.qualification_fixture, native, bytes) {
            Ok(prepared) => prepared,
            Err(reason) => {
                emit(PROCESS, &early_refusal_warning(reason));
                return "rejected";
            }
        };
    let outcome = Box::pin(prepare_build(
        root, authority, proof, config, native, session, profile, premium,
    ))
    .await;
    prepare_reply(&session, profile, outcome)
}

fn prepare_reply(
    session: &[u8; 16],
    profile: &str,
    outcome: Result<(), Box<dyn std::error::Error>>,
) -> &'static str {
    match outcome {
        Ok(()) => "qualified",
        Err(error) => match error.downcast_ref::<FixtureMintRecovery>() {
            Some(FixtureMintRecovery::NotCommitted) => "not_committed",
            Some(FixtureMintRecovery::Unavailable) => "unavailable",
            None => {
                emit(PROCESS, &refusal_warning(session, profile, error.as_ref()));
                "rejected"
            }
        },
    }
}

#[cfg(feature = "qualification-spawn")]
pub(super) async fn arm_taming_draw(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    config: &NodeConfig,
    request: &[u8],
) -> Option<&'static str> {
    use crate::foundation::{CommandId, CommandRef, GameSessionId};

    if !config.qualification_fixture {
        return None;
    }
    let account = super::super::uuid_bytes(config.qualification_taming_account.as_deref()?)?;
    let (session, command) = std::str::from_utf8(request)
        .ok()?
        .strip_prefix("qualify-taming-draw ")?
        .strip_suffix('\n')?
        .split_once(' ')?;
    let session = GameSessionId::decode(&parse_operation_id(session.as_bytes())?).ok()?;
    let command = CommandId::new(command.parse().ok()?).ok()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let fence = qualification_build::retry_holder(
        Some(root),
        deadline,
        qualification_build::authority_busy,
        async || {
            root.observe_current_gameplay_fence(authority, session, false)
                .await
        },
    )
    .await
    .ok()??;
    let scope = fence.runtime_scope;
    if Some(*scope.world_id().as_bytes()) != super::super::uuid_bytes(&config.scope.world_id)
        || scope.channel_id().map(|id| *id.as_bytes())
            != super::super::uuid_bytes(&config.scope.channel_id)
    {
        return None;
    }
    let character = qualification_build::retry_holder(
        Some(root),
        deadline,
        qualification_build::authority_busy,
        async || {
            root.read_current_character(authority, fence.character_id)
                .await
        },
    )
    .await
    .ok()?;
    if *character.account_id.as_bytes() != account {
        return None;
    }
    crate::gameplay_transport::arm_qualification_taming_draw(
        fence.item_fence(),
        CommandRef::new(session, command),
    )
    .then_some("armed")
}

/// The live Channel owner and the room the `spawn` command places creatures in.
/// Only the qualification-spawn build (and tests) reads the fields; other builds refuse unplaced.
#[cfg_attr(not(any(test, feature = "qualification-spawn")), allow(dead_code))]
#[derive(Clone, Copy)]
pub(super) struct SpawnOwners<'a> {
    pub(super) runtime: &'a Mutex<ChannelRuntimeV1>,
    pub(super) room: &'a crate::content::QualifiedNativeEntryRoom,
}

/// `spawn <session> <creature key>`: only a node in the qualification fixture mode serves it.
fn spawn_request(enabled: bool, bytes: &[u8]) -> Result<([u8; 16], &str), &'static str> {
    if !enabled {
        return Err("not_qualification");
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "malformed_request")?
        .trim_end_matches('\n');
    let (session, key) = text
        .strip_prefix("spawn ")
        .and_then(|rest| rest.split_once(' '))
        .ok_or("malformed_request")?;
    let session = parse_operation_id(session.as_bytes()).ok_or("malformed_request")?;
    valid_creature_key(key)
        .then_some((session, key))
        .ok_or("malformed_request")
}

fn valid_creature_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b":._/-".contains(&byte))
}

#[cfg(feature = "qualification-spawn")]
pub(super) const FORGE_SPAWN_PREFIX: &[u8] = b"spawn-forge ";

#[cfg_attr(not(any(test, feature = "qualification-spawn")), allow(dead_code))]
struct SpawnRequest<'a> {
    session: [u8; 16],
    key: &'a str,
    #[cfg(feature = "qualification-spawn")]
    forge: Option<(MovementLocalPosition, Option<ForgeCreature>)>,
}

fn parse_spawn(enabled: bool, bytes: &[u8]) -> Result<SpawnRequest<'_>, &'static str> {
    #[cfg(feature = "qualification-spawn")]
    if let Some(fields) = bytes.strip_prefix(FORGE_SPAWN_PREFIX) {
        if !enabled {
            return Err("not_qualification");
        }
        return forge_spawn_request(fields).ok_or("malformed_request");
    }
    let (session, key) = spawn_request(enabled, bytes)?;
    Ok(SpawnRequest {
        session,
        key,
        #[cfg(feature = "qualification-spawn")]
        forge: None,
    })
}

#[cfg(feature = "qualification-spawn")]
fn forge_spawn_request(bytes: &[u8]) -> Option<SpawnRequest<'_>> {
    let mut fields = std::str::from_utf8(bytes)
        .ok()?
        .strip_suffix('\n')?
        .split(' ');
    let session = parse_operation_id(fields.next()?.as_bytes())?;
    let key = fields.next()?;
    if !valid_creature_key(key) {
        return None;
    }
    let position = MovementLocalPosition {
        x: fields.next()?.parse().ok()?,
        y: fields.next()?.parse().ok()?,
        floor: fields.next()?.parse().ok()?,
    };
    let classification = match fields.next()? {
        "influenced" => Some(ForgeCreature::new_influenced(fields.next()?.parse().ok()?)?),
        "fiendish" => Some(ForgeCreature::Fiendish),
        // The exact tile alone, also for a creature without a Forge difficulty.
        "ordinary" => None,
        _ => return None,
    };
    fields.next().is_none().then_some(SpawnRequest {
        session,
        key,
        forge: Some((position, classification)),
    })
}

fn spawn_rejected(reason: &str) -> String {
    format!("rejected reason={reason}")
}

fn spawn_refusal_warning(
    reason: &'static str,
    detail: Option<&str>,
) -> oteryn_error_codes::Line<'static> {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let line = Line::new(Level::Warn, "node", "qualification_spawn_refused")
        .field("reason", FieldValue::Token(reason));
    match detail {
        // Line's token renderer bounds and sanitizes every extension field.
        Some(detail) => line.field(
            "detail",
            FieldValue::Owned(detail.chars().take(200).collect()),
        ),
        None => line,
    }
}

/// Realises creature `key` next to the actor of `session` through the same fenced owner path
/// as the harness Rat, and answers `spawned <entity identity hex> <generation>`.
pub(super) async fn spawn(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    config: &NodeConfig,
    native: Option<&NativeGameplayState>,
    owners: Option<SpawnOwners<'_>>,
    bytes: &[u8],
) -> String {
    let refuse = |reason: &'static str, detail: Option<&str>| {
        emit(PROCESS, &spawn_refusal_warning(reason, detail));
        spawn_rejected(reason)
    };
    let request = match parse_spawn(config.qualification_fixture, bytes) {
        Ok(request) => request,
        Err(reason) => return refuse(reason, None),
    };
    let (Some(native), Some(owners)) = (native, owners) else {
        return refuse("native_unavailable", None);
    };
    Box::pin(spawn_placed(
        root, authority, proof, native, owners, request, refuse,
    ))
    .await
}

/// Observe live Forge actors without advancing the population owner.
#[cfg(any(test, feature = "qualification-spawn"))]
pub(super) async fn inspect_forge(
    config: &NodeConfig,
    owners: Option<SpawnOwners<'_>>,
    request: &[u8],
) -> Option<String> {
    if !config.qualification_fixture {
        return None;
    }
    let session = parse_operation_id(request.strip_prefix(b"inspect-forge ")?)?;
    let session = crate::foundation::GameSessionId::decode(&session).ok()?;
    let runtime = owners?.runtime.lock().await;
    runtime.positioned_player_for_session(session).ok()??;
    let marked: Vec<_> = runtime
        .positioned_actor_census()
        .ok()?
        .into_iter()
        .filter_map(|(actor, _, attached_session)| {
            if attached_session.is_some() {
                return None;
            }
            let snapshot = runtime.companion_snapshot(actor).ok()?;
            let stacks = snapshot.forge?.reward_stacks();
            Some(serde_json::json!({
                "identity": actor.placement_identity(),
                "generation": actor.actor_local_generation(),
                "x": snapshot.position.x,
                "y": snapshot.position.y,
                "floor": snapshot.position.floor,
                "stacks": stacks,
            }))
        })
        .collect();
    serde_json::to_string(&marked).ok()
}

#[cfg(any(test, feature = "qualification-spawn"))]
pub(super) async fn inspect_damage(
    config: &NodeConfig,
    owners: Option<SpawnOwners<'_>>,
    request: &[u8],
) -> Option<String> {
    if !config.qualification_fixture {
        return None;
    }
    let text = std::str::from_utf8(request).ok()?.strip_suffix('\n')?;
    let mut fields = text.split(' ');
    if fields.next()? != "inspect-damage" {
        return None;
    }
    let session =
        crate::foundation::GameSessionId::decode(&parse_operation_id(fields.next()?.as_bytes())?)
            .ok()?;
    let identity = super::super::operator_files::hex_bytes::<16>(fields.next()?).ok()?;
    let generation = fields.next()?.parse::<std::num::NonZeroU64>().ok()?.get();
    if fields.next().is_some() {
        return None;
    }
    let mut runtime = owners?.runtime.lock().await;
    runtime.positioned_player_for_session(session).ok()??;
    let actor = runtime
        .positioned_actor_census()
        .ok()?
        .into_iter()
        .find(|(actor, _, session)| {
            session.is_none()
                && actor.actor_local_generation() == generation
                && actor.placement_identity() == identity
        })?
        .0;
    let total = runtime
        .borrow_combat_death()
        .current_session_damage_shares(actor)
        .ok()?
        .into_iter()
        .find(|share| share.session == Some(session))
        .map_or(0, |share| share.total);
    let corpse = actor
        .corpse_identity()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Some(format!("damage {total} {corpse}"))
}

/// Take one creature out of the world without a death, a corpse or a reward. A living monster beside
/// a disconnected character keeps that character in the fight, so it is never released.
#[cfg(any(test, feature = "qualification-spawn"))]
pub(super) async fn dismiss(
    config: &NodeConfig,
    owners: Option<SpawnOwners<'_>>,
    request: &[u8],
) -> Option<String> {
    if !config.qualification_fixture {
        return None;
    }
    let text = std::str::from_utf8(request).ok()?.strip_suffix('\n')?;
    let mut fields = text.strip_prefix("dismiss ")?.split(' ');
    parse_operation_id(fields.next()?.as_bytes())?;
    let identity = super::super::operator_files::hex_bytes::<16>(fields.next()?).ok()?;
    let generation = fields.next()?.parse::<std::num::NonZeroU64>().ok()?.get();
    if fields.next().is_some() {
        return None;
    }
    let mut runtime = owners?.runtime.lock().await;
    let actor = runtime
        .positioned_actor_census()
        .ok()?
        .into_iter()
        .find(|(actor, _, session)| {
            session.is_none()
                && actor.actor_local_generation() == generation
                && actor.placement_identity() == identity
        })?
        .0;
    let key = runtime.current_live_creature_identity(actor).ok()?;
    let key = std::str::from_utf8(key).ok()?.to_owned();
    runtime
        .remove_quest_capture_subject(actor, &key, true)
        .ok()?;
    Some("dismissed".to_owned())
}

#[cfg(any(test, feature = "qualification-spawn"))]
async fn spawn_placed(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    native: &NativeGameplayState,
    owners: SpawnOwners<'_>,
    request: SpawnRequest<'_>,
    refuse: impl Fn(&'static str, Option<&str>) -> String,
) -> String {
    let budget = SpawnBudget::new(tokio::time::Instant::now());
    let placed = spawn_with_watchdog(budget.reply_deadline, async |published| {
        Box::pin(place(
            root, authority, proof, native, owners, request, budget, published,
        ))
        .await
    })
    .await;
    match placed {
        Ok(Ok(creature)) => {
            let identity = creature
                .actor
                .placement_identity()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            format!(
                "spawned {identity} {}",
                creature.actor.actor_local_generation()
            )
        }
        Ok(Err(refusal)) => refuse(refusal.token(), refusal.detail()),
        Err(_) => refuse("deadline", None),
    }
}

#[cfg(not(any(test, feature = "qualification-spawn")))]
async fn spawn_placed(
    _root: &DurabilityRoot,
    _authority: &ReconciledCharacterAuthority<'_, '_>,
    _proof: &NodeIncarnationProof,
    _native: &NativeGameplayState,
    _owners: SpawnOwners<'_>,
    _request: SpawnRequest<'_>,
    refuse: impl Fn(&'static str, Option<&str>) -> String,
) -> String {
    // The test-support owners are not in this build; only the qualification-spawn build places.
    refuse("not_qualification", None)
}

#[cfg(any(test, feature = "qualification-spawn"))]
#[derive(Clone, Copy)]
struct SpawnBudget {
    work_deadline: tokio::time::Instant,
    backend_deadline: tokio::time::Instant,
    release_deadline: tokio::time::Instant,
    reply_deadline: tokio::time::Instant,
}

#[cfg(any(test, feature = "qualification-spawn"))]
impl SpawnBudget {
    fn new(start: tokio::time::Instant) -> Self {
        Self {
            work_deadline: start + Duration::from_secs(8),
            backend_deadline: start + Duration::from_secs(9),
            release_deadline: start + Duration::from_millis(9_500),
            reply_deadline: start + Duration::from_secs(10),
        }
    }
}

#[cfg(any(test, feature = "qualification-spawn"))]
async fn spawn_with_watchdog<T>(
    deadline: tokio::time::Instant,
    operation: impl AsyncFnOnce(&mut Option<T>) -> Result<(), wild_spawn::SpawnRefusal>,
) -> Result<Result<T, wild_spawn::SpawnRefusal>, tokio::time::error::Elapsed> {
    let mut published = None;
    let result = tokio::time::timeout_at(deadline, operation(&mut published)).await;
    if let Some(published) = published {
        if result.is_err() {
            spawn_cleanup_warning("watchdog", "deadline_after_publication");
        }
        return Ok(Ok(published));
    }
    result.map(|result| {
        result.and(Err(wild_spawn::SpawnRefusal::Fence(
            "qualification spawn produced no receipt".into(),
        )))
    })
}

#[cfg(any(test, feature = "qualification-spawn"))]
#[allow(clippy::too_many_arguments)]
async fn place(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    native: &NativeGameplayState,
    owners: SpawnOwners<'_>,
    request: SpawnRequest<'_>,
    budget: SpawnBudget,
    published: &mut Option<crate::foundation::CompanionSnapshot>,
) -> Result<(), wild_spawn::SpawnRefusal> {
    let fence = wild_spawn::SpawnRefusal::Fence;
    let session = crate::foundation::GameSessionId::decode(&request.session)
        .map_err(|_| wild_spawn::SpawnRefusal::SessionUnknown)?;
    let placement = wild_spawn::Placement::Adjacent(session);
    #[cfg(feature = "qualification-spawn")]
    let placement = match request.forge {
        Some((position, classification)) => wild_spawn::Placement::Forge {
            session,
            position,
            classification,
        },
        None => placement,
    };
    let key = request.key;
    // W10 needs a real lethal swing in the wire budget. The PostgreSQL Primal
    // cutoff case likewise stages positive HP before the ordinary attack.
    let (key, starting_health) = if key == "oteryn:qualification.w10-primal" {
        ("oteryn:creature.the_primal_menace", Some(1_000))
    } else {
        (key, None)
    };
    let source = wild_spawn::next_command_source()?;
    let mut runtime = owners.runtime.lock().await;
    let mut plan = Some(wild_spawn::snapshot_spawn(
        owners.room,
        native,
        &mut runtime,
        key,
        placement,
    )?);
    drop(runtime);
    let acquire_holder = async || acquire_spawn_holder(root, budget.work_deadline).await;
    let mut holder = acquire_holder().await?;
    let eligible = spawn_transaction(&mut holder, budget, true, async |tx| {
        let plan = plan
            .as_ref()
            .ok_or_else(|| fence("missing qualification spawn plan".into()))?;
        wild_spawn::read_spawn_tiles(tx, root, authority, proof, plan).await
    })
    .await;
    let mut eligible = match eligible {
        SpawnTransaction::Clean(Ok(eligible)) => eligible,
        failure => {
            let result = finish_spawn_holder(holder, budget, failure).await.map(drop);
            if result.is_err() {
                root.request_ready();
            }
            return result;
        }
    };

    let result = retry_spawn_collisions(
        holder,
        budget,
        published,
        async || {
            // Gameplay can hold the runtime while waiting on Ground.
            drop(
                tokio::time::timeout_at(budget.work_deadline, owners.runtime.lock())
                    .await
                    .map_err(|_| fence("qualification spawn runtime deadline".into()))?,
            );
            acquire_holder().await
        },
        async |tx| {
            let fresh = wild_spawn::read_spawn_tiles(
                tx,
                root,
                authority,
                proof,
                plan.as_ref()
                    .ok_or_else(|| fence("missing qualification spawn plan".into()))?,
            )
            .await?;
            if let Ok(mut runtime) = owners.runtime.try_lock() {
                if tokio::time::Instant::now() >= budget.work_deadline {
                    return Err(fence("qualification spawn publication deadline".into()));
                }
                let plan = plan
                    .take()
                    .ok_or_else(|| fence("missing qualification spawn plan".into()))?;
                let tiles = publication_candidates(fresh, std::mem::take(&mut eligible));
                let mut creature =
                    wild_spawn::publish_spawn(&mut runtime, plan, source, key, &tiles)?;
                if let Some(health) = starting_health {
                    runtime
                        .set_test_creature_health(creature.actor, health)
                        .map_err(|error| fence(format!("W10 fixture health: {error:?}")))?;
                    creature.health = health;
                }
                return Ok(Some(creature));
            }
            Ok(None)
        },
    )
    .await;
    if result.is_err() {
        root.request_ready();
    }
    result
}

#[cfg(any(test, feature = "qualification-spawn"))]
async fn acquire_spawn_holder(
    root: &DurabilityRoot,
    deadline: tokio::time::Instant,
) -> Result<sqlx::pool::PoolConnection<sqlx::Postgres>, wild_spawn::SpawnRefusal> {
    let fence =
        |error| wild_spawn::SpawnRefusal::Fence(format!("qualification spawn holder: {error:?}"));
    let mut waiting = None;
    let mut owner = None;
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err(owner.map_or_else(
                || fence(DurabilityError::RootNotReady),
                wild_spawn::SpawnRefusal::HolderBusy,
            ));
        }
        let (acquired, contended) =
            oteryn_gameplay_durability::durability::with_holder_contention(async {
                root.checkout_ready().checkout_outcome()
            })
            .await;
        match acquired {
            crate::durability::CheckoutOutcome::Acquired(holder) => return Ok(holder),
            crate::durability::CheckoutOutcome::Busy(_) if contended => {
                owner = Some(
                    root.holder_owner_description()
                        .unwrap_or_else(|| "holder returned during checkout retry".into()),
                );
            }
            crate::durability::CheckoutOutcome::Busy(_) => {}

            crate::durability::CheckoutOutcome::Failed(error) => return Err(fence(error)),
        }
        // Hold priority and a FIFO turn only while retrying the checkout.
        if waiting.is_none() {
            waiting = Some((
                root.foreground_demand().map_err(fence)?,
                root.holder_waiter(),
            ));
        }
        let now = tokio::time::Instant::now();
        let latest = (now + Duration::from_millis(250)).min(deadline);
        if !root.wait_holder_turn(now, latest).await {
            // A retired connection has no turn to wait for. The node's maintenance
            // can re-establish it and signal readiness within the same retry window.
            root.wait_holder_retry(now, latest).await;
        }
    }
}

#[cfg(any(test, feature = "qualification-spawn"))]
async fn begin_spawn_transaction(
    holder: &mut sqlx::pool::PoolConnection<sqlx::Postgres>,
    backend_deadline: tokio::time::Instant,
) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, wild_spawn::SpawnRefusal> {
    let fence = wild_spawn::SpawnRefusal::Fence;
    let setup = Duration::from_millis(500);
    let started = tokio::time::Instant::now();
    // Reserve one setup round trip between the server timer and the backend
    // cutoff. A slower setup may have armed the timer late, so take no locks.
    let tx = crate::durability::spell_item_transaction::begin_spell_owner_transaction(
        holder,
        backend_deadline - setup,
    )
    .await
    .map_err(|error| fence(format!("qualification spawn transaction: {error:?}")))?;
    if started.elapsed() >= setup {
        return Err(fence(
            "qualification spawn transaction setup deadline".into(),
        ));
    }
    Ok(tx)
}

#[cfg(any(test, feature = "qualification-spawn"))]
enum SpawnTransaction<T> {
    Clean(Result<T, wild_spawn::SpawnRefusal>),
    Uncertain(wild_spawn::SpawnRefusal),
}

#[cfg(any(test, feature = "qualification-spawn"))]
async fn retry_spawn_collisions<T>(
    mut holder: sqlx::pool::PoolConnection<sqlx::Postgres>,
    budget: SpawnBudget,
    published: &mut Option<T>,
    mut reacquire: impl AsyncFnMut() -> Result<
        sqlx::pool::PoolConnection<sqlx::Postgres>,
        wild_spawn::SpawnRefusal,
    >,
    mut attempt: impl AsyncFnMut(
        &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<Option<T>, wild_spawn::SpawnRefusal>,
) -> Result<(), wild_spawn::SpawnRefusal> {
    loop {
        spawn_collision(holder, budget, published, &mut attempt).await?;
        if published.is_some() {
            return Ok(());
        }
        holder = reacquire().await?;
    }
}

#[cfg(any(test, feature = "qualification-spawn"))]
async fn spawn_transaction<T>(
    holder: &mut sqlx::pool::PoolConnection<sqlx::Postgres>,
    budget: SpawnBudget,
    commit: bool,
    operation: impl AsyncFnOnce(
        &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<T, wild_spawn::SpawnRefusal>,
) -> SpawnTransaction<T> {
    let fence = wild_spawn::SpawnRefusal::Fence;
    let mut phase = "transaction_begin";
    let outcome = tokio::time::timeout_at(budget.work_deadline, async {
        let mut tx = match begin_spawn_transaction(holder, budget.backend_deadline).await {
            Ok(tx) => tx,
            Err(error) => return SpawnTransaction::Uncertain(error),
        };
        phase = "transaction_work";
        let result = operation(&mut tx).await;
        phase = "transaction_release";
        let released = if commit && result.is_ok() {
            tx.commit().await
        } else {
            tx.rollback().await
        };
        if let Err(error) = released {
            spawn_cleanup_warning(phase, &format!("{error:?}"));
            return SpawnTransaction::Uncertain(result.err().unwrap_or_else(|| {
                fence("qualification spawn transaction release failed".into())
            }));
        }
        SpawnTransaction::Clean(result)
    })
    .await;
    match outcome {
        Ok(result) => result,
        Err(_) => {
            spawn_cleanup_warning(phase, "work_deadline");
            SpawnTransaction::Uncertain(fence(format!("qualification spawn {phase} deadline")))
        }
    }
}

#[cfg(any(test, feature = "qualification-spawn"))]
async fn spawn_collision<T>(
    mut holder: sqlx::pool::PoolConnection<sqlx::Postgres>,
    budget: SpawnBudget,
    published: &mut Option<T>,
    operation: impl AsyncFnOnce(
        &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<Option<T>, wild_spawn::SpawnRefusal>,
) -> Result<(), wild_spawn::SpawnRefusal> {
    let result = spawn_transaction(&mut holder, budget, false, async |tx| {
        *published = operation(tx).await?;
        Ok(())
    })
    .await;
    finish_spawn_holder(holder, budget, result).await
}

#[cfg(any(test, feature = "qualification-spawn"))]
async fn finish_spawn_holder<T>(
    mut holder: sqlx::pool::PoolConnection<sqlx::Postgres>,
    budget: SpawnBudget,
    transaction: SpawnTransaction<T>,
) -> Result<T, wild_spawn::SpawnRefusal> {
    use sqlx::pool::PoolConnectionReturnDisposition;
    let result = match transaction {
        SpawnTransaction::Clean(result) => result,
        SpawnTransaction::Uncertain(error) => {
            // An unacknowledged BEGIN can leave a live transaction that SQLx
            // has not recorded. Retire the socket before releasing the slot.
            drop(holder.detach());
            spawn_cleanup_warning("holder_retired", error.detail().unwrap_or(error.token()));
            return Err(error);
        }
    };
    let (disposition, cause) = holder
        .return_to_pool_observed_until_with_cause(budget.release_deadline.into_std())
        .await;
    match disposition {
        PoolConnectionReturnDisposition::ReturnedToIdle => result,
        _ => {
            let cause = cause.unwrap_or("unknown");
            spawn_cleanup_warning("pool_return", cause);
            result.and(Err(wild_spawn::SpawnRefusal::Fence(format!(
                "qualification spawn pool return: {cause}"
            ))))
        }
    }
}

#[cfg(any(test, feature = "qualification-spawn"))]
fn spawn_cleanup_warning(phase: &'static str, cause: &str) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    emit(
        PROCESS,
        &Line::new(Level::Warn, "node", "qualification_spawn_cleanup_failed")
            .field("phase", FieldValue::Token(phase))
            .field(
                "cause",
                FieldValue::Owned(cause.chars().take(200).collect()),
            ),
    );
}

#[cfg(any(test, feature = "qualification-spawn"))]
fn publication_candidates<T: PartialEq>(fresh: Vec<T>, mut committed: Vec<T>) -> Vec<T> {
    committed.retain(|candidate| fresh.contains(candidate));
    committed
}

/// This fixture emits only classified errors/static context, never request bytes or node proof.
fn refusal_warning(
    session: &[u8; 16],
    profile: &str,
    error: &(dyn std::error::Error + 'static),
) -> oteryn_error_codes::Line<'static> {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let text = error.to_string();
    // Suppress common credential-bearing forms if a future adapter adds raw diagnostic text.
    let lower = text.to_ascii_lowercase();
    let sensitive = [
        "://",
        "password",
        "token:",
        "token=",
        "token(",
        "secret",
        "authorization:",
        "authorization=",
        "bearer ",
        "private key",
        "credential",
        "seed",
        "-----begin",
    ]
    .iter()
    .any(|marker| lower.contains(marker));
    let reason = if sensitive {
        "redacted_sensitive_error".to_owned()
    } else {
        text.chars().take(200).collect()
    };
    // Line's token renderer additionally bounds and sanitizes every extension field.
    Line::new(Level::Warn, "node", "qualification_fixture_refused")
        .field("reason", FieldValue::Owned(reason))
        .field("session", FieldValue::Owned(uuid_text(session)))
        .field("profile", FieldValue::Owned(profile.to_owned()))
}

#[allow(clippy::too_many_arguments)] // Fixture inputs plus the live Premium owner.
async fn prepare_build(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    config: &NodeConfig,
    native: &NativeGameplayState,
    session: [u8; 16],
    profile: &str,
    premium: Option<&crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator>,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let session = crate::foundation::GameSessionId::decode(&session)?;
    let _foreground = root.foreground_demand()?;
    // Independently resolve current admission, never synthesize a fence from
    // fixture SQL or expose the node proof to the client process.
    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(root.clone());
    let current = qualification_build::retry_holder(
        Some(root),
        deadline,
        qualification_build::pass_refused,
        async || store.current_session(session).await,
    )
    .await
    .map_err(|error| format!("qualification admission: {error:?}"))?;
    let scope = current.current_runtime_scope();
    if Some(*scope.world_id().as_bytes()) != super::super::uuid_bytes(&config.scope.world_id)
        || scope.channel_id().map(|id| *id.as_bytes())
            != super::super::uuid_bytes(&config.scope.channel_id)
    {
        return Err("qualification scope mismatch".into());
    }
    #[cfg(feature = "qualification-spawn")]
    if let Some(delivery) = p04_delivery_profile(profile) {
        return prepare_p04_delivery(root, authority, proof, &current, native, delivery, deadline)
            .await;
    }
    let character = crate::domain::CharacterId::from_bytes(
        *current.current_character_lease().character_id().as_bytes(),
    )
    .map_err(|error| format!("qualification character: {error:?}"))?;
    let fence = crate::durability::item_transfer::CurrentCharacterItemFence {
        character_id: character,
        game_session_id: current.current_game_session_id(),
        connection_generation: current.current_connection_generation(),
        character_lease_generation: current.current_character_lease().generation(),
        runtime_scope: current.current_runtime_scope(),
        scope_ownership_generation: current.current_scope_generation(),
    };
    if let Some(items) = fixture_items(profile) {
        return prepare_items(
            root,
            authority,
            proof,
            fence,
            native,
            deadline,
            &items,
            FIXTURE_ITEMS_COMMAND_BASE,
            true,
        )
        .await;
    }
    let item_fixture: Option<(&[(u32, u32)], u64)> = match profile {
        "i12" => Some((&[(3456, 1), (10310, 1)], u64::MAX)),
        #[cfg(feature = "qualification-spawn")]
        // Keep this range below the existing fixture mint slots.
        "w19a-shop" => Some((&[(3035, 2)], u64::MAX - 16)),
        _ => None,
    };
    if let Some((items, command_id_base)) = item_fixture {
        return prepare_items(
            root,
            authority,
            proof,
            fence,
            native,
            deadline,
            items,
            command_id_base,
            false,
        )
        .await;
    }
    if profile == "premium" {
        #[cfg(feature = "qualification-spawn")]
        {
            if current.session_state() != crate::foundation::GameSessionState::Active {
                return Err("qualification Premium requires an active session".into());
            }
            if !config
                .premium_activation
                .as_ref()
                .is_some_and(|record| record.activation_id == "node-boot-fixture-premium")
            {
                return Err("qualification Premium activation absent".into());
            }
            let record = qualification_build::retry_holder(
                Some(root),
                deadline,
                qualification_build::authority_busy,
                async || root.read_current_character(authority, character).await,
            )
            .await
            .map_err(qualification_build::debug)?;
            if !matches!(
                uuid_text(record.account_id.as_bytes()).as_str(),
                "01934f10-7c00-7000-8000-000000000004"
                    | "01934f10-7c00-7000-8000-000000000023"
                    | "01934f10-7c00-7000-8000-000000000094"
                    | "01934f10-7c00-7000-8000-000000000095"
            ) {
                return Err("qualification Premium requires an approved fixture account".into());
            }
            return grant_premium(root, premium, *record.account_id.as_bytes(), deadline).await;
        }
        #[cfg(not(feature = "qualification-spawn"))]
        return Err("qualification Premium support absent".into());
    }
    #[cfg(not(feature = "qualification-spawn"))]
    let _ = premium;
    let interpretation = qualification_build::retry_holder(
        Some(root),
        deadline,
        qualification_build::authority_busy,
        async || {
            root.read_character_root_interpretation(authority, character)
                .await
        },
    )
    .await
    .map_err(|error| format!("qualification interpretation: {error:?}"))?
    .ok_or("qualification interpretation unavailable")?;
    let [profile_revision, ruleset_revision, content_revision, _] = interpretation.revisions();
    let progression = native
        .progression()
        .ok_or("qualification progression unavailable")?;
    let policy = progression.policy_for(profile_revision, ruleset_revision, content_revision)?;
    let spec = fixture_build_spec(profile, character.as_bytes(), policy.context.clone())
        .ok_or("qualification build profile unavailable")?;
    qualification_build::prepare_character_with_policy_until(
        root, authority, proof, &current, spec, policy, deadline,
    )
    .await?;
    #[cfg(feature = "qualification-spawn")]
    if profile == P11_LEADER_PROFILE {
        crate::qualification_w13::prepare_sword_skill(
            root,
            authority,
            proof,
            &current,
            content_revision,
            P11_LEADER_SWORD_SKILL,
            fixture_occurrence(character.as_bytes(), profile, b"sword-skill"),
            deadline,
        )
        .await?;
    }
    #[cfg(feature = "qualification-spawn")]
    if profile == "q_w13" {
        crate::qualification_w13::prepare_sword_skill(
            root,
            authority,
            proof,
            &current,
            content_revision,
            crate::qualification_w13::W13_SWORD_SKILL,
            fixture_occurrence(character.as_bytes(), profile, b"sword-skill"),
            deadline,
        )
        .await?;
        return prepare_items(
            root,
            authority,
            proof,
            fence,
            native,
            deadline,
            &[
                (crate::qualification_w13::W13_HUNTER_SWORD_ID, 1),
                (3003, 1),
                (3457, 1),
            ],
            u64::MAX,
            false,
        )
        .await;
    }
    let funded_gear;
    let gear: &[(u32, u32)] = if profile == "w10-primal" {
        qualification_build::prepare_w10_axe(
            root,
            authority,
            proof,
            &current,
            content_revision,
            fixture_occurrence(character.as_bytes(), profile, b"axe-training"),
            deadline,
        )
        .await?;
        &[(7434, 1), (3003, 1), (3457, 1)]
    } else if profile == "g23" {
        funded_gear = g23_gear()?;
        &funded_gear
    } else if profile == "gem-use" {
        &GEM_USE_GEAR
    } else if matches!(profile, "c20a" | "w09-aid-audit") {
        // These rows assert the exact starter custody, so the build adds no Item.
        &[]
    } else if profile == "c16c-sorcerer" {
        &[(3276, 1), (3003, 1), (3457, 1), (3035, 4)]
    } else {
        &STANDARD_GEAR
    };
    prepare_items(
        root,
        authority,
        proof,
        fence,
        native,
        deadline,
        gear,
        u64::MAX,
        false,
    )
    .await
}

const STANDARD_GEAR: [(u32, u32); 3] = [(3276, 1), (3003, 1), (3457, 1)];

/// Both live gem recipes' inputs after the standard gear; USE needs them in the carried backpack.
const GEM_USE_GEAR: [(u32, u32); 6] = [
    (3276, 1),
    (3003, 1),
    (3457, 1),
    (676, 2),
    (8077, 1),
    (9020, 1),
];

fn g23_gear() -> Result<[(u32, u32); 4], Box<dyn std::error::Error>> {
    let coin = crate::domain::currency::Coin::Crystal;
    let price = oteryn_gameplay_progression::promotion::PROMOTION_PRICE;
    if !price.is_multiple_of(coin.worth()) {
        return Err("promotion price is not a whole number of crystal coins".into());
    }
    let coin_id = coin
        .production_key()
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("promotion coin definition")?
        .parse()?;
    let [axe, rope, shovel] = STANDARD_GEAR;
    Ok([
        axe,
        rope,
        shovel,
        (coin_id, u32::try_from(price / coin.worth())?),
    ])
}

pub(crate) fn fixture_build_spec<'a>(
    profile: &'a str,
    character: &[u8; 16],
    context: crate::domain::progression::ProgressionRevisionContext<String>,
) -> Option<qualification_build::QualificationBuildSpec<'a>> {
    let (vocation, level, exact_level) = spell_build(profile)?;
    let occurrence_profile = if level == 100 { vocation } else { profile };
    Some(qualification_build::QualificationBuildSpec {
        vocation,
        level,
        exact_level,
        near_next_level: profile == NEAR_LEVEL_EIGHT_PROFILE,
        magic_seed: match profile {
            "c16c-sorcerer" => Some(4),
            // Paralyze needs a druid with magic level 18, the highest of the field runes cast.
            "rune-druid" => Some(18),
            // Convince Creature needs magic level 5, the highest of the companion and item runes.
            "rune-sorcerer" => Some(5),
            _ => None,
        }
        .map(|level| (level, fixture_occurrence(character, profile, b"magic"))),
        context,
        xp_occurrence: fixture_occurrence(character, occurrence_profile, b"xp"),
        build_occurrence: fixture_occurrence(character, occurrence_profile, b"vocation"),
    })
}

// Stable, domain-separated occurrence IDs give retries an exact retained receipt.
fn fixture_occurrence(character: &[u8; 16], vocation: &str, phase: &[u8]) -> [u8; 16] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::new()
        .chain_update(b"oteryn:node-boot-fixture:v1:")
        .chain_update(character)
        .chain_update(vocation.as_bytes())
        .chain_update(b":")
        .chain_update(phase)
        .finalize();
    let mut result = [0; 16];
    result.copy_from_slice(&digest[..16]);
    result[6] = (result[6] & 0x0f) | 0x70;
    result[8] = (result[8] & 0x3f) | 0x80;
    result
}

#[cfg(any(test, feature = "qualification-spawn"))]
pub(crate) async fn reserve_p04_delivery_bag(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    request: &crate::durability::reward_claim_mint::RewardClaimMintRequest,
    weights: &dyn crate::durability::item_transfer::ItemWeightLookup,
    deadline: tokio::time::Instant,
) -> Result<
    crate::durability::reward_claim_mint::RewardClaimMintCandidate,
    crate::durability::reward_claim_mint::RewardClaimMintError,
> {
    use crate::durability::reward_claim_mint::RewardClaimMintError;
    DurabilityRoot::with_holder_owner(qualification_build::retry_holder(
        Some(root),
        deadline,
        |error| {
            matches!(error, RewardClaimMintError::Unavailable(error) if qualification_build::pass_refused(error))
        },
        async || {
            root.freeze_reward_claim_mint_weighted(
                authority,
                proof,
                fence,
                request.clone(),
                weights,
            )
            .await
        },
    ))
    .await
}

/// The content revision a weighed mint must carry: the digest its item weights come from.
pub(crate) fn p04_delivery_weight_revision(digest: [u8; 32]) -> String {
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("sha256:{hex}")
}

#[cfg(feature = "qualification-spawn")]
async fn prepare_p04_delivery(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    current: &crate::foundation::GameSessionAuthoritySnapshot<
        crate::foundation::AuthenticatedTransportRefV1,
    >,
    native: &NativeGameplayState,
    id: u32,
    deadline: tokio::time::Instant,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::domain::item_definition::ItemStackClass;
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::item_transfer::CurrentCharacterItemFence;
    use crate::durability::reward_claim_mint::{RewardClaimMintContent, RewardClaimMintRequest};
    use oteryn_gameplay_items::item_ref_admission::generation_item_facts;

    let character = crate::domain::CharacterId::from_bytes(
        *current.current_character_lease().character_id().as_bytes(),
    )
    .map_err(qualification_build::debug)?;
    let deadline = deadline.min(tokio::time::Instant::now() + Duration::from_secs(5));
    let record = qualification_build::retry_holder(
        Some(root),
        deadline,
        qualification_build::authority_busy,
        async || root.read_current_character(authority, character).await,
    )
    .await
    .map_err(qualification_build::debug)?;
    if !P04_DELIVERY_ACCOUNTS.contains(&uuid_text(record.account_id.as_bytes()).as_str())
        || current.session_state() != crate::foundation::GameSessionState::Active
        || current.current_transport().is_none()
    {
        return Err("P04 delivery fixture requires the dedicated active admission".into());
    }
    let fence = CurrentCharacterItemFence {
        character_id: character,
        game_session_id: current.current_game_session_id(),
        connection_generation: current.current_connection_generation(),
        character_lease_generation: current.current_character_lease().generation(),
        runtime_scope: current.current_runtime_scope(),
        scope_ownership_generation: current.current_scope_generation(),
    };
    let inventory = qualification_build::retry_holder(
        Some(root),
        deadline,
        |error| {
            matches!(
                error,
                crate::durability::item_use::ItemUseError::Unavailable(error) if qualification_build::pass_refused(error)
            )
        },
        async || root.read_item_use_inventory(authority, proof, fence).await,
    )
    .await
    .map_err(qualification_build::debug)?;
    let bag = inventory
        .backpack
        .as_ref()
        .ok_or("P04 main backpack absent")?;
    let backpack = generation_item_facts(native, &bag.backpack.definition)
        .map_err(qualification_build::debug)?;
    let index = native.item_index().ok_or("P04 item index absent")?;
    let facts = |id: u32| {
        let key = format!("oteryn:item.tibia.i{id}");
        let definition = TypedDefinitionRef {
            family: "Item".into(),
            revision_ref: index
                .revision(&key)
                .ok_or("P04 item revision absent")?
                .into(),
            production_key: key,
        };
        generation_item_facts(native, &definition).map_err(qualification_build::debug)
    };
    let reference = std::num::NonZeroU32::new(id).ok_or("P04 delivery item reference is zero")?;
    let (key, revision) = index
        .definition_at(reference)
        .ok_or("P04 delivery item not in active index")?;
    let delivery_item = oteryn_gameplay_quests::quest::task_board::full::DELIVERY_ITEMS
        .iter()
        .find(|entry| {
            native
                .item_policy_for_source_id(u32::from(entry.item_id))
                .is_some_and(|policy| {
                    let definition = &policy.record().production_definition;
                    definition.production_key == key && definition.revision_ref == revision
                })
        });
    let count = *delivery_item
        .ok_or("P04 item is not in the active delivery catalogue")?
        .quantity
        .end();
    let item = generation_item_facts(
        native,
        &TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: revision.into(),
        },
    )
    .map_err(qualification_build::debug)?;
    let maximum = match item.stack {
        ItemStackClass::NonStackable => 1,
        ItemStackClass::Stackable { proven_maximum } => proven_maximum.unwrap_or(100),
        ItemStackClass::Unknown => return Err("P04 delivery item stack class unknown".into()),
    };
    if maximum == 0 {
        return Err("P04 delivery item stack capacity is zero".into());
    }
    let mut remaining = count;
    let mut contents = Vec::new();
    while remaining != 0 {
        let quantity = remaining.min(maximum);
        contents.push(RewardClaimMintContent {
            item: item.clone(),
            quantity,
            key_number: None,
            text: None,
            fluid_subtype: None,
            charges_remaining: None,
        });
        remaining -= quantity;
    }
    let request = RewardClaimMintRequest {
        cooldown_hours: None,
        command: crate::foundation::CommandRef::new(
            fence.game_session_id,
            crate::foundation::CommandId::new(
                u64::MAX - (1 << 40) - (u64::from(id) << 16) - u64::from(count),
            )?,
        ),
        claim: TypedDefinitionRef {
            family: "RewardClaim".into(),
            production_key: fixture_gear_claim(
                fence.game_session_id,
                &format!("p04-i{id}-{count}"),
            ),
            revision_ref: "qualification-v1".into(),
        },
        source_placement: "oteryn:qualification.node-boot".into(),
        item: facts(2854)?,
        quantity: 1,
        contents,
        backpack_outputs: false,
        additional_items: Vec::new(),
        root_text: None,
        root_fluid_subtype: None,
        root_charges_remaining: None,
        backpack,
        content_revision: p04_delivery_weight_revision(native.source_digest()),
        ruleset_revision: inventory.ruleset_revision,
        sim_revision: "qualification-v1".into(),
        achievement: None,
        quest_transition: None,
        key_number: None,
    };
    let weights = FixtureItemContent(native);
    let mut candidate =
        reserve_p04_delivery_bag(root, authority, proof, fence, &request, &weights, deadline)
            .await
            .map_err(|error| format!("P04 delivery bag reserve: {error:?}"))?;
    let (outcome, _) = root
        .commit_reward_claim_mint_weighted_noticed(
            authority,
            proof,
            fence,
            &mut candidate,
            None,
            &weights,
        )
        .await
        .map_err(|error| format!("P04 delivery bag commit: {error:?}"))?;
    fixture_item_committed(outcome, 1)?;
    Ok(())
}

// Fixture claims use the ordinary fenced/audited reward owner, never SQL item
// inserts. They are setup evidence only, not proof of player chest interaction.
// `exact` (the `items:` request) mints every requested piece; otherwise an Item
// the character already carries in the requested count is skipped.
#[allow(clippy::too_many_arguments)] // The selected fixture gear uses the existing fenced claim.
async fn prepare_items(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    native: &NativeGameplayState,
    deadline: tokio::time::Instant,
    item_ids: &[(u32, u32)],
    command_id_base: u64,
    exact: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::reward_claim_mint::RewardClaimMintRequest;
    use oteryn_gameplay_items::item_ref_admission::generation_item_facts;

    let read_inventory = async || {
        qualification_build::retry_holder(
            Some(root),
            deadline,
            |error| {
                matches!(error, crate::durability::item_use::ItemUseError::Unavailable(
                        error) if qualification_build::pass_refused(error))
            },
            async || root.read_item_use_inventory(authority, proof, fence).await,
        )
        .await
        .map_err(|error| format!("qualification inventory: {error:?}"))
    };
    let mut inventory = read_inventory().await?;
    if inventory.backpack.is_none() {
        use crate::durability::starter_grant::{StarterGrantOutcome, StarterTemplate};
        let template = StarterTemplate {
            key: fixture_gear_claim(fence.game_session_id, "backpack"),
            ..StarterTemplate::main()
        };
        let outcome = qualification_build::retry_holder(
            Some(root),
            deadline,
            qualification_build::pass_refused,
            async || {
                root.grant_starter_items(
                    authority,
                    proof,
                    &fence,
                    &FixtureItemContent(native),
                    &template,
                )
                .await
            },
        )
        .await
        .map_err(|error| format!("qualification backpack recovery: {error:?}"))?;
        if outcome == StarterGrantOutcome::NotAdmitted {
            return Err("qualification backpack recovery was not admitted".into());
        }
        inventory = read_inventory().await?;
    }
    let bag = inventory
        .backpack
        .as_ref()
        .ok_or("qualification backpack missing after recovery")?;
    let backpack = generation_item_facts(native, &bag.backpack.definition)
        .map_err(|error| format!("qualification backpack: {error:?}"))?;
    let index = native
        .item_index()
        .ok_or("qualification Item index missing")?;
    let mut unknown = Vec::new();
    for (ordinal, &(id, quantity)) in item_ids.iter().enumerate() {
        let key = format!("oteryn:item.tibia.i{id}");
        let definition = TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.clone(),
            revision_ref: index
                .revision(&key)
                .ok_or("qualification Item absent")?
                .into(),
        };
        // A gem recipe input counts only as a direct entry of the carried backpack.
        if !exact
            && bag
                .entries
                .iter()
                .map(|entry| &entry.item)
                .chain(inventory.equipment.iter().filter(|_| {
                    !GEM_USE_GEAR[STANDARD_GEAR.len()..]
                        .iter()
                        .any(|&(input, _)| input == id)
                }))
                .any(|existing| existing.definition == definition && existing.quantity >= quantity)
        {
            continue;
        }
        let item = generation_item_facts(native, &definition)
            .map_err(|error| format!("qualification Item {key}: {error:?}"))?;
        if exact && item.stack == crate::durability::item_transfer::ItemStackClass::Unknown {
            unknown.push(id);
            continue;
        }
        let pieces = if exact {
            let stackable =
                item.stack != crate::durability::item_transfer::ItemStackClass::NonStackable;
            fixture_item_pieces(command_id_base, ordinal, id, quantity, stackable)
                .ok_or("qualification Item request out of bounds")?
        } else {
            vec![(format!("i{id}"), command_id_base - ordinal as u64, quantity)]
        };
        // Within one admission a retry replays each piece's receipt under its own command.
        for (claim, command, quantity) in pieces {
            let request = RewardClaimMintRequest {
                cooldown_hours: None,
                backpack_outputs: false,
                additional_items: Vec::new(),
                // Reserved fixture ids cannot collide with the client's low command ids.
                command: crate::foundation::CommandRef::new(
                    fence.game_session_id,
                    crate::foundation::CommandId::new(command)?,
                ),
                claim: TypedDefinitionRef {
                    family: "RewardClaim".into(),
                    production_key: fixture_gear_claim(fence.game_session_id, &claim),
                    revision_ref: "qualification-v1".into(),
                },
                source_placement: "oteryn:qualification.node-boot".into(),
                item: item.clone(),
                quantity,
                contents: Vec::new(),
                root_text: None,
                root_fluid_subtype: None,
                root_charges_remaining: None,
                backpack: backpack.clone(),
                // A container is minted through the weighed claim, which is pinned to the weights.
                content_revision: if item.container_capacity.is_some() {
                    p04_delivery_weight_revision(native.source_digest())
                } else {
                    inventory.content_revision.clone()
                },
                ruleset_revision: inventory.ruleset_revision.clone(),
                sim_revision: "qualification-v1".into(),
                achievement: None,
                quest_transition: None,
                key_number: None,
            };
            mint_fixture_item(root, authority, proof, fence, native, deadline, request)
                .await
                .map_err(|error| format!("qualification Item {id}: {error}"))?;
        }
    }
    if !unknown.is_empty() {
        return Err(format!("qualification Item {unknown:?}: UnknownStackClass").into());
    }
    Ok(())
}

/// The mints of the `ordinal`th `items:` entry: `(claim suffix, command id, quantity)`. The mint
/// holds a non-stackable Item to a stack of one, so its count becomes one-piece mints, each under
/// its own claim and command. Entry `ordinal` owns the ids `base - ordinal * FIXTURE_ITEM_QUANTITY`
/// downward, one per piece, so every piece of a request has its own id at or below `base`.
fn fixture_item_pieces(
    base: u64,
    ordinal: usize,
    id: u32,
    quantity: u32,
    stackable: bool,
) -> Option<Vec<(String, u64, u32)>> {
    if ordinal >= FIXTURE_ITEM_ENTRIES || !(1..=FIXTURE_ITEM_QUANTITY).contains(&quantity) {
        return None;
    }
    let first =
        base.checked_sub(u64::try_from(ordinal).ok()? * u64::from(FIXTURE_ITEM_QUANTITY))?;
    if stackable {
        return Some(vec![(format!("i{id}"), first, quantity)]);
    }
    (0..quantity)
        .map(|piece| {
            Some((
                format!("i{id}.{piece}"),
                first.checked_sub(u64::from(piece))?,
                1,
            ))
        })
        .collect()
}

// A successful setup reloads through a new admission. Inventory determines
// what gear needs replacement (an `items:` request mints all it names); within
// one admission, retries use the same receipt.
pub(crate) fn fixture_gear_claim(session: crate::foundation::GameSessionId, item: &str) -> String {
    let session = u128::from_be_bytes(*session.as_bytes());
    format!("oteryn:qualification.gear.{item}:{session:032x}")
}

struct FixtureItemContent<'a>(&'a NativeGameplayState);

impl crate::durability::item_transfer::ItemWeightLookup for FixtureItemContent<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.0.source_digest()
    }

    fn weight_of(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Result<u32, crate::durability::item_transfer::ItemWeightRefused> {
        use crate::durability::item_transfer::ItemWeightRefused;
        oteryn_gameplay_items::item_ref_admission::generation_item_facts(self.0, definition)
            .map_err(|_| ItemWeightRefused::DefinitionMismatch)?
            .weight
            .ok_or(ItemWeightRefused::Unknown)
    }
}

impl crate::durability::item_loop_move::ItemLoopContent for FixtureItemContent<'_> {
    fn loop_content_digest(&self) -> [u8; 32] {
        self.0.source_digest()
    }

    fn loop_facts(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Option<crate::durability::item_transfer::ItemDefinitionFacts> {
        oteryn_gameplay_items::item_ref_admission::generation_item_facts(self.0, definition).ok()
    }
}

#[derive(Debug)]
enum FixtureMintRecovery {
    NotCommitted,
    Unavailable,
}

impl std::fmt::Display for FixtureMintRecovery {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::NotCommitted => "qualification Item mint did not commit",
            Self::Unavailable => "qualification Item mint outcome is unavailable",
        })
    }
}

impl std::error::Error for FixtureMintRecovery {}

async fn mint_fixture_item(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    native: &NativeGameplayState,
    deadline: tokio::time::Instant,
    request: crate::durability::reward_claim_mint::RewardClaimMintRequest,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::reward_claim_mint::{RewardClaimMintError, RewardClaimMintOutcome};
    let quantity = request.quantity;
    let candidate_is_container = request.item.container_capacity.is_some();
    let weights = crate::gameplay_transport::NativeItemWeights(native);
    // Reservation replay retains the same CommandRef and frozen semantic intent.
    let mut candidate = qualification_build::retry_holder(
        Some(root),
        deadline,
        |error| {
            matches!(
                error,
                RewardClaimMintError::Unavailable(error) if qualification_build::pass_refused(error)
            )
        },
        async || {
            // Only a weighed claim may mint a container; other Items keep the plain claim.
            if candidate_is_container {
                root.freeze_reward_claim_mint_weighted(
                    authority,
                    proof,
                    fence,
                    request.clone(),
                    &weights,
                )
                .await
            } else {
                root.freeze_reward_claim_mint(authority, proof, fence, request.clone())
                    .await
            }
        },
    )
    .await
    .map_err(|error| format!("qualification Item reserve: {error:?}"))?;
    let outcome = if candidate_is_container {
        qualification_build::retry_holder(
            Some(root),
            deadline,
            |error| {
                matches!(
                    error,
                    RewardClaimMintError::Unavailable(error) if qualification_build::pass_refused(error)
                )
            },
            async || {
                root.commit_reward_claim_mint_weighted_noticed(
                    authority,
                    proof,
                    fence,
                    &mut candidate,
                    None,
                    &weights,
                )
                .await
            },
        )
        .await
        .map(|(outcome, _)| outcome)
    } else {
        root.commit_reward_claim_mint_waiting(authority, proof, fence, &mut candidate, deadline)
            .await
    };
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(RewardClaimMintError::Unavailable(DurabilityError::CommitOutcomeUnknown)) => {
            // The unknown-outcome pass retires its holder. Recover it before
            // reading the receipt for the same frozen command.
            tokio::time::timeout_at(deadline, root.await_ready())
                .await
                .map_err(|_| FixtureMintRecovery::Unavailable)?
                .map_err(|_| FixtureMintRecovery::Unavailable)?;
            let receipt = root
                .reconcile_reward_claim_mint_waiting(authority, &mut candidate, deadline)
                .await
                .map_err(|_| FixtureMintRecovery::Unavailable)?
                .ok_or(FixtureMintRecovery::NotCommitted)?;
            return fixture_item_committed(
                RewardClaimMintOutcome::AlreadyCommitted(receipt),
                quantity,
            )
            .map_err(|_| FixtureMintRecovery::Unavailable.into());
        }
        Err(error) => return Err(format!("qualification Item commit: {error:?}").into()),
    };
    fixture_item_committed(outcome, quantity)
}

fn fixture_item_committed(
    outcome: crate::durability::reward_claim_mint::RewardClaimMintOutcome,
    quantity: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::reward_claim_mint::RewardClaimMintOutcome;
    let receipt = match outcome {
        RewardClaimMintOutcome::Committed(receipt)
        | RewardClaimMintOutcome::AlreadyCommitted(receipt) => receipt,
    };
    if receipt.quantity != quantity {
        return Err(format!(
            "qualification Item receipt has quantity {}, expected {quantity}",
            receipt.quantity
        )
        .into());
    }
    Ok(())
}

#[cfg(feature = "qualification-spawn")]
async fn grant_premium(
    root: &DurabilityRoot,
    coordinator: Option<
        &crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator,
    >,
    account: [u8; 16],
    deadline: tokio::time::Instant,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::premium::{
        IngestOutcome, PRODUCER_PROFILE, PRODUCT_ID, PRODUCT_VERSION, SNAPSHOT_SCHEMA,
    };
    let account_text = uuid_text(&account);
    let coordinator = coordinator.ok_or("qualification Premium coordinator absent")?;
    let now = unix_now();
    let timestamp = |seconds| -> Result<String, time::error::ComponentRange> {
        let utc = time::OffsetDateTime::from_unix_timestamp(seconds)?;
        Ok(format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            utc.year(),
            u8::from(utc.month()),
            utc.day(),
            utc.hour(),
            utc.minute(),
            utc.second()
        ))
    };
    let nonce =
        crate::premium::client::fresh_nonce().ok_or("qualification Premium nonce unavailable")?;
    let body = serde_json::to_vec(&serde_json::json!({
        "schema": SNAPSHOT_SCHEMA,
        "producer_revision": "0000000000000000000000000000000000000001",
        "producer_profile": PRODUCER_PROFILE,
        "nonce": nonce,
        "account_id": account_text,
        "product_id": PRODUCT_ID,
        "product_version": PRODUCT_VERSION,
        "entitlement_id": account_text,
        "entitlement_state": "ACTIVE",
        "lifecycle_revision": 1,
        "authority_revision": now,
        "effective_from": "2026-01-01T00:00:00Z",
        "effective_until": "2030-01-01T00:00:00Z",
        "authority_issued_at": timestamp(now)?,
        "authority_valid_until": timestamp(now + 3600)?,
        "refresh_after": timestamp(now + 2400)?,
    }))?;
    let consumer = coordinator.consumer();
    loop {
        let outcome = consumer.ingest(root, account, &nonce, &body).await;
        if matches!(outcome, IngestOutcome::Accepted | IngestOutcome::Replayed) {
            break;
        }
        if outcome != IngestOutcome::FenceUnavailable || tokio::time::Instant::now() >= deadline {
            return Err(format!("qualification Premium delivery refused: {outcome:?}").into());
        }
        root.request_ready();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    coordinator
        .premium_gate(account)
        .await
        .require()
        .map_err(|_| "qualification Premium gate remained closed".into())
}

#[cfg(test)]
#[path = "qualification_fixture/p04_spawn_bounty_tests.rs"]
mod p04_spawn_bounty;
#[cfg(test)]
pub(crate) use tests::exercise_busy_spawn;

#[cfg(test)]
mod tests {
    use super::*;

    fn control_spawn_source() -> Result<&'static str, &'static str> {
        include_str!("qualification_fixture.rs")
            .split_once("async fn place(")
            .and_then(|(_, body)| body.split_once("async fn begin_spawn_transaction("))
            .map(|(body, _)| body)
            .ok_or("missing control spawn boundary")
    }

    #[test]
    fn qualification_spawn_releases_runtime_before_durable_reads() -> Result<(), &'static str> {
        let source = control_spawn_source()?;
        let release = source
            .find("drop(runtime)")
            .ok_or("missing snapshot lock release")?;
        let read = source
            .find("read_spawn_tiles(")
            .or_else(|| source.find("realize_creature_in_transaction("))
            .ok_or("missing durable read")?;
        assert!(release < read);
        Ok(())
    }

    #[test]
    fn qualification_spawn_keeps_collision_fence_until_publication() -> Result<(), &'static str> {
        let source = control_spawn_source()?;
        let probe = source
            .find("spawn_transaction(&mut holder, budget, true")
            .ok_or("missing committed probe")?;
        let guard = source
            .find("retry_spawn_collisions(")
            .ok_or("missing collision transaction")?;
        let fresh = source
            .rfind("read_spawn_tiles(")
            .ok_or("missing fresh collision read")?;
        let publish = source.find("publish_spawn(").ok_or("missing publish")?;
        assert!(probe < guard && guard < fresh && fresh < publish);
        assert!(source[fresh..publish].contains(">= budget.work_deadline"));
        Ok(())
    }

    #[test]
    fn qualification_spawn_watchdog_caller_contract() -> Result<(), &'static str> {
        let source = control_spawn_source()?;
        assert!(
            source.contains("finish_spawn_holder(holder, budget, failure)"),
            "pool return must be observed"
        );
        assert!(
            !source.contains(".detach()"),
            "successful spawn must preserve the ready holder"
        );
        assert!(
            source.contains("retry_spawn_collisions("),
            "backend expiry must share the request clock"
        );
        assert!(
            source.contains("published"),
            "the caller must retain a published receipt"
        );
        Ok(())
    }

    #[tokio::test]
    async fn qualification_spawn_reports_publication_if_cleanup_stalls() -> Result<(), &'static str>
    {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(50);
        let reply = spawn_with_watchdog(deadline, async |published| {
            *published = Some(17);
            std::future::pending().await
        })
        .await;
        assert!(matches!(reply, Ok(Ok(17))));
        let rejected = spawn_with_watchdog(deadline, async |_: &mut Option<()>| {
            std::future::pending().await
        })
        .await;
        assert!(rejected.is_err());
        Ok(())
    }

    #[test]
    fn qualification_spawn_gets_its_turn_after_a_busy_holder()
    -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{Harness, debug, runtime};

        let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                runtime()
                    .map_err(debug)?
                    .block_on(async {
                        let harness = Harness::create(admin, "spawn_holder", false).await?;
                        let result = exercise_busy_spawn(&harness, 1).await;
                        harness.cleanup().await?;
                        result
                    })
                    .map_err(debug)
            })?
            .join()
            .map_err(|_| "qualification spawn test thread failed")?
            .map_err(Into::into)
    }

    #[test]
    fn qualification_provision_read_keeps_its_holder_turn()
    -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{Harness, debug, runtime};

        let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                runtime()
                    .map_err(debug)?
                    .block_on(async {
                        let harness = Harness::create(admin, "provision_holder", false).await?;
                        let result = exercise_provision_holder_turn(&harness.root).await;
                        harness.cleanup().await?;
                        result
                    })
                    .map_err(debug)
            })?
            .join()
            .map_err(|_| "qualification provision test thread failed")?
            .map_err(Into::into)
    }

    /// A provisioning read that waited on a busy holder takes the returned
    /// connection before a later owner can.
    async fn exercise_provision_holder_turn(
        root: &DurabilityRoot,
    ) -> crate::bestiary_postgres_harness::TestResult {
        use oteryn_gameplay_durability::durability::{CheckoutOutcome, DurabilityError};
        use sqlx::pool::PoolConnectionReturnDisposition;
        use std::future::{Future, poll_fn};
        use std::task::Poll;

        let checkout = || match root.checkout_ready().checkout_outcome() {
            CheckoutOutcome::Acquired(value) => Ok(value),
            CheckoutOutcome::Busy(busy) => Err(DurabilityError::HolderBusy(busy)),
            CheckoutOutcome::Failed(error) => Err(error),
        };
        let mut held = checkout()?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let mut read = std::pin::pin!(DurabilityRoot::with_holder_owner(
            qualification_build::retry_holder(
                Some(root),
                deadline,
                |error| matches!(error, DurabilityError::HolderBusy(_)),
                async || checkout(),
            ),
        ));
        poll_fn(|cx| match read.as_mut().poll(cx) {
            Poll::Pending => Poll::Ready(Ok(())),
            Poll::Ready(_) => Poll::Ready(Err("provisioning did not wait for the holder")),
        })
        .await?;
        assert_eq!(
            held.return_to_pool_observed().await,
            PoolConnectionReturnDisposition::ReturnedToIdle
        );
        let competing =
            DurabilityRoot::with_holder_owner(async { root.checkout_ready().checkout_outcome() })
                .await;
        if !matches!(competing, CheckoutOutcome::Busy(_)) {
            return Err("later owner took the holder before provisioning".into());
        }
        let mut acquired = read.await?;
        assert_eq!(
            acquired.return_to_pool_observed().await,
            PoolConnectionReturnDisposition::ReturnedToIdle
        );
        Ok(())
    }

    pub(crate) async fn exercise_busy_spawn(
        harness: &crate::bestiary_postgres_harness::Harness,
        repetitions: u16,
    ) -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{SESSION, debug, id, scope};
        use crate::foundation::GameSessionId;
        use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
        use sqlx::pool::PoolConnectionReturnDisposition;
        use std::future::{Future, poll_fn};
        use std::task::Poll;

        let scope = scope()?;
        let world = scope.world_id();
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../content/spells.manifest.json");
        let room =
            crate::content::qualify_native_entry_room_from_gameplay_manifest(world, &manifest)?;
        let native = crate::content::qualified_native_gameplay_test_state(room.compiled())?;
        // Put the admitted player at the Thalom hunt cell used by the seam fixture.
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (0, 11, -7),
        );
        let fact = harness.node.fact();
        let mut channel = ChannelRuntimeV1::from_committed_scope_assignment(
            scope,
            fact.node_id(),
            fact.registration_revision(),
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            pin,
        )?;
        let session = GameSessionId::decode(&id(SESSION))?;
        let reservation = channel.reserve_fresh_session(session)?;
        let player = channel.commit_fresh_session(reservation)?;
        channel.initialize_first_entry_position(player)?;
        if repetitions > 1 {
            let fence = crate::bestiary_postgres_harness::fence(1)?;
            channel.bind_attacker_lease(
                player,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())?,
                    fence.character_lease_generation,
                )?,
            )?;
            channel.use_classic_creature_deaths()?;
        }
        let channel = Mutex::new(channel);
        let owners = SpawnOwners {
            runtime: &channel,
            room: &room,
        };
        let config = format!(
            "qualification_fixture = true\n{}",
            crate::node::config::tests::NODE
        )
        .replace("database = \"oteryn\"", "database = \"oteryn_node_boot\"")
        .replace(
            "oteryn:runtime:world-1:channel-1",
            "oteryn:runtime:node-boot",
        );
        let config = NodeConfig::parse(config.as_bytes())?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let root = &harness.root;
        let authority = root.open_character_authority(&seal).await.map_err(debug)?;
        assert!(root.maintain_ready_once().await?);
        let bounty = if repetitions > 1 {
            Some(super::p04_spawn_bounty::SpawnBounty::seed(harness, &room, repetitions).await?)
        } else {
            None
        };
        for sequence in 1..=repetitions {
            let mut busy = (match root.checkout_ready().checkout_outcome() {
                oteryn_gameplay_durability::durability::CheckoutOutcome::Acquired(value) => {
                    Ok(value)
                }
                oteryn_gameplay_durability::durability::CheckoutOutcome::Busy(busy) => {
                    Err(oteryn_gameplay_durability::durability::DurabilityError::HolderBusy(busy))
                }
                oteryn_gameplay_durability::durability::CheckoutOutcome::Failed(error) => {
                    Err(error)
                }
            })?;
            assert!(!root.has_ready_demand());
            let request = format!(
                "spawn {} canary:creature/rat\n",
                uuid_text(session.as_bytes())
            );
            let spawn = spawn(
                root,
                &authority,
                &harness.node,
                &config,
                Some(&native),
                Some(owners),
                request.as_bytes(),
            );
            tokio::pin!(spawn);
            poll_fn(|cx| match spawn.as_mut().poll(cx) {
                Poll::Ready(reply) => Poll::Ready(Err(format!(
                    "spawn completed while the holder was busy: {reply}"
                ))),
                Poll::Pending if root.has_ready_demand() => Poll::Ready(Ok(())),
                Poll::Pending => Poll::Pending,
            })
            .await?;

            assert_eq!(
                busy.return_to_pool_observed().await,
                PoolConnectionReturnDisposition::ReturnedToIdle
            );
            // Try the later owner before polling spawn again so the race has a fixed order.
            let competing = DurabilityRoot::with_holder_owner(async {
                root.checkout_ready().checkout_outcome()
            })
            .await;
            if !matches!(competing, crate::durability::CheckoutOutcome::Busy(_)) {
                return Err(
                    "the later owner took the returned holder before the waiting spawn".into(),
                );
            }

            let reply = spawn.await;
            let mut runtime = channel.lock().await;
            let census = runtime.positioned_actor_census()?;
            let [
                (_, player_position, Some(actual_session)),
                (creature, creature_position, None),
            ] = census.as_slice()
            else {
                return Err(
                    format!("expected one player and one spawned creature, reply={reply}").into(),
                );
            };
            assert_eq!(*actual_session, session);
            assert!(
                wild_spawn::adjacent_cells(player_position.position())
                    .contains(&creature_position.position())
            );
            let identity = creature
                .placement_identity()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            assert_eq!(
                reply,
                format!("spawned {identity} {}", creature.actor_local_generation())
            );
            if let Some(bounty) = &bounty {
                let occurrence = bounty.kill(&mut runtime, *creature, player, session, sequence)?;
                drop(runtime);
                bounty.credit(&authority, occurrence, sequence).await?;
            }
        }
        if let Some(bounty) = bounty {
            {
                let mut runtime = channel.lock().await;
                runtime.drive_spawn_respawns(0, |_, _| true)?;
                // Each killed creature's spawn point is read once in its owner window, and
                // the drive stops at the first deadline that is not due yet.
                assert_eq!(
                    runtime.take_spawn_drive_visits(),
                    (usize::from(repetitions) + 1, true)
                );
            }
            bounty.assert_credited(repetitions).await?;
        }
        Ok(())
    }

    #[cfg(feature = "qualification-spawn")]
    #[tokio::test]
    async fn qualification_spawn_transaction_returns_pool_and_bounds_backend()
    -> Result<(), Box<dyn std::error::Error>> {
        use sqlx::Connection as _;
        let url = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").map_err(
            |_| "OTERYN_TEST_POSTGRES_ADMIN_URL is required for the spawn transaction regression",
        )?;
        tokio::time::timeout(Duration::from_secs(12), async {
            let pool = sqlx::postgres::PgPoolOptions::new()
                .max_connections(1)
                .connect(&url)
                .await?;
            let mut holder = pool.acquire().await?;
            let mut writer = sqlx::PgConnection::connect(&url).await?;
            let start = tokio::time::Instant::now();
            let budget = SpawnBudget::new(start);
            let probe = spawn_transaction(&mut holder, budget, true, async |tx| {
                sqlx::query("CREATE TEMP TABLE qualification_spawn_committed_probe (id integer)")
                    .execute(&mut **tx)
                    .await
                    .map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))?;
                Ok(())
            })
            .await;
            assert!(matches!(probe, SpawnTransaction::Clean(Ok(()))));
            let mut published = None;
            spawn_collision(holder, budget, &mut published, async |tx| {
                let committed: bool = sqlx::query_scalar(
                    "SELECT to_regclass('pg_temp.qualification_spawn_committed_probe') IS NOT NULL",
                )
                .fetch_one(&mut **tx)
                .await
                .map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))?;
                assert!(
                    committed,
                    "the first probe must commit before the collision guard"
                );
                let key = sqlx::query_scalar::<_, i64>("SELECT pg_backend_pid()::bigint")
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))?;
                sqlx::query("SELECT pg_advisory_xact_lock($1)")
                    .bind(key)
                    .execute(&mut **tx)
                    .await
                    .map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))?;
                let could_write: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
                    .bind(key)
                    .fetch_one(&mut writer)
                    .await
                    .map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))?;
                assert!(!could_write);
                Ok(Some(key))
            })
            .await
            .map_err(|e| format!("{}: {:?}", e.token(), e.detail()))?;
            let key = published.ok_or("collision did not record the receipt")?;
            let mut holder = pool
                .try_acquire()
                .ok_or("spawn did not return the ready holder")?;
            let pid: i64 = sqlx::query_scalar("SELECT pg_backend_pid()::bigint")
                .fetch_one(&mut *holder)
                .await?;
            assert_eq!(key, pid);

            // Model a BEGIN accepted by PostgreSQL while SQLx has not yet
            // recorded transaction depth. The failure path must retire this PID.
            sqlx::query("BEGIN").execute(&mut *holder).await?;
            let failed = finish_spawn_holder::<()>(
                holder, budget, SpawnTransaction::Uncertain(wild_spawn::SpawnRefusal::Fence("late BEGIN".into())),
            ).await;
            assert!(failed.is_err());
            let mut holder = pool.acquire().await?;
            let replacement: i64 = sqlx::query_scalar("SELECT pg_backend_pid()::bigint")
                .fetch_one(&mut *holder).await?;
            assert_ne!(replacement, pid, "a cancelled BEGIN backend was reused");

            // A refused collision rolls back cleanly and retains the exact holder.
            let mut published = None::<()>;
            let refusal = spawn_collision(holder, budget, &mut published, async |_| {
                Err(wild_spawn::SpawnRefusal::NoFreeTile("blocked".into()))
            }).await;
            assert!(matches!(refusal, Err(wild_spawn::SpawnRefusal::NoFreeTile(_))));
            let mut holder = pool.try_acquire().ok_or("clean refusal did not return the holder")?;
            let after_refusal: i64 = sqlx::query_scalar("SELECT pg_backend_pid()::bigint")
                .fetch_one(&mut *holder).await?;
            assert_eq!(replacement, after_refusal);

            let start = tokio::time::Instant::now();
            let late = SpawnBudget {
                work_deadline: start + Duration::from_millis(900),
                backend_deadline: start + Duration::from_millis(1500),
                release_deadline: start + Duration::from_millis(1700),
                reply_deadline: start + Duration::from_millis(1900),
            };
            let mut attempt = 0;
            let mut published = None;
            retry_spawn_collisions(holder, late, &mut published, async || {
                // Simulate contention for the runtime on the first attempt.
                tokio::time::sleep(Duration::from_millis(250)).await;
                pool.acquire().await.map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))
            }, async |tx| {
                attempt += 1;
                if attempt == 1 {
                    return Ok(None);
                }
                let timeout: f64 = sqlx::query_scalar(
                    "SELECT extract(epoch FROM current_setting('transaction_timeout')::interval)::float8",
                ).fetch_one(&mut **tx).await
                    .map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))?;
                assert!((0.4..=0.75).contains(&timeout), "incorrect retry backend timer: {timeout}");
                sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(key)
                    .execute(&mut **tx).await.map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))?;
                let held: bool = sqlx::query_scalar("SELECT NOT pg_try_advisory_xact_lock($1)")
                    .bind(key).fetch_one(&mut writer).await.map_err(|e| wild_spawn::SpawnRefusal::Fence(e.to_string()))?;
                assert!(held);
                Ok(Some(()))
            }).await.map_err(|e| format!("{}: {:?}", e.token(), e.detail()))?;
            assert_eq!(attempt, 2);
            assert_eq!(published, Some(()));

            // Keep the socket alive and idle with a held lock. PostgreSQL
            // must release it by itself even if no rollback or FIN arrives.
            let mut holder = pool.acquire().await?;
            let mut tx = begin_spawn_transaction(
                &mut holder, tokio::time::Instant::now() + Duration::from_secs(1),
            ).await.map_err(|e| format!("{}: {:?}", e.token(), e.detail()))?;
            sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(key)
                .execute(&mut *tx).await?;
            tokio::time::timeout(
                Duration::from_secs(1),
                sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(key).execute(&mut writer),
            ).await??;
            drop(tx);
            drop(holder.detach());

            // Stall the real collision caller during pool cleanup after its
            // guarded publication. The watchdog must still return the receipt.
            let stall = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let release_stall = stall.clone();
            let entered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let hook_entered = entered.clone();
            let stalled_pool = sqlx::postgres::PgPoolOptions::new().max_connections(1)
                .after_release(move |_, _| {
                    let stall = release_stall.clone();
                    let entered = hook_entered.clone();
                    Box::pin(async move {
                        if stall.load(std::sync::atomic::Ordering::Relaxed) {
                            entered.store(true, std::sync::atomic::Ordering::Relaxed);
                            std::future::pending().await
                        } else {
                            Ok(true)
                        }
                    })
                }).connect(&url).await?;
            let holder = stalled_pool.acquire().await?;
            let start = tokio::time::Instant::now();
            let budget = SpawnBudget {
                work_deadline: start + Duration::from_millis(350),
                backend_deadline: start + Duration::from_millis(750),
                release_deadline: start + Duration::from_millis(850),
                reply_deadline: start + Duration::from_millis(1250),
            };
            let reply = spawn_with_watchdog(budget.reply_deadline, async |published| {
                let result = spawn_collision(holder, budget, published, async |_| {
                    stall.store(true, std::sync::atomic::Ordering::Relaxed);
                    Ok(Some(17))
                }).await;
                assert!(matches!(&result, Err(error) if error.detail()
                    == Some("qualification spawn pool return: after_release_timeout")));
                result
            }).await;
            assert!(entered.load(std::sync::atomic::Ordering::Relaxed));
            assert!(matches!(reply, Ok(Ok(17))));
            let mut holder = pool.acquire().await?;
            let victim: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *holder).await?;
            let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1, 1000)")
                .bind(victim).fetch_one(&mut writer).await?;
            assert!(terminated);
            let outcome = finish_spawn_holder(
                holder, SpawnBudget::new(tokio::time::Instant::now()), SpawnTransaction::Clean(Ok(())),
            ).await;
            assert!(matches!(outcome, Err(error) if error.detail()
                == Some("qualification spawn pool return: ping_failed")));

            let mut empty = pool.acquire().await?;
            let returned = empty.return_to_pool_observed().await;
            assert_eq!(returned, sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle);
            let outcome = finish_spawn_holder(
                empty, SpawnBudget::new(tokio::time::Instant::now()), SpawnTransaction::Clean(Ok(())),
            ).await;
            assert!(matches!(outcome, Err(error) if error.detail()
                == Some("qualification spawn pool return: no_evidence")));
            Ok(())
        })
        .await?
    }

    #[test]
    fn qualification_fixture_restores_missing_carried_gear() -> Result<(), &'static str> {
        let source = include_str!("qualification_fixture.rs");
        let prepared = source
            .split_once("async fn prepare_items(")
            .and_then(|(_, body)| body.split_once("fn fixture_item_committed("))
            .map(|(body, _)| body)
            .ok_or("missing fixture equipment preparation")?;
        assert!(prepared.contains("grant_starter_items("));
        assert!(prepared.contains("fixture_gear_claim("));
        Ok(())
    }

    #[test]
    fn delta_spawn_drops_tiles_blocked_since_the_fence_commit() {
        assert!(publication_candidates(Vec::<u8>::new(), vec![1]).is_empty());
        assert_eq!(publication_candidates(vec![2], vec![1, 2]), vec![2]);
    }

    #[test]
    fn qualification_spawn_commits_before_placement() -> Result<(), &'static str> {
        let place = control_spawn_source()?;
        let probe = place
            .find("spawn_transaction(&mut holder, budget, true")
            .ok_or("missing committed fence probe")?;
        let publish = place
            .find("publish_spawn(")
            .ok_or("missing runtime placement")?;
        assert!(probe < publish);
        let source = include_str!("qualification_fixture.rs");
        let transaction = source
            .split_once("async fn spawn_transaction<T>(")
            .and_then(|(_, body)| body.split_once("async fn spawn_collision<T>("))
            .map(|(body, _)| body)
            .ok_or("missing spawn transaction boundary")?;
        assert!(transaction.contains("if commit && result.is_ok()"));
        assert!(transaction.contains("tx.commit().await"));
        Ok(())
    }

    #[test]
    fn review_accepts_fixture_item_receipt_replay() {
        use crate::durability::reward_claim_mint::{
            CommittedRewardClaimMint, RewardClaimMintOutcome,
        };
        let receipt = CommittedRewardClaimMint {
            transaction_id: [1; 16],
            event_id: [2; 16],
            item_instance_id: [3; 16],
            occurred_at_unix_ms: 1,
            envelope_sha256: [4; 32],
            quantity: 4,
            destination: crate::durability::item_transfer::ContainerEntryPosition {
                parent_item_instance_id: [5; 16],
                placement_ordinal: 0,
            },
        };
        assert!(
            fixture_item_committed(RewardClaimMintOutcome::Committed(receipt.clone()), 4).is_ok()
        );
        assert!(
            fixture_item_committed(RewardClaimMintOutcome::AlreadyCommitted(receipt.clone()), 4)
                .is_ok()
        );
        assert!(
            fixture_item_committed(RewardClaimMintOutcome::AlreadyCommitted(receipt), 1).is_err()
        );
    }

    #[test]
    fn g23_fixture_provisions_two_crystal_coins() -> crate::bestiary_postgres_harness::TestResult {
        let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
            return Ok(());
        };
        g23_funding_case(admin, "g23_funding", None, "qualified")
    }

    #[test]
    fn g23_fixture_reconciles_a_lost_mint_acknowledgement()
    -> crate::bestiary_postgres_harness::TestResult {
        let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
            return Ok(());
        };
        // The funding call first reads inventory, reserves, and charges a work unit.
        // Losing the charge ack stops before minting; losing the next ack leaves a receipt.
        g23_funding_case(admin.clone(), "g23_no_receipt", Some(2), "not_committed")?;
        g23_funding_case(admin, "g23_late_ack", Some(3), "qualified")
    }

    fn g23_funding_case(
        admin: String,
        tag: &'static str,
        stall_after: Option<usize>,
        expected_reply: &'static str,
    ) -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness as f;
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                f::runtime()
                    .map_err(f::debug)?
                    .block_on(async {
                        let harness = f::Harness::create(admin, tag, true).await?;
                        let outcome =
                            exercise_g23_funding(&harness, stall_after, expected_reply).await;
                        harness.cleanup().await?;
                        outcome
                    })
                    .map_err(f::debug)
            })?
            .join()
            .map_err(|_| "G23 fixture funding thread failed")?
            .map_err(Into::into)
    }

    async fn exercise_g23_funding(
        h: &crate::bestiary_postgres_harness::Harness,
        stall_after: Option<usize>,
        expected_reply: &str,
    ) -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness as f;
        use crate::content::native_gameplay::test_support::activated_with_loot_tables;
        use crate::domain::currency::Coin;
        use crate::durability::content_activation::ContentActivationRequest;
        use crate::durability::with_single_stalled_commit_response;

        let fence = f::item_fence()?;
        let world = fence.runtime_scope.world_id();
        let channel = fence
            .runtime_scope
            .channel_id()
            .ok_or("missing G23 channel")?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("missing G23 native content")?;
        sqlx::query(
            "INSERT INTO game_control_scope_grants (control_role, world_id, channel_id, operation)
             VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        h.root
            .record_content_activation(&ContentActivationRequest {
                world_id: world,
                channel_id: channel,
                activation_sequence: 1,
                previous_sequence: None,
                server_artifact_digest: native.source_digest(),
                client_artifact_digest: pin.identity().client_artifact_digest(),
                frame_binding_digest: pin.frame_binding().digest(),
            })
            .await
            .map_err(f::debug)?;

        let seal = h.recovery.seal_current().map_err(f::debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(f::debug)?;
        let funded_gear = g23_gear()?;
        let prepare = |fund_promotion| {
            prepare_items(
                &h.root,
                &authority,
                &h.node,
                fence,
                native,
                tokio::time::Instant::now() + Duration::from_secs(15),
                if fund_promotion {
                    &funded_gear
                } else {
                    &STANDARD_GEAR
                },
                u64::MAX,
                false,
            )
        };
        let outcome = if let Some(skip) = stall_after {
            prepare(false).await?;
            let (outcome, stalled) = with_single_stalled_commit_response(skip, prepare(true)).await;
            assert!(
                stalled,
                "expected a late COMMIT acknowledgement for G23: {outcome:?}"
            );
            outcome
        } else {
            prepare(true).await
        };
        assert_eq!(
            prepare_reply(fence.game_session_id.as_bytes(), "g23", outcome),
            expected_reply
        );
        let inventory = h
            .root
            .read_item_use_inventory(&authority, &h.node, fence)
            .await
            .map_err(f::debug)?;
        let bag = inventory.backpack.ok_or("missing G23 backpack")?;
        let quantities: Vec<_> = bag
            .entries
            .iter()
            .filter(|entry| entry.item.definition.production_key == Coin::Crystal.production_key())
            .map(|entry| entry.item.quantity)
            .collect();
        let expected: &[_] = if expected_reply == "qualified" {
            &[2]
        } else {
            &[]
        };
        assert_eq!(quantities, expected);
        eprintln!("POSTGRES_EXECUTED g23 funding {expected_reply}");
        Ok(())
    }

    fn assert_early_warning(reason: EarlyRefusal, expected: &str) {
        let line = early_refusal_warning(reason);
        assert_eq!(line.level, oteryn_error_codes::Level::Warn);
        let rendered = line.render("test", 0);
        assert!(rendered.contains("event=qualification_fixture_refused"));
        assert!(rendered.contains(&format!("reason={expected}")));
        assert!(!rendered.contains("session=") && !rendered.contains("profile="));
        assert_eq!(rendered.lines().count(), 1);
    }

    #[test]
    fn fixture_disabled_has_a_classified_warning() {
        let refused = prepare_request(false, Some(()), b"untrusted request").err();
        assert_eq!(refused, Some(EarlyRefusal::FixtureDisabled));
        assert_early_warning(EarlyRefusal::FixtureDisabled, "fixture_disabled");
    }

    #[test]
    fn native_unavailable_has_a_classified_warning() {
        let refused = prepare_request(true, None::<()>, b"untrusted request").err();
        assert_eq!(refused, Some(EarlyRefusal::NativeUnavailable));
        assert_early_warning(EarlyRefusal::NativeUnavailable, "native_unavailable");
    }

    #[test]
    fn malformed_request_has_a_classified_warning() {
        for bytes in [
            b"untrusted\nproof=do-not-log".as_slice(),
            &[0xff],
            b"qualify invalid knight",
        ] {
            let refused = prepare_request(true, Some(()), bytes).err();
            assert_eq!(refused, Some(EarlyRefusal::MalformedRequest));
        }
        assert_early_warning(EarlyRefusal::MalformedRequest, "malformed_request");
    }

    #[test]
    fn python_provision_requests_reach_the_real_control_parser()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async {
                        let session = uuid_v7()?;
                        let path = std::env::temp_dir()
                            .join(format!("qualification-{}.sock", uuid_text(&session)));
                        let result = tokio::time::timeout(Duration::from_secs(10), async {
                            let listener = UnixListener::bind(&path)?;
                            for profile in [
                                "knight",
                                "druid",
                                "paladin",
                                "sorcerer",
                                "explorer",
                                "monk",
                                "death-sorcerer",
                                "levitate",
                                "magic-rope",
                                "w19a-shop",
                            ] {
                                let script = Path::new(env!("CARGO_MANIFEST_DIR"))
                                    .join("../../tools/qualification/node_boot/provision.py");
                                let socket = path.clone();
                                let id = uuid_text(&session);
                                let child = tokio::task::spawn_blocking(move || {
                                    std::process::Command::new("python3")
                                        .arg(script)
                                        .arg("--socket")
                                        .arg(socket)
                                        .args(["--session", &id, "--profile", profile])
                                        .output()
                                });
                                let (mut stream, _) = listener.accept().await?;
                                let bytes = handle_control(&mut stream)
                                    .await
                                    .ok_or("Python request exceeded control bound")?;
                                assert_eq!(
                                    bytes,
                                    format!("qualify {} {profile}\n", uuid_text(&session))
                                        .as_bytes()
                                );
                                let prepared = prepare_request(true, Some(()), &bytes);
                                let accepted =
                                    cfg!(feature = "qualification-spawn") || profile != "w19a-shop";
                                if accepted {
                                    let (_, actual_session, actual_profile) = prepared
                                        .map_err(|_| "Python request refused by node parser")?;
                                    assert_eq!(actual_session, session);
                                    assert_eq!(actual_profile, profile);
                                    stream.write_all(b"qualified\n").await?;
                                } else {
                                    assert_eq!(prepared, Err(EarlyRefusal::MalformedRequest));
                                    stream.write_all(b"rejected\n").await?;
                                }
                                stream.shutdown().await?;
                                let output = child.await??;
                                if output.status.success() != accepted {
                                    return Err(format!(
                                        "Python provisioning exit {:?}, expected accepted={accepted}",
                                        output.status
                                    )
                                    .into());
                                }
                            }
                            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                        })
                        .await?;
                        std::fs::remove_file(path)?;
                        result
                    })
            })?
            .join()
            .map_err(|_| "control parser test thread failed")?
    }

    #[test]
    fn refusal_warning_retains_error_kind_and_validated_context() {
        let session = [0x12; 16];
        let error: Box<dyn std::error::Error> = "qualification admission: Unavailable".into();
        let line = refusal_warning(&session, "knight", error.as_ref());
        assert_eq!(line.level, oteryn_error_codes::Level::Warn);
        let rendered = line.render("test", 0);
        assert!(rendered.contains("event=qualification_fixture_refused"));
        assert!(rendered.contains("reason=qualification_admission:_Unavailable"));
        assert!(rendered.contains("session=12121212-1212-1212-1212-121212121212"));
        assert!(rendered.contains("profile=knight"));
        let error: Box<dyn std::error::Error> =
            "qualification admission: SessionUseAuthorization(AuthorityRejected)".into();
        let rendered = refusal_warning(&session, "knight", error.as_ref()).render("test", 0);
        assert!(rendered.contains("SessionUseAuthorization_AuthorityRejected_"));
        assert!(!rendered.contains("redacted_sensitive_error"));
    }

    #[test]
    fn refusal_warning_bounds_reason_and_cannot_inject_a_log_line() {
        let error: Box<dyn std::error::Error> = "invalid\n\r\x1b[31m 世界 ".repeat(100).into();
        let rendered = refusal_warning(&[0x12; 16], "druid", error.as_ref()).render("test", 0);
        let reason = rendered
            .split("reason=")
            .nth(1)
            .and_then(|s| s.split_whitespace().next());
        assert!(reason.is_some_and(|reason| reason.chars().count() <= 200 && reason.is_ascii()));
        assert_eq!(rendered.lines().count(), 1);
        assert!(!rendered.contains('\r') && !rendered.contains('\x1b'));
    }

    #[test]
    fn refusal_warning_redacts_sensitive_error_text() {
        for detail in [
            "postgresql://user:sensitive@host/database",
            "password=sensitive",
            "Token: sensitive",
            "secret=sensitive",
            "Authorization: Bearer sensitive",
            "private key sensitive",
            "credential=sensitive",
            "seed=sensitive",
            "-----BEGIN sensitive",
        ] {
            let error: Box<dyn std::error::Error> = detail.into();
            let rendered =
                refusal_warning(&[0x12; 16], "paladin", error.as_ref()).render("test", 0);
            assert!(rendered.contains("reason=redacted_sensitive_error"));
            assert!(!rendered.contains("sensitive@") && !rendered.contains("=sensitive"));
        }
    }

    #[test]
    fn qualification_items_resolve_from_the_real_served_catalogue()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::foundation::WorldId::decode(
            &super::super::super::uuid_bytes("01890f4c-3b2a-7c01-8d11-9a321b7c0004")
                .ok_or("fixture world")?,
        )?;
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../content/spells.manifest.json");
        let room =
            crate::content::qualify_native_entry_room_from_gameplay_manifest(world, &manifest)?;
        let native = crate::content::qualified_native_gameplay_test_state(room.compiled())?;
        let index = native.item_index().ok_or("Item index")?;
        for id in [3276, 3003, 3457] {
            let key = format!("oteryn:item.tibia.i{id}");
            let definition = crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.clone(),
                revision_ref: index.revision(&key).ok_or("Item missing")?.into(),
            };
            let facts = oteryn_gameplay_items::item_ref_admission::generation_item_facts(
                &native,
                &definition,
            )
            .map_err(|error| format!("Item {id}: {error:?}"))?;
            assert_ne!(
                facts.stack,
                crate::durability::item_transfer::ItemStackClass::Unknown
            );
        }
        Ok(())
    }

    #[test]
    fn spawn_is_rejected_outside_qualification_mode() {
        let id = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";
        let request = format!("spawn {id} oteryn:creature.rat\n");
        assert_eq!(
            spawn_request(false, request.as_bytes()).err(),
            Some("not_qualification")
        );
        assert_eq!(
            spawn_rejected("not_qualification"),
            "rejected reason=not_qualification"
        );
        // The same bytes are a valid request once the node runs in the fixture mode.
        assert!(matches!(
            spawn_request(true, request.as_bytes()),
            Ok((_, "oteryn:creature.rat"))
        ));
    }

    #[test]
    fn longest_valid_spawn_line_fits_the_control_request_bound() {
        let id = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";
        let line = format!("spawn {id} {}\n", "k".repeat(128));
        assert_eq!(line.len(), CONTROL_REQUEST_BYTES);
        assert!(spawn_request(true, line.as_bytes()).is_ok());
    }

    #[cfg(feature = "qualification-spawn")]
    #[test]
    fn forge_spawn_request_requires_fixture_mode_and_valid_classification() {
        let id = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";
        let line = format!(
            "spawn-forge {id} {} {} {} {} influenced 5\n",
            "k".repeat(128),
            i32::MIN,
            i32::MIN,
            i16::MIN,
        );
        assert_eq!(line.len(), FORGE_CONTROL_REQUEST_BYTES);
        assert!(parse_spawn(true, line.as_bytes()).is_ok());
        assert_eq!(
            parse_spawn(false, line.as_bytes()).err(),
            Some("not_qualification")
        );
        for (classification, expected) in [
            ("influenced 5", ForgeCreature::new_influenced(5)),
            ("fiendish", Some(ForgeCreature::Fiendish)),
            ("ordinary", None),
        ] {
            let valid = format!("spawn-forge {id} canary:creature/rat 1 2 -7 {classification}\n");
            let position = MovementLocalPosition {
                x: 1,
                y: 2,
                floor: -7,
            };
            assert_eq!(
                parse_spawn(true, valid.as_bytes()).map(|request| request.forge),
                Ok(Some((position, expected)))
            );
        }
        for classification in [
            "influenced 0",
            "influenced 6",
            "influenced",
            "fiendish 3",
            "ordinary 1",
            "ordinary ",
            "",
        ] {
            let invalid = format!("spawn-forge {id} canary:creature/rat 0 0 -7 {classification}\n");
            assert_eq!(
                parse_spawn(true, invalid.as_bytes()).err(),
                Some("malformed_request")
            );
        }
    }

    #[test]
    fn spawn_request_accepts_only_v7_sessions_and_bounded_keys() {
        let id = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";
        let long = "x".repeat(129);
        for text in [
            format!("spawn {id}"),
            format!("spawn {id} "),
            format!("spawn {id} bad key"),
            format!("spawn {id} key\nspawn {id} other"),
            format!("spawn {id} {long}"),
            format!("spawn {id} key;rm"),
            "spawn 01890f4c-3b2a-4c01-8d11-9a321b7c0004 oteryn:creature.rat".into(),
            format!("qualify {id} knight"),
        ] {
            assert_eq!(
                spawn_request(true, text.as_bytes()).err(),
                Some("malformed_request"),
                "{text:?}"
            );
        }
    }

    #[test]
    fn w11_boss_fixture_profile_meets_both_lever_level_gates() -> Result<(), &'static str> {
        let id = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";
        let bytes = format!("qualify {id} w11-boss-chains\n");
        let (_, profile) = request(bytes.as_bytes()).ok_or("W11 qualification request")?;
        let (vocation, level, _) = spell_build(profile).ok_or("W11 qualification build")?;
        assert_eq!(vocation, "knight");
        assert!(level >= soul_war::MINIMUM_LEVEL);
        assert!(level >= rotten_blood::REQUIRED_LEVEL);
        Ok(())
    }

    #[test]
    fn w19a_shop_fixture_requires_qualification_spawn() {
        let request = prepare_request(
            true,
            Some(()),
            b"qualify 01890f4c-3b2a-7c01-8d11-9a321b7c0004 w19a-shop\n",
        );
        #[cfg(feature = "qualification-spawn")]
        assert!(matches!(request, Ok(((), _, "w19a-shop"))));
        #[cfg(not(feature = "qualification-spawn"))]
        assert_eq!(request, Err(EarlyRefusal::MalformedRequest));
    }

    const ITEMS_SESSION: &str = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";

    #[test]
    fn items_request_is_refused_outside_the_fixture_gate() {
        let bytes = format!("qualify {ITEMS_SESSION} items:10009x1,25244x2\n");
        // Without the gate the grant never reaches the mint, whatever the list.
        assert_eq!(
            prepare_request(false, Some(()), bytes.as_bytes()),
            Err(EarlyRefusal::FixtureDisabled)
        );
        let prepared = prepare_request(true, Some(()), bytes.as_bytes());
        assert!(matches!(prepared, Ok(((), _, "items:10009x1,25244x2"))));
        assert_eq!(
            fixture_items("items:10009x1,25244x2"),
            Some(vec![(10009, 1), (25244, 2)])
        );
    }

    #[test]
    fn items_request_accepts_only_a_canonical_bounded_list() {
        for profile in [
            "items:",
            "items:10009",
            "items:10009x0",
            "items:10009x101",
            "items:010009x1",
            "items:10009x01",
            "items:10009x1,10009x1",
            "items:25244x1,10009x1",
            "items:10009x1,",
            "items:-1x1",
            "items:99999999999x1",
            "items:1x1,2x1,3x1,4x1,5x1,6x1,7x1,8x1,9x1",
            "items:10009x1 knight",
        ] {
            assert!(fixture_items(profile).is_none(), "{profile}");
            let bytes = format!("qualify {ITEMS_SESSION} {profile}\n");
            assert_eq!(
                prepare_request(true, Some(()), bytes.as_bytes()),
                Err(EarlyRefusal::MalformedRequest),
                "{profile}"
            );
        }
        assert_eq!(
            fixture_items("items:1x1,2x1,3x1,4x1,5x1,6x1,7x1,8x100").map(|items| items.len()),
            Some(8)
        );
    }

    #[test]
    fn items_pieces_split_a_non_stackable_count_into_distinct_bounded_mints() {
        let base = FIXTURE_ITEMS_COMMAND_BASE;
        assert_eq!(
            fixture_item_pieces(base, 1, 3035, 40, true),
            Some(vec![(
                "i3035".to_owned(),
                base - u64::from(FIXTURE_ITEM_QUANTITY),
                40
            )])
        );
        assert_eq!(
            fixture_item_pieces(base, 0, 3003, 3, false),
            Some(vec![
                ("i3003.0".to_owned(), base, 1),
                ("i3003.1".to_owned(), base - 1, 1),
                ("i3003.2".to_owned(), base - 2, 1),
            ])
        );
        for (ordinal, quantity) in [
            (FIXTURE_ITEM_ENTRIES, 1),
            (0, 0),
            (0, FIXTURE_ITEM_QUANTITY + 1),
        ] {
            assert_eq!(fixture_item_pieces(base, ordinal, 1, quantity, false), None);
        }
        // Every piece of the largest request has its own claim and command id, all at or below
        // the base, so apart from the `i12` (u64::MAX - ordinal) and `w19a-shop`
        // (u64::MAX - 16 - ordinal) slots above it.
        let mut claims = std::collections::BTreeSet::new();
        let mut commands = std::collections::BTreeSet::new();
        for ordinal in 0..FIXTURE_ITEM_ENTRIES {
            let id = u32::try_from(ordinal).unwrap_or(u32::MAX) + 1;
            for (claim, command, quantity) in
                fixture_item_pieces(base, ordinal, id, FIXTURE_ITEM_QUANTITY, false)
                    .unwrap_or_default()
            {
                assert_eq!(quantity, 1);
                assert!(command <= base);
                assert!(claims.insert(claim) && commands.insert(command));
            }
        }
        let pieces = FIXTURE_ITEM_ENTRIES * FIXTURE_ITEM_QUANTITY as usize;
        assert_eq!((claims.len(), commands.len()), (pieces, pieces));
    }

    #[test]
    fn longest_items_request_fits_the_control_request_bound() {
        let list = (0..FIXTURE_ITEM_ENTRIES as u32)
            .map(|index| format!("{}x{FIXTURE_ITEM_QUANTITY}", 4_000_000_000 + index))
            .collect::<Vec<_>>()
            .join(",");
        let line = format!("qualify {ITEMS_SESSION} items:{list}\n");
        assert!(fixture_items(&format!("items:{list}")).is_some());
        assert!(line.len() <= CONTROL_REQUEST_BYTES, "{}", line.len());
    }

    #[test]
    fn qualification_request_accepts_only_named_profiles_and_v7_sessions() {
        let id = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";
        for profile in ["explorer", "knight", "paladin", "sorcerer", "druid", "monk"] {
            assert!(request(format!("qualify {id} {profile}\n").as_bytes()).is_some());
        }
        #[cfg(feature = "qualification-spawn")]
        assert_eq!(
            request(format!("qualify {id} q_w13\n").as_bytes()).map(|(_, profile)| profile),
            Some("q_w13"),
        );
        for text in [
            format!("qualify {id} master_sorcerer"),
            format!("qualify {id} levitate 13"),
            format!("qualify {id} magic-rope 10"),
            format!("qualify {id} knight extra"),
            format!("qualify {id} knight\nqualify {id} druid"),
            "qualify 01890f4c-3b2a-4c01-8d11-9a321b7c0004 knight".into(),
        ] {
            assert!(request(text.as_bytes()).is_none());
        }
    }
}
