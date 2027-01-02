//! E2EF5: player speech -> cast dispatcher -> appearance frames -> fresh admission.
//! The caster and the Challenge knight are dedicated characters that start from a declared
//! level, vocation and bank balance. Every cast, purchase and refusal below is an ordinary
//! player exchange. Unfinished rows emit no invented verdict.
use super::*;
use oteryn_dev_client::{
    ChatDisposition, ChatIntent, ChatSpeechMode, DevClientSession, SessionEvent,
};
use oteryn_protocol_oteryn::appearance::{self, Binding, Look};
use std::collections::BTreeSet;

const ILLUSION_ACTIONS: &[&str] = &[
    "cast-rat",
    "rat-appearance",
    "unknown-creature-refusal",
    "nonillusionable-creature-refusal",
    "refusal-no-cost",
    "fresh-admission-condition",
    "expiry-restores-outfit",
    "fresh-admission-expiry",
];

struct Row(verdict::Row);
impl Row {
    fn new(id: &'static str, required: &'static [&'static str]) -> Self {
        Self(verdict::Row::new("E2EF5", id, required).evidence(
            "observed-all-required-actions",
            "required-actions-unproven-see-E2EF5_GAP",
        ))
    }
    fn pass(&mut self, action: &'static str, sequence: u64) {
        // A zero sequence cannot identify an observed server frame.
        if sequence == 0 {
            self.0.invalidate(action);
        } else {
            self.0
                .pass(action, format_args!("server_sequence={sequence}"));
        }
    }
    #[cfg(test)]
    fn complete(&self) -> bool {
        self.0.complete()
    }
    fn finish(self, result: TestResult) {
        self.0.finish(&result);
    }
}

fn admission_gap(
    character: usize,
    source: Box<dyn std::error::Error>,
) -> Box<dyn std::error::Error> {
    verdict::context(format!("admission character_index={character}: {source}"), source)
}

async fn admit_row(
    clients: &SeamClients<'_>,
    tag: u8,
    character: usize,
) -> TestResult<DevClientSession> {
    connect_character(clients, tag, character)
        .await
        .map_err(|source| admission_gap(character, source))
}

const HASTE_ACTIONS: &[&str] = &[
    "haste-cast",
    "haste-speed",
    "cooldown-no-cost",
    "haste-fresh-admission",
    "haste-expiry",
    "haste-recast",
    "strong-cast",
    "strong-speed-replacement",
    "strong-fresh-admission",
    "strong-expiry",
    "expiry-fresh-admission",
];

/// Every row that casts from the prepared slot 1; without the caster none of them can start.
const CASTER_ROWS: [(&str, &[&str]); 7] = [
    ("C17a", HASTE_ACTIONS),
    ("C17c", ILLUSION_ACTIONS),
    ("C18a", AIM_ACTIONS),
    ("C17d", CHALLENGE_ACTIONS),
    ("C16d", TILE_ITEM_ACTIONS),
    ("C13", SUMMON_ACTIONS),
    ("C16c", ACQUIRE_ACTIONS),
];

/// Replace one slot of `clients` with a dedicated level 100 character that no other row uses.
async fn prepared_slot(
    clients: &SeamClients<'_>,
    account_env: &str,
    index: usize,
    profile: &'static str,
) -> TestResult<(Vec<String>, Vec<[u8; 16]>)> {
    let (accounts, characters) = character_prep::dedicated_character(clients, account_env)
        .await?
        .replace_slot(clients, index)?;
    let scoped = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::prepare_build(&scoped, index, 100, profile).await?;
    Ok((accounts, characters))
}

async fn release_fixture(clients: &SeamClients<'_>, index: usize) {
    if let Err(error) = wait_character_released(clients, index).await {
        evidence(&format!("E2EF5_GAP fixture character {index} release: {error}"));
    }
}

/// Opening bank gold for the runes and Items the caster buys from live vendors.
const CASTER_GOLD: i64 = 100_000;
const CRYSTAL_COIN: u32 = 3043;

pub(super) async fn run(clients: &SeamClients<'_>, world: &BundleWorld) {
    rune_rows(clients, world).await;
    character_prep::declare_seeded(
        "E2EF5",
        "level-100-sorcerer-magic-level-5,level-100-elite-knight,bank-gold",
        "level, vocation, magic level and opening gold are fixtures; every rune is bought and cast by the player",
    );
    let prepared = async {
        let slots = prepared_slot(
            clients,
            "NODE_BOOT_E2EF5_CASTER_ACCOUNT",
            1,
            "rune-sorcerer",
        )
        .await?;
        let scoped = SeamClients {
            accounts: &slots.0,
            characters: &slots.1,
            ..*clients
        };
        full_row_e06::deposit_bank_gold(&scoped, 1, "E2EF5", CASTER_GOLD).await?;
        TestResult::Ok(slots)
    }
    .await;
    let (accounts, characters) = match prepared {
        Ok(slots) => slots,
        Err(error) => {
            for (id, actions) in CASTER_ROWS {
                Row::new(id, actions).finish(Err(verdict::not_started("fixture-prepared", &*error)));
            }
            return;
        }
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    // An error, including admission failure, belongs to one row only.
    for (id, actions, tag, limit) in [
        ("C17a", HASTE_ACTIONS, 0xa4, 520),
        ("C17c", ILLUSION_ACTIONS, 0xa1, 420),
    ] {
        let mut row = Row::new(id, actions);
        let watch = row.0.watch();
        let result: TestResult = async {
            let _row = watch.enter();
            let mut client = admit_row(clients, tag, 1).await?;
            let mut completed = false;
            let deadline =
                format!("{id} native journey exceeded {limit}s; remaining actions unproven");
            let result = watch
                .bound(Duration::from_secs(limit), deadline, async {
                    let result = if id == "C17a" {
                        haste(&mut row, &mut client, clients, world).await
                    } else {
                        illusion(&mut row, &mut client, clients).await
                    };
                    completed = true;
                    result
                })
                .await;
            if !completed {
                return result;
            }
            // Only a completed exchange can be followed by cleanup. A timeout
            // returns above and drops this connection with its uncertain reply/frame.
            // Restore the entry tile even after a failed movement/cast assertion.
            let cleanup: TestResult = async {
                let back = route(world, tile(client.world_spatial().actor_position)?, |at| {
                    at == TOWN
                })
                .ok_or("E2EF5 return route unavailable")?;
                walk(&mut client, world, &back).await?;
                logout(&mut client).await
            }
            .await;
            if let Err(error) = &cleanup {
                evidence(&format!("E2EF5_GAP {id} cleanup: {error}"));
            }
            result?;
            cleanup
        }
        .await;
        row.finish(result);
    }
    combat_row(clients, world, "C18a", AIM_ACTIONS, 0xc0, 1).await;
    challenge_row(clients, world).await;
    tile_item_row(clients, world).await;
    // The owner deaths cost the caster its backpack, so nothing that shops follows them.
    companion_rows(clients, world).await;
    release_fixture(clients, 1).await;
}

/// Both C17d journeys start with a dedicated Knight and buy promotion before casting.
pub(super) async fn challenge_caster(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    tag: u8,
) -> TestResult<DevClientSession> {
    if full_row_p20::promotion_for(clients, &clients.characters[0])
        .await?
        .is_some()
    {
        return admit_row(clients, tag, 0).await;
    }
    character_prep::declare_seeded(
        "C17d",
        "level-100-knight,promotion-price-in-crystal-coins",
        "level, vocation and the promotion price are fixtures; the promotion is bought from the live King",
    );
    let starter = admit_row(clients, tag, 0).await?;
    let mut knight = provisioning::provision_profile(starter, clients, 0, 100, "knight").await?;
    let coin = crate::domain::currency::Coin::Crystal;
    let price = oteryn_gameplay_progression::promotion::PROMOTION_PRICE;
    if !price.is_multiple_of(coin.worth()) {
        return Err("promotion price is not a whole number of crystal coins".into());
    }
    character_prep::grant_item(&knight, CRYSTAL_COIN, u32::try_from(price / coin.worth())?).await?;
    harness_support::seed_logout(&mut knight).await?;
    drop(knight);
    let funded = connect_character(clients, 0xd6, 0).await?;
    full_row_g23::purchase_promotion(funded, clients, world, npcs).await
}

async fn challenge_row(clients: &SeamClients<'_>, world: &BundleWorld) {
    match character_prep::dedicated_slots(clients, &[(0, "NODE_BOOT_C17D_ACCOUNT")]).await {
        Ok((accounts, characters)) => {
            let clients = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            combat_row(clients, world, "C17d", CHALLENGE_ACTIONS, 0xc4, 0).await;
            release_fixture(clients, 0).await;
        }
        Err(error) => Row::new("C17d", CHALLENGE_ACTIONS)
            .finish(Err(verdict::not_started("fixture-prepared", &*error))),
    }
}

pub(super) fn own_binding(client: &mut DevClientSession) -> TestResult<Binding> {
    let own = *client
        .world_entities()
        .ok_or("C17c entities absent")?
        .own_identity();
    let snapshot = client
        .session_mut()
        .gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)
        .ok_or("C17c appearance snapshot absent")?;
    let snapshot = appearance::Snapshot::decode(&snapshot.payload)
        .map_err(|error| format!("appearance snapshot: {error:?}"))?;
    snapshot
        .bindings
        .into_iter()
        .find(|binding| binding.entity.identity == own)
        .ok_or_else(|| "C17c own appearance binding absent".into())
}

async fn level(client: &mut DevClientSession) -> TestResult<u32> {
    Ok(general_stats::query(client, 1).await?.0.level)
}

/// The sequence of a frame this session was just served. A session that was only admitted has
/// its snapshot alone, whose sequence is zero.
async fn served_sequence(client: &mut DevClientSession) -> TestResult<u64> {
    level(client).await?;
    Ok(client.last_server_sequence())
}

pub(super) async fn current_vocation(client: &mut DevClientSession) -> TestResult<crate::spell::Vocation> {
    spell_vocation(general_stats::query(client, 1).await?.1)
}

fn spell_vocation(id: Option<u8>) -> TestResult<crate::spell::Vocation> {
    use crate::spell::Vocation;
    use oteryn_protocol_oteryn::cyclopedia_character::vocation_id;
    let id = id.ok_or("spell eligibility requires the negotiated GeneralStats vocation field")?;
    for key in ["none", "druid", "elder_druid", "sorcerer", "master_sorcerer", "knight", "elite_knight", "paladin", "royal_paladin", "monk", "exalted_monk"] {
        if vocation_id(key) == Some(id) {
            return Vocation::from_key(key).ok_or_else(|| format!("unknown spell vocation {key}").into());
        }
    }
    Err(format!("unknown GeneralStats vocation id {id}").into())
}

fn require_spell_vocation(spell: &crate::spell::SpellDefinition, vocation: crate::spell::Vocation) -> TestResult {
    if spell.vocations.contains(&vocation) {
        return Ok(());
    }
    Err(format!("spell {} requires vocation {:?}; served vocation={vocation:?}; source:crates/gameplay/spell/src/spell/mod.rs:538", spell.key, spell.vocations).into())
}

pub(super) async fn prepare_spell_access(
    client: &mut DevClientSession,
    spell: &crate::spell::SpellDefinition,
) -> TestResult<u32> {
    let (stats, vocation) = general_stats::query(client, 1).await?;
    require_spell_vocation(spell, spell_vocation(vocation)?)?;
    require_spell_level(spell, stats.level, stats.experience)?;
    require_premium_spell_access(client, spell).await?;
    Ok(stats.level)
}

async fn require_premium_spell_access(
    client: &mut DevClientSession,
    spell: &crate::spell::SpellDefinition,
) -> TestResult {
    if !spell.premium {
        return Ok(());
    }
    // The join snapshot can precede the Premium fact of the new session; the server then serves
    // the changed catalogue with its next owner refresh.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let available = client.session_mut().spell_catalog()?.is_some_and(|catalog| {
            catalog.entries.iter().any(|entry| {
                matches!(&spell.carrier, crate::spell::Carrier::Instant { words, .. } if words == &entry.words) && entry.available
            })
        });
        if available {
            return Ok(());
        }
        if tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(100)).await?;
        } else {
            let served = client.session_mut().spell_catalog()?.map(|catalog| {
                catalog
                    .entries
                    .iter()
                    .filter(|entry| matches!(&spell.carrier, crate::spell::Carrier::Instant { words, .. } if words == &entry.words))
                    .map(|entry| (entry.level, entry.learned, entry.available))
                    .collect::<Vec<_>>()
            });
            return Err(format!("spell {} requires Premium and an available native catalog entry; served(level,learned,available)={served:?}; source:crates/protocol-oteryn/src/actor_spell_catalog.rs:24", spell.key).into());
        }
    }
}

fn require_spell_level(spell: &crate::spell::SpellDefinition, observed: u32, xp: u64) -> TestResult {
    if observed >= spell.level {
        return Ok(());
    }
    let section: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../rulesets/character/experience/native-section.json"
    ))?;
    let required_xp = section["experience_table"]["levels"]
        .as_array()
        .and_then(|levels| levels.iter().find(|entry| entry["level"].as_u64() == Some(u64::from(spell.level))))
        .and_then(|entry| entry["minimum_experience"].as_str())
        .ok_or("spell level has no canonical XP threshold")?
        .parse::<u64>()?;
    Err(format!(
        "spell {} needs earned level={} (minimum_xp={required_xp}, xp_shortfall={}); served_level={observed} served_xp={xp} premium_required={}; no qualifying progression route in the reference starter journey; source:rulesets/character/experience/native-section.json",
        spell.key, spell.level, required_xp.saturating_sub(xp), spell.premium
    ).into())
}

async fn say(
    client: &mut DevClientSession,
    words: &str,
) -> TestResult<oteryn_dev_client::ChatOutcome> {
    Ok(client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: words.into(),
        })
        .await?)
}
async fn logout(client: &mut DevClientSession) -> TestResult {
    let (result, logout, attempts, busy_timed_out) =
        super::fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!(
            "C17c logout refused: {logout}; attempts={attempts}; busy_timed_out={busy_timed_out}"
        )
        .into());
    }
    Ok(())
}
async fn fresh(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<Binding> {
    let previous = client.join_snapshot().game_session_id;
    logout(client).await?;
    // The last frames before the logout answer count too: mana still regenerates until then.
    let position = client.world_spatial().actor_position;
    let vitals = client
        .actor_vitals()
        .copied()
        .ok_or("E2EF5 logout vitals absent")?;
    *client = admit_row(clients, tag, 1).await?;
    if previous == client.join_snapshot().game_session_id
        || client.world_spatial().actor_position != position
        || client
            .actor_vitals()
            .is_none_or(|after| after.mana != vitals.mana || after.soul != vitals.soul)
    {
        return Err(format!(
            "C17c fresh admission did not retain position/mana/soul with a new game session: \
             before={position:?}/{vitals:?} after={:?}/{:?}",
            client.world_spatial().actor_position,
            client.actor_vitals()
        )
        .into());
    }
    own_binding(client)
}

/// The look this client shows for its own actor. The server keeps one appearance reference per
/// actor and sends a changed look under it, so the reference alone proves nothing.
pub(super) fn own_look(client: &mut DevClientSession) -> TestResult<Look> {
    let own = *client
        .world_entities()
        .ok_or("C17c entities absent")?
        .own_identity();
    client
        .session_mut()
        .visible_appearances()
        .into_iter()
        .find(|visible| visible.entity.entity.identity == own)
        .and_then(|visible| visible.look)
        .ok_or_else(|| "C17c own actor look absent".into())
}

// Consume validated pushed frames, retaining only this connection's exact own actor.
/// Watches the vitals frames for one exact cast cost. Regeneration has frames of its own, so the
/// cost is the difference between two successive frames, not from a value read before the cast.
struct ManaDebit {
    last: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    cost: u32,
    seen: bool,
    trail: Vec<u32>,
}
impl ManaDebit {
    fn new(last: oteryn_protocol_oteryn::actor_spell::ActorVitals, cost: u32) -> Self {
        Self {
            last,
            cost,
            seen: false,
            trail: vec![last.mana],
        }
    }
    fn observe(&mut self, next: oteryn_protocol_oteryn::actor_spell::ActorVitals) {
        self.seen |=
            self.last.mana.checked_sub(self.cost) == Some(next.mana) && self.last.soul == next.soul;
        if self.trail.len() < 16 && self.trail.last() != Some(&next.mana) {
            self.trail.push(next.mana);
        }
        self.last = next;
    }
}
fn observe(
    client: &mut DevClientSession,
    appearance_sequence: &mut u64,
    messages: &mut Vec<String>,
    mut debit: Option<&mut ManaDebit>,
) -> TestResult {
    for event in client.take_events() {
        match event {
            SessionEvent::ActorVitals(delta) => {
                if let Some(debit) = debit.as_deref_mut() {
                    debit.observe(delta.value);
                }
            }
            SessionEvent::Appearance(delta) => {
                *appearance_sequence = delta.server_sequence;
            }
            SessionEvent::ChatLine(delta) => {
                if let oteryn_dev_client::ChatLine::Private { speaker_name, text } = delta.value
                    && speaker_name == "Game"
                    && messages.len() < 16
                {
                    messages.push(text);
                }
            }
            _ => {}
        }
    }
    Ok(())
}
async fn pump(
    client: &mut DevClientSession,
    appearance_sequence: &mut u64,
    messages: &mut Vec<String>,
) -> TestResult {
    pump_watching(client, appearance_sequence, messages, None).await
}

/// [`pump`] that also shows every vitals frame it consumes to `debit`.
async fn pump_watching(
    client: &mut DevClientSession,
    appearance_sequence: &mut u64,
    messages: &mut Vec<String>,
    debit: Option<&mut ManaDebit>,
) -> TestResult {
    client.service_liveness(Duration::from_millis(50)).await?;
    observe(client, appearance_sequence, messages, debit)
}

async fn illusion(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult {
    let input = native_input()?;
    let book = native_spell_book()?;
    // Verify the complete player speech, including its parameter, resolves as a cast.
    let words = "utevo res ina \"rat\"";
    let spell = book
        .spoken(words)
        .ok_or("C17c rat illusion speech is not in pinned spell book")?
        .spell;
    if spell.learning_required {
        return Err(
            "C17c now requires player spell learning; no teacher journey implemented".into(),
        );
    }
    let crate::spell::Execution::NativeProfile(profile) = &spell.execution else {
        return Err("C17c native illusion profile absent".into());
    };
    let duration_ms = profile.spell()["execution"]["native_behavior"]["parameters"]["duration_ms"]
        .as_u64()
        .filter(|ms| *ms > 0 && *ms <= 180_000)
        .ok_or("C17c unqualified illusion duration")?;
    let crate::spell::ManaCost::Fixed(mana) = spell.mana else {
        return Err("C17c expected fixed illusion mana cost".into());
    };
    let appearances: serde_json::Value = serde_json::from_slice(
        &input
            .spell_appearances
            .as_ref()
            .ok_or("C17c spell appearances absent")?
            .bytes,
    )?;
    let rat = appearances["records"]
        .as_array()
        .and_then(|records| {
            records
                .iter()
                .find(|r| r["creature"]["key"] == "canary:creature/rat")
        })
        .ok_or("C17c exact rat appearance content absent")?;
    let expected = Look::Outfit {
        look_type: u32::try_from(rat["look_type"].as_u64().ok_or("C17c rat look type")?)?,
        colours: serde_json::from_value(rat["colours"].clone())?,
        addons: u8::try_from(rat["addons"].as_u64().ok_or("C17c rat addons")?)?,
    };
    let mut binding = own_binding(client)?;
    let baseline = binding.look.clone();
    if baseline == expected {
        return Err("C17c baseline already has rat appearance; cast would be unproven".into());
    }
    let player_level = prepare_spell_access(client, spell).await?;
    client.take_events();
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C17c own vitals absent")?;
    let mut debit = ManaDebit::new(before, mana);
    let cast_started = tokio::time::Instant::now();
    let cast = say(client, words).await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != ChatDisposition::Ok {
        return Err(format!("C17c legitimate player cast refused: status={:?} disposition={:?}; observed_level={player_level} required_level={} observed_mana={} required_mana={mana} required_vocations={:?}; source:crates/gameplay/dispatch/src/gameplay_transport/composed_admission/spells.rs:225", cast.status, cast.disposition, spell.level, before.mana, spell.vocations).into());
    }
    if player_level < spell.level {
        return Err("C17c server accepted illusion below its required level".into());
    }
    let mut messages = Vec::new();
    let mut appearance_sequence = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        observe(
            client,
            &mut appearance_sequence,
            &mut messages,
            Some(&mut debit),
        )?;
        if debit.seen
            && own_look(client)? == expected
            && appearance_sequence > cast.result_server_sequence
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "C17c cast lacks exact mana debit and rat appearance frames: mana={:?} cost={mana} debit={} appearance_sequence={appearance_sequence} cast_sequence={}",
                debit.trail, debit.seen, cast.result_server_sequence
            )
            .into());
        }
        pump_watching(
            client,
            &mut appearance_sequence,
            &mut messages,
            Some(&mut debit),
        )
        .await?;
    }
    row.pass("cast-rat", cast.result_server_sequence);

    // Wait for the authored own/group cooldowns, servicing real liveness throughout.
    let cooldown = spell
        .groups
        .iter()
        .map(|group| group.cooldown_micros)
        .chain([spell.cooldown_micros])
        .max()
        .ok_or("C17c cooldown absent")?;
    let ready = cast_started + Duration::from_micros(cooldown) + Duration::from_millis(100);
    while tokio::time::Instant::now() < ready {
        pump(client, &mut appearance_sequence, &mut messages).await?;
    }
    messages.clear();
    observe(client, &mut appearance_sequence, &mut messages, None)?;
    messages.clear();
    let before_negative = client
        .actor_vitals()
        .copied()
        .ok_or("C17c negative-path vitals absent")?;
    let sequence = refuse_illusion(
        client,
        book,
        "E2EF5 nonexistent creature",
        "A creature with this name does not exist.",
        &expected,
    )
    .await?;
    row.pass("unknown-creature-refusal", sequence);
    let creatures: serde_json::Value = serde_json::from_slice(&input.creature_profiles.bytes)?;
    let denied_name = creatures["records"]
        .as_array()
        .and_then(|records| {
            records.iter().find_map(|record| {
                let details = &record["profile"]["data"]["profile"]["details"];
                (details["flags"]["illusionable"] == false)
                    .then(|| details["display_name"].as_str())
                    .flatten()
            })
        })
        .ok_or("C17c no exact nonillusionable creature in pinned content")?;
    let sequence = refuse_illusion(
        client,
        book,
        denied_name,
        "Sorry, not possible.",
        &expected,
    )
    .await?;
    row.pass("nonillusionable-creature-refusal", sequence);
    binding = fresh(client, clients, 0xa2).await?;
    if binding.look != expected || binding.condition_revision == 0 {
        return Err("C17c fresh admission lost active rat illusion".into());
    }
    // Regeneration may raise health and mana meanwhile; a refused cast must not take anything.
    let after = client
        .actor_vitals()
        .copied()
        .ok_or("C17c fresh-admission vitals absent")?;
    let mut regenerated = before_negative;
    regenerated.health = after.health;
    regenerated.mana = after.mana;
    if after != regenerated
        || after.health < before_negative.health
        || after.mana < before_negative.mana
    {
        return Err(format!(
            "C17c refusal resource change survived fresh admission: before={before_negative:?} after={after:?}"
        )
        .into());
    }
    let sequence = served_sequence(client).await?;
    row.pass("refusal-no-cost", sequence);
    row.pass("rat-appearance", sequence);
    row.pass("fresh-admission-condition", sequence);
    let expiry_deadline =
        tokio::time::Instant::now() + Duration::from_millis(duration_ms) + Duration::from_secs(10);
    appearance_sequence = 0;
    while own_look(client)? != baseline || appearance_sequence == 0 {
        verdict::Harness::global().bounded_wait(expiry_deadline, "c17c-illusion-expiry");
        if tokio::time::Instant::now() >= expiry_deadline {
            return Err("C17c illusion never expired on real server clock".into());
        }
        pump(client, &mut appearance_sequence, &mut messages).await?;
    }
    if tokio::time::Instant::now() + Duration::from_secs(1)
        < cast_started + Duration::from_millis(duration_ms)
    {
        return Err("C17c expiry was early or did not restore original outfit".into());
    }
    // The next snapshot verifies that the original outfit is durable.
    let expiry_sequence = appearance_sequence;
    binding = fresh(client, clients, 0xa3).await?;
    if binding.look != baseline {
        return Err("C17c expired illusion reappeared after fresh admission".into());
    }
    row.pass("expiry-restores-outfit", expiry_sequence);
    row.pass("fresh-admission-expiry", served_sequence(client).await?);
    Ok(())
}

async fn refuse_illusion(
    client: &mut DevClientSession,
    book: &crate::spell::SpellBook,
    name: &str,
    expected_feedback: &str,
    active_look: &Look,
) -> TestResult<u64> {
    if name.contains('"') {
        return Err("C17c creature name cannot be encoded as player speech".into());
    }
    let words = format!("utevo res ina \"{name}\"");
    if book.spoken(&words).is_none() {
        return Err("C17c refusal speech resolved as ordinary chat".into());
    }
    client.take_events();
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C17c refusal vitals absent")?;
    let refused = say(client, &words).await?;
    if refused.disposition != ChatDisposition::Rejected {
        return Err("C17c invalid creature was not refused".into());
    }
    let mut messages = Vec::new();
    let mut appearance_sequence = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        observe(client, &mut appearance_sequence, &mut messages, None)?;
        if messages.iter().any(|message| message == expected_feedback) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                format!(
                    "C17c refusal missing exact Game feedback: {expected_feedback}; creature={name:?} reply={refused:?} messages={messages:?}"
                )
                .into(),
            );
        }
        pump(client, &mut appearance_sequence, &mut messages).await?;
    }
    // Natural regeneration may raise health and mana while the feedback is awaited; a refused
    // cast must not take anything.
    let after = client
        .actor_vitals()
        .copied()
        .ok_or("C17c refusal vitals absent")?;
    let mut regenerated = before;
    regenerated.health = after.health;
    regenerated.mana = after.mana;
    if after != regenerated || after.health < before.health || after.mana < before.mana {
        return Err(format!(
            "C17c refused creature changed vitals: before={before:?} after={after:?}"
        )
        .into());
    }
    if own_look(client)? != *active_look {
        return Err("C17c refused creature changed the active illusion".into());
    }
    Ok(refused.result_server_sequence)
}

// A four-step, same-floor PZ corridor keeps the two speed trials on identical
// ground without monster combat, floor transitions or path-selection differences.
// The first direction whose corridor also fits is taken.
fn corridor(
    world: &BundleWorld,
    from: TilePos,
    fits: impl Fn(&[TilePos]) -> bool,
) -> Option<Vec<TilePos>> {
    for direction in [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ] {
        let mut cells = vec![from];
        let mut at = from;
        for _ in 0..4 {
            let Some(next) = destination(world, at, direction) else {
                break;
            };
            if next.floor != from.floor
                || world.ground_speed(next) != world.ground_speed(from)
                || !world
                    .base()
                    .tile(next.x, next.y, next.floor)
                    .is_some_and(|tile| tile.protection_zone())
            {
                break;
            }
            cells.push(next);
            at = next;
        }
        if cells.len() == 5 && fits(&cells) {
            return Some(cells);
        }
    }
    None
}

/// An NPC that walks strays at most two tiles from its place, and it blocks the tile it stands on.
const NPC_WALK_REACH: u16 = 2;

/// A speed corridor that no NPC can step into.
fn free_corridor(
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    from: TilePos,
) -> Option<Vec<TilePos>> {
    corridor(world, from, |cells| {
        !npcs.npcs.iter().flat_map(|npc| &npc.placements).any(|place| {
            cells.iter().any(|at| {
                at.floor == place.floor
                    && at.x.abs_diff(place.x).max(at.y.abs_diff(place.y)) <= NPC_WALK_REACH
            })
        })
    })
}

// Read the step duration the server commits with each automatic-walk step. Frame
// arrival times are not a speed: a busy runner delays or batches frames. Every
// intermediate tile must still arrive in order, and the whole leg must take at
// least the committed time.
async fn cadence_leg(client: &mut DevClientSession, cells: &[TilePos]) -> TestResult<Duration> {
    let basis = spatial_basis::current(client)?;
    let (&from, rest) = cells.split_first().ok_or("C17a empty speed corridor")?;
    let &to = rest.last().ok_or("C17a speed corridor has no steps")?;
    if tile(client.world_spatial().actor_position)? != from {
        return Err("C17a speed trial starts on wrong tile".into());
    }
    client.take_events();
    let entities = client.world_entities().ok_or("C17a entities absent")?;
    let own = *entities.own_identity();
    // A speed change can resend the actor with the step it took before this leg.
    let earlier = entities
        .iter()
        .find(|entity| entity.entity.identity == own)
        .and_then(|entity| entity.motion)
        .map(|motion| motion.translation_revision);
    let started = tokio::time::Instant::now();
    let result = client
        .session_mut()
        .target_walk(ActorPosition {
            x: i32::from(to.x),
            y: i32::from(to.y),
            floor: basis.floor(to.floor),
        })
        .await?;
    if result.status != CommandStatus::Accepted || result.payload != [8, 1] {
        return Err("C17a native automatic walk refused".into());
    }
    let mut positions = rest.iter();
    let mut previous = from;
    let mut durations = Vec::new();
    let mut translation = earlier;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        for event in client.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = &event {
                let entries = delta.value.update.iter().chain(&delta.value.enter);
                for motion in entries
                    .filter(|entry| entry.entity.identity == own)
                    .filter_map(|entry| entry.motion)
                {
                    let revision = Some(motion.translation_revision);
                    if motion.step_duration_ms > 0 && revision > translation {
                        translation = revision;
                        durations.push(motion.step_duration_ms);
                    }
                }
            }
            let observed = match event {
                SessionEvent::WorldSpatial(delta) => Some(delta.value.actor_position),
                SessionEvent::WorldSpatialEntities(delta) => Some(delta.value.actor_position),
                _ => None,
            };
            if let Some(position) = observed {
                let at = tile(position)?;
                if at == previous {
                    continue;
                }
                if positions.next() != Some(&at) {
                    return Err("C17a automatic walk deviated from fixed corridor".into());
                }
                previous = at;
            }
        }
        if previous == to {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17a missing automatic walk position frames".into());
        }
        client.service_liveness(Duration::from_millis(5)).await?;
    }
    // The corridor has one ground speed, so every step has the same duration.
    let &last = durations.last().ok_or("C17a too few movement frames")?;
    if durations.len() + 1 < cells.len() || durations.iter().any(|duration| *duration != last) {
        return Err(
            format!("C17a steps lack one committed duration: durations={durations:?}").into(),
        );
    }
    let duration = Duration::from_millis(last.into());
    let paced = duration * u32::try_from(cells.len().saturating_sub(2))?;
    if started.elapsed() + Duration::from_millis(25) < paced {
        return Err("C17a automatic walk outran its committed step duration".into());
    }
    Ok(duration)
}
async fn cadence(client: &mut DevClientSession, cells: &[TilePos]) -> TestResult<Duration> {
    let outward = cadence_leg(client, cells).await?;
    let reverse: Vec<_> = cells.iter().rev().copied().collect();
    let inward = cadence_leg(client, &reverse).await?;
    if outward.abs_diff(inward) > Duration::from_millis(25) {
        return Err("C17a forward/reverse speed measurements disagree".into());
    }
    Ok((outward + inward) / 2)
}
fn same_cadence(a: Duration, b: Duration) -> bool {
    a.abs_diff(b) <= Duration::from_millis(25)
}
fn faster(a: Duration, baseline: Duration) -> bool {
    a + Duration::from_millis(25) < baseline
}

// Expected values come from the pinned spell plan and production movement table;
// only the separately observed position frames can satisfy the row actions.
fn expected_cadence(
    spell: Option<&crate::spell::SpellDefinition>,
    level: u32,
    ground: u16,
) -> TestResult<Duration> {
    use oteryn_gameplay_characters::speed::{StepSpeedTable, effective_speed, player_base_speed};
    use oteryn_gameplay_spell_rules::native_companions as native;
    let base = player_base_speed(level).ok_or("C17a invalid observed player level")?;
    let delta = if let Some(spell) = spell {
        let crate::spell::Execution::NativeProfile(profile) = &spell.execution else {
            return Err("C17a missing native speed profile".into());
        };
        let facts = native::CompanionFacts::Haste(native::HasteFacts {
            caster: native::SpeedRecipient {
                id: 1,
                base_speed: i32::try_from(base)?,
                is_familiar: false,
                haste_suppressed: false,
                paralyze_suppressed: false,
                conditions: Vec::new(),
            },
            owned_summons: Vec::new(),
            swift_grade: native::SwiftGrade::None,
        });
        let native::CompanionPlan::Haste(plan) = native::plan(
            &profile.spell()["execution"]["native_behavior"]["parameters"],
            &facts,
        )
        .map_err(|error| format!("C17a expected speed plan: {error:?}"))?
        else {
            return Err("C17a unexpected speed plan".into());
        };
        match plan.caster_combat.operation {
            native::SpeedOperation::Start { condition, .. } => i64::from(condition.delta),
            _ => return Err("C17a expected new speed condition".into()),
        }
    } else {
        0
    };
    StepSpeedTable::embedded()
        .and_then(|table| table.step_duration(effective_speed(i64::from(base), delta, 0), ground))
        .ok_or_else(|| "C17a no production speed-table duration".into())
}

async fn cast_support(
    client: &mut DevClientSession,
    book: &crate::spell::SpellBook,
    words: &str,
) -> TestResult<u64> {
    let spell = book.spoken(words).ok_or("C17a support spell absent")?.spell;
    if spell.learning_required {
        return Err(
            format!("C17a {words} requires an unimplemented player teacher journey").into(),
        );
    }
    let player_level = level(client).await?;
    client.take_events();
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C17a caster vitals absent")?;
    let cast = say(client, words).await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != ChatDisposition::Ok {
        return Err(format!("C17a player cast {words} refused: {:?}; observed_level={player_level} required_level={} observed_mana={} cost={:?} required_vocations={:?} premium_required={}; the fixture grants level and vocation only; source:crates/gameplay/dispatch/src/gameplay_transport/composed_admission/spells.rs:225", cast.disposition, spell.level, before.mana, spell.mana, spell.vocations, spell.premium).into());
    }
    let crate::spell::ManaCost::Fixed(mana) = spell.mana else {
        return Err("C17a non-fixed mana cost".into());
    };
    let mut debit = ManaDebit::new(before, mana);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::ActorVitals(delta) = event {
                debit.observe(delta.value);
            }
        }
        if debit.seen {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "C17a support cast has no exact mana debit frame: mana={:?} cost={mana}",
                debit.trail
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
    Ok(cast.result_server_sequence)
}
async fn expire_speed(
    client: &mut DevClientSession,
    cells: &[TilePos],
    baseline: Duration,
    online: Duration,
    duration: Duration,
) -> TestResult {
    // A condition restored through admission can pause while offline. What was left of the
    // authored lifetime at logout is the most that can remain now, however long the login took.
    let until = tokio::time::Instant::now() + duration.saturating_sub(online);
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    if !same_cadence(cadence(client, cells).await?, baseline) {
        return Err("C17a expired speed condition did not restore baseline cadence".into());
    }
    Ok(())
}
async fn haste(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    let book = native_spell_book()?;
    let haste = book.spoken("utani hur").ok_or("C17a haste absent")?.spell;
    let strong = book
        .spoken("utani gran hur")
        .ok_or("C17a strong haste absent")?
        .spell;
    let duration = |spell: &crate::spell::SpellDefinition| -> TestResult<Duration> {
        let crate::spell::Execution::NativeProfile(profile) = &spell.execution else {
            return Err("C17a native speed profile absent".into());
        };
        let ms =
            profile.spell()["execution"]["native_behavior"]["parameters"]["caster"]["duration_ms"]
                .as_u64()
                .filter(|ms| *ms > 0 && *ms <= 30_000)
                .ok_or("C17a invalid speed condition duration")?;
        Ok(Duration::from_millis(ms))
    };
    let player_level = prepare_spell_access(client, haste).await?;
    let haste_duration = duration(haste)?;
    let strong_duration = duration(strong)?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let npcs = crate::qualification::client_world::served_walk(&bytes)?.npcs;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.protection_zone())
            && free_corridor(world, &npcs, at).is_some()
    })
    .ok_or("C17a no reachable fixed-ground PZ speed corridor")?;
    walk(client, world, &path).await?;
    let cells = free_corridor(world, &npcs, tile(client.world_spatial().actor_position)?)
        .ok_or("C17a speed corridor unavailable")?;
    let ground = world.ground_speed(cells[0]);
    let baseline = cadence(client, &cells).await?;
    if !same_cadence(baseline, expected_cadence(None, player_level, ground)?) {
        return Err(
            "C17a baseline has equipment/other conditions or differs from production speed table"
                .into(),
        );
    }
    let sequence = cast_support(client, book, "utani hur").await?;
    let started = tokio::time::Instant::now();
    row.pass("haste-cast", sequence);
    let before_retry = client.actor_vitals().copied();
    // Indexed retry distinguishes spell cooldown from speech flood control.
    let index = (1..=book.source_len())
        .filter_map(|n| u32::try_from(n).ok().and_then(std::num::NonZeroU32::new))
        .find(|index| {
            book.indexed(*index)
                .is_some_and(|spell| spell.key == haste.key)
        })
        .ok_or("C17a haste index absent")?;
    let retry = client
        .cast_spell(
            index,
            oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
            false,
        )
        .await?;
    if retry.disposition != oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::CoolingDown
        || retry.actor_vitals_delta.is_some()
        || client.actor_vitals().copied() != before_retry
    {
        return Err("C17a immediate repeat was not a resource-free spell cooldown refusal".into());
    }
    row.pass("cooldown-no-cost", retry.result_server_sequence);
    let hasted = cadence(client, &cells).await?;
    if !faster(hasted, baseline)
        || !same_cadence(hasted, expected_cadence(Some(haste), player_level, ground)?)
    {
        return Err("C17a haste did not shorten observed server movement cadence".into());
    }
    row.pass("haste-speed", client.last_server_sequence());
    let online = started.elapsed();
    fresh(client, clients, 0xa5).await?;
    if !same_cadence(cadence(client, &cells).await?, hasted) {
        return Err("C17a fresh admission lost haste speed".into());
    }
    row.pass("haste-fresh-admission", served_sequence(client).await?);
    expire_speed(client, &cells, baseline, online, haste_duration).await?;
    row.pass("haste-expiry", client.last_server_sequence());
    prepare_spell_access(client, strong)
        .await
        .map_err(|error| format!("basic Haste lifecycle completed at level {player_level}; Strong Haste access: {error}"))?;
    let recast_started = tokio::time::Instant::now();
    let sequence = cast_support(client, book, "utani hur").await?;
    row.pass("haste-recast", sequence);
    let hasted = cadence(client, &cells).await?;
    if !faster(hasted, baseline)
        || !same_cadence(hasted, expected_cadence(Some(haste), player_level, ground)?)
    {
        return Err("C17a recast did not reapply haste".into());
    }
    let cooldown = haste
        .groups
        .iter()
        .map(|group| group.cooldown_micros)
        .chain([haste.cooldown_micros])
        .max()
        .ok_or("C17a support cooldown absent")?;
    while tokio::time::Instant::now()
        < recast_started + Duration::from_micros(cooldown) + Duration::from_millis(100)
    {
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    let sequence = cast_support(client, book, "utani gran hur").await?;
    let started = tokio::time::Instant::now();
    row.pass("strong-cast", sequence);
    let stronger = cadence(client, &cells).await?;
    if !faster(stronger, hasted)
        || !same_cadence(
            stronger,
            expected_cadence(Some(strong), player_level, ground)?,
        )
    {
        return Err("C17a strong haste did not replace haste with a faster condition".into());
    }
    row.pass("strong-speed-replacement", client.last_server_sequence());
    let online = started.elapsed();
    fresh(client, clients, 0xa6).await?;
    if !same_cadence(cadence(client, &cells).await?, stronger) {
        return Err("C17a fresh admission lost strong haste speed".into());
    }
    row.pass("strong-fresh-admission", served_sequence(client).await?);
    expire_speed(client, &cells, baseline, online, strong_duration).await?;
    row.pass("strong-expiry", client.last_server_sequence());
    fresh(client, clients, 0xa7).await?;
    if !same_cadence(cadence(client, &cells).await?, baseline) {
        return Err("C17a expired speed condition returned after fresh admission".into());
    }
    row.pass("expiry-fresh-admission", served_sequence(client).await?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_rat_route_retries_only_a_native_stationary_refusal() {
        let before = actor_position(TOWN, spatial_basis::Basis::Legacy);
        let moved = ActorPosition { x: before.x + 1, ..before };
        assert!(rat_step_blocked(StepDisposition::Rejected, before, before, false));
        assert!(rat_step_blocked(StepDisposition::Blocked, before, before, false));
        assert!(!rat_step_blocked(StepDisposition::Rejected, before, moved, false));
        assert!(!rat_step_blocked(StepDisposition::Rejected, before, before, true));
        assert!(!rat_step_blocked(StepDisposition::Moved, before, moved, true));
    }

    #[test]
    fn reviewed_spell_level_gap_names_canonical_xp_shortfall() -> TestResult {
        let book = native_spell_book()?;
        let haste = book.spoken("utani hur").ok_or("Haste absent")?.spell;
        require_spell_level(haste, 14, 29_900)?;
        assert!(require_spell_level(haste, 1, 0)
            .is_err_and(|error| error.to_string().contains("xp_shortfall=29900")));
        Ok(())
    }

    #[test]
    fn review_spell_vocation_rejects_guaranteed_refusals_before_progression() -> TestResult {
        use crate::spell::Vocation;
        let book = native_spell_book()?;
        for words in ["utevo res ina \"rat\"", "utana vid", "utani gran hur"] {
            let spell = book.spoken(words).ok_or("native support spell absent")?.spell;
            require_spell_vocation(spell, Vocation::Sorcerer)?;
            assert!(require_spell_vocation(spell, Vocation::Knight).is_err(), "{words}");
        }
        let challenge = book.spoken("exeta res").ok_or("Challenge absent")?.spell;
        require_spell_vocation(challenge, Vocation::EliteKnight)?;
        assert!(require_spell_vocation(challenge, Vocation::Knight).is_err());
        assert!(require_spell_vocation(challenge, Vocation::Sorcerer).is_err());
        let staff = book
            .spoken("exeta vis")
            .ok_or("Enchant Staff absent")?
            .spell;
        require_spell_vocation(staff, Vocation::MasterSorcerer)?;
        assert!(require_spell_vocation(staff, Vocation::Sorcerer).is_err());
        Ok(())
    }

    #[test]
    fn admission_gap_names_the_character_and_preserves_the_cause() {
        let cause = oteryn_dev_client::SessionError::ServerProtocolError {
            code: 1200,
            connection_trace: None,
        };
        let expected_cause = verdict::classify(&cause);
        let error = admission_gap(1, cause.into());
        assert_eq!(
            error.to_string(),
            "admission character_index=1: server closed the connection with E1200"
        );
        assert_eq!(verdict::classify(error.as_ref()), expected_cause);
    }

    #[test]
    fn verdict_requires_every_distinct_action_and_nonzero_frame() {
        let mut row = Row::new("C17c", &["cast", "expiry"]);
        assert!(!row.complete());
        row.pass("cast", 1);
        assert!(!row.complete());
        row.pass("expiry", 2);
        assert!(row.complete());
        row.pass("expiry", 3);
        assert!(!row.complete());
        let mut row = Row::new("C17c", &["cast"]);
        row.pass("cast", 0);
        assert!(!row.complete());
        assert!(!Row::new("C17c", &[]).complete());
    }
    #[test]
    fn speed_comparisons_do_not_pass_for_equal_or_jitter_only_cadence() {
        let ms = Duration::from_millis;
        assert!(same_cadence(ms(300), ms(320)));
        assert!(!faster(ms(300), ms(320)));
        assert!(!faster(ms(300), ms(300)));
        assert!(faster(ms(250), ms(300)));
        assert!(!same_cadence(ms(250), ms(300)));
    }
    #[test]
    fn pinned_haste_profiles_have_distinct_observable_speed_cadences() -> TestResult {
        let book = native_spell_book()?;
        for level in [23, 100] {
            let baseline = expected_cadence(None, level, 150)?;
            let haste = expected_cadence(
                Some(book.spoken("utani hur").ok_or("haste")?.spell),
                level,
                150,
            )?;
            let strong = expected_cadence(
                Some(book.spoken("utani gran hur").ok_or("strong haste")?.spell),
                level,
                150,
            )?;
            assert!(faster(haste, baseline));
            assert!(faster(strong, haste));
        }
        assert!(expected_cadence(None, 0, 150).is_err());
        Ok(())
    }
    #[test]
    fn general_stats_level_uses_the_production_encoder() -> TestResult {
        use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
        use oteryn_protocol_oteryn::cyclopedia_character::{
            CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1, GeneralStats, MovementSpeed, TabView,
        };
        let payload = TabView::GeneralStats(GeneralStats {
            level: 23,
            ..Default::default()
        })
        .encode()
        .map_err(|error| format!("stats encode: {error:?}"))?;
        let mut reply = GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload,
        };
        assert_eq!(general_stats::decode_live(&reply, &[]).ok_or("legacy stats")?.0.level, 23);
        let capabilities = [CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1];
        MovementSpeed::encode_suffix(Some(MovementSpeed { current: 220, base: 220 }), &mut reply.payload);
        assert!(general_stats::decode_live(&reply, &[]).is_none());
        assert_eq!(general_stats::decode_live(&reply, &capabilities).ok_or("extended stats")?.0.level, 23);
        reply.payload.truncate(13);
        assert!(general_stats::decode_live(&reply, &capabilities).is_none());
        reply.payload = vec![0; 42];
        assert!(general_stats::decode_live(&reply, &[]).is_none());
        Ok(())
    }
    #[test]
    fn illusion_speech_resolves_both_real_and_negative_parameters() -> TestResult {
        let book = native_spell_book()?;
        for (words, parameter) in [
            ("utevo res ina \"rat\"", "rat"),
            (
                "utevo res ina \"E2EF5 nonexistent creature\"",
                "E2EF5 nonexistent creature",
            ),
        ] {
            let spoken = book.spoken(words).ok_or("parameter speech not resolved")?;
            assert_eq!(spoken.spell.key, "candidate:spell/creature_illusion");
            assert_eq!(spoken.parameter.as_deref(), Some(parameter));
        }
        Ok(())
    }
}

const PARALYZE_ACTIONS: &[&str] = &[
    "acquire-paralyze",
    "illegal-floor-no-cost",
    "target-baseline",
    "paralyze-cast-and-debit",
    "target-paralyzed-speed",
    "target-expiry",
    "fresh-admission-rune-custody",
];
const BARRIER_ACTIONS: &[&str] = &[
    "acquire-magic-wall",
    "wall-illegal-floor-no-cost",
    "wall-cast-and-debit",
    "wall-map-item",
    "wall-blocked-traversal",
    "wall-expiry-and-traversal",
    "acquire-wild-growth",
    "growth-illegal-floor-no-cost",
    "growth-cast-and-debit",
    "growth-map-item",
    "growth-blocked-traversal",
    "growth-expiry-and-traversal",
    "fresh-admission-barrier-custody",
];

/// Paralyze and Wild Growth are refused on a no-PvP World, so both rows use the Open PvP one.
async fn rune_rows(clients: &SeamClients<'_>, world: &BundleWorld) {
    use pvp_fixture::{ADVENTURER, PvpWorld, RUNE_CASTER};
    let rows = [
        ("C16b", PARALYZE_ACTIONS, 0xb0),
        ("C16a", BARRIER_ACTIONS, 0xb4),
    ];
    for (id, _, _) in rows {
        character_prep::declare_seeded(
            id,
            "open-pvp-world,level-100-druid-magic-level-18,bank-gold,carried-runes",
            "level, vocation, magic level, gold and the runes are fixtures: no reachable vendor sells them; the player casts every rune",
        );
    }
    let fixture = match PvpWorld::prepared(clients, "E2EF5", &[ADVENTURER, RUNE_CASTER]).await {
        Ok(fixture) => fixture,
        Err(error) => {
            for (id, actions, _) in rows {
                Row::new(id, actions).finish(Err(verdict::not_started("fixture-prepared", &*error)));
            }
            return;
        }
    };
    let clients = &fixture.clients(clients);
    for (id, actions, tag) in rows {
        let mut row = Row::new(id, actions);
        let watch = row.0.watch();
        let result: TestResult = async {
            let _row = watch.enter();
            let mut client = admit_with_runes(clients, tag, id).await?;
            let mut peer_cancelled = false;
            let mut completed = false;
            let deadline = format!("{id} 240s journey deadline; remaining actions unproven");
            let result = watch
                .bound(Duration::from_secs(240), deadline, async {
                    let result = if id == "C16b" {
                        paralyze(&mut row, &mut client, clients, world, &mut peer_cancelled).await
                    } else {
                        barriers(&mut row, &mut client, clients, world).await
                    };
                    completed = true;
                    result
                })
                .await;
            if !completed || peer_cancelled {
                return result;
            }
            // Also close this admission on prerequisite failures and assertion errors.
            let cleanup = rune_cleanup(&mut client, world).await;
            if let Err(error) = &cleanup {
                evidence(&format!("E2EF5_GAP {id} cleanup: {error}"));
            }
            result?;
            cleanup
        }
        .await;
        row.finish(result);
    }
}

/// Runes granted to the caster of a rune row, two of each.
const GRANTED_RUNES: u32 = 2;

/// Admits the caster with its declared runes, then again so that the served snapshot has them.
async fn admit_with_runes(
    clients: &SeamClients<'_>,
    tag: u8,
    row: &str,
) -> TestResult<DevClientSession> {
    let runes: &[(u32, u32)] = match row {
        "C16b" => &[(3165, GRANTED_RUNES)],
        "C16c" => &[(3203, GRANTED_RUNES)],
        // The backpack is the item that Chameleon copies and Disintegrate removes.
        "C16d" => &[(2854, 1), (3197, GRANTED_RUNES)],
        _ => &[(3180, GRANTED_RUNES), (3156, GRANTED_RUNES)],
    };
    let mut seed = admit_row(clients, tag, 1).await?;
    let socket = pvp_fixture::control_socket_env(clients.world);
    let granted = character_prep::grant_items_at(socket, &seed, runes).await;
    player_logout(&mut seed).await?;
    granted?;
    drop(seed);
    admit_row(clients, tag, 1).await
}

/// The carried rune of a fixture grant, as the served inventory shows it.
async fn granted_rune(
    client: &mut DevClientSession,
    id: u32,
) -> TestResult<(std::num::NonZeroU32, u64)> {
    // The admission snapshot itself has sequence zero; a query gives an observed server frame.
    level(client).await?;
    let reference = provisioning::item_reference(&provisioning::item_index()?, id)?;
    let carried = rune_quantity(client, reference)?;
    if carried < u64::from(GRANTED_RUNES) {
        return Err(format!("rune {id} fixture grant not served: carried={carried}").into());
    }
    Ok((reference, client.last_server_sequence()))
}

/// Brings the character back to the protection zone around the town start and logs it out. A
/// journey can end below the town, so the way back also uses ladders. Any protection-zone tile
/// beside the start will do: an NPC can stand on the start tile itself.
pub(super) async fn rune_cleanup(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    // A cast field, a barrier included, and an attack on a player keep the caster out of every
    // protection zone while his block runs (spell_item_transaction.rs:2897). The server then
    // answers a step into one with Blocked, and no frame names the reason. The cleanup starts
    // after the last such cast, so the block has ended after its full stored length.
    let block = Duration::from_millis(
        crate::durability::pvp_state::PVP_BLOCK_MS
            + crate::durability::pvp_state::PVP_WRITE_AHEAD_SLACK_MS,
    );
    let unblocked = tokio::time::Instant::now() + block;
    while let Err(error) = return_to_protection_zone(client, world).await {
        if tokio::time::Instant::now() >= unblocked
            || !at_refused_protection_zone(client, world, &error.to_string())?
        {
            return close_rune_journey(client, Err(error)).await;
        }
        verdict::Harness::global().bounded_wait(unblocked, "protection-zone-block");
        evidence("E2EF5_OBSERVATION protection zone entry refused; waiting for the block to end");
        client.service_liveness(Duration::from_secs(1)).await?;
    }
    close_rune_journey(client, Ok(())).await
}

/// Whether `error` is a Blocked step of a player beside, and still outside, a protection zone.
fn at_refused_protection_zone(
    client: &DevClientSession,
    world: &BundleWorld,
    error: &str,
) -> TestResult<bool> {
    let protected = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.protection_zone())
    };
    let here = tile(client.world_spatial().actor_position)?;
    Ok(error.contains("disposition: Blocked")
        && !protected(here)
        && [
            StepDirection::North,
            StepDirection::East,
            StepDirection::South,
            StepDirection::West,
        ]
        .into_iter()
        .filter_map(|direction| destination(world, here, direction))
        .any(protected))
}

async fn return_to_protection_zone(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = town_action_route(
        world,
        from,
        |at| {
            at.floor == TOWN.floor
                && at.x.abs_diff(TOWN.x).max(at.y.abs_diff(TOWN.y)) <= 3
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| tile.protection_zone())
        },
        true,
    )
    .ok_or_else(|| format!("rune journey return route unavailable from {from:?}"))?;
    walk_town_actions(client, world, &path).await
}

/// Both players walk home at the same time, `front` ahead; whoever arrives first stays served.
async fn return_together(
    front: &mut DevClientSession,
    back: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    use std::sync::atomic::{AtomicUsize, Ordering};
    async fn go(
        client: &mut DevClientSession,
        world: &BundleWorld,
        walking: &AtomicUsize,
    ) -> TestResult {
        return_to_protection_zone(client, world).await?;
        walking.fetch_sub(1, Ordering::Relaxed);
        while walking.load(Ordering::Relaxed) > 0 {
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
        }
        Ok(())
    }
    select_monster(back, None).await?;
    let walking = AtomicUsize::new(2);
    tokio::try_join!(go(front, world, &walking), go(back, world, &walking))?;
    Ok(())
}

async fn close_rune_journey(client: &mut DevClientSession, travel: TestResult) -> TestResult {
    let close = player_logout(client).await;
    match (travel, close) {
        (Err(travel), Err(close)) => Err(format!("{travel}; {close}").into()),
        (travel, close) => travel.and(close),
    }
}

// An independently admitted observer must answer native liveness while the
// other player walks or waits out combat logout. Keep pushed evidence queued.
pub(super) async fn with_observer_liveness<T>(
    observer: &mut DevClientSession,
    operation: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    observe_liveness(observer, true, operation).await
}

// The same for a player whose pushed evidence nobody reads: a long walk in a busy street
// pushes more deltas than the session queues, and an undrained queue ends that session.
pub(super) async fn with_idle_observer<T>(
    observer: &mut DevClientSession,
    operation: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    observe_liveness(observer, false, operation).await
}

async fn observe_liveness<T>(
    observer: &mut DevClientSession,
    keep_events: bool,
    operation: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    let mut operation = std::pin::pin!(operation);
    let mut completed = None;
    loop {
        if !keep_events {
            observer.take_events();
        }
        let mut service = std::pin::pin!(observer.service_liveness(Duration::from_millis(50)));
        let serviced = std::future::poll_fn(|context| {
            if completed.is_none()
                && let std::task::Poll::Ready(result) = operation.as_mut().poll(context)
            {
                completed = Some(result);
            }
            // Finish an in-progress frame even when the operation completed;
            // cancelling service_liveness mid-frame would corrupt this socket.
            service.as_mut().poll(context)
        })
        .await;
        if let Err(error) = serviced {
            // In particular, let peer cleanup finish if the caster connection
            // failed. Do not cancel a logout/return operation with its observer.
            if let Some(result) = completed.take() {
                result?;
            } else {
                operation.await?;
            }
            return Err(error.into());
        }
        if let Some(result) = completed.take() {
            return result;
        }
    }
}

pub(super) async fn player_logout(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    loop {
        let reply = client.session_mut().logout().await?;
        if reply.result == Some(LogoutResult::Accepted) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("player logout still refused after combat wait: {reply:?}").into());
        }
        if matches!(reply.result, Some(LogoutResult::InFight { .. })) {
            fight_adjacent_creature(client).await?;
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

/// Each hit of an adjacent monster renews the fight that refuses the logout, so a character
/// that waits beside one is never released. Fight it, as a player would.
async fn fight_adjacent_creature(client: &mut DevClientSession) -> TestResult {
    let at = client.world_spatial().actor_position;
    let adjacent = client.world_entities().and_then(|entities| {
        entities
            .others()
            .find(|entry| {
                entry.kind == oteryn_dev_client::EntityKind::Creature
                    && entry.position.floor == at.floor
                    && entry
                        .position
                        .x
                        .abs_diff(at.x)
                        .max(entry.position.y.abs_diff(at.y))
                        <= 1
            })
            .map(|entry| entry.entity)
    });
    let targeted = client
        .session_mut()
        .combat_state()
        .and_then(|state| state.target);
    if let Some(creature) = adjacent
        && targeted != Some(creature)
    {
        let reply = client.session_mut().attack_target(Some(&creature)).await?;
        evidence(&format!("FIXTURE_LOGOUT fighting={creature:?} reply={:?}", reply.disposition));
    }
    Ok(())
}

fn rune_quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(client
        .inventory()
        .ok_or("native inventory absent")?
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == reference)
        .map(|entry| u64::from(entry.count.get()))
        .sum())
}
fn rune_handle(
    client: &DevClientSession,
    reference: std::num::NonZeroU32,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == reference)
        })
        .map(|entry| entry.handle)
        .ok_or_else(|| format!("no carried rune handle for definition {reference}").into())
}

// Content selects a real seller and navigation target. Neither source data nor an
// accepted trade receipt proves acquisition: require the subsequent inventory frame.
pub(super) async fn acquire_rune(
    client: &mut DevClientSession,
    world: &BundleWorld,
    id: u32,
) -> TestResult<(std::num::NonZeroU32, u64)> {
    acquire_units(client, world, id, 2).await
}

/// The ordinary trade sells a non-stackable item one unit per command
/// (crates/gameplay/economy/src/npc_trade.rs `units != 1`), so the caller names the quantity.
async fn acquire_units(
    client: &mut DevClientSession,
    world: &BundleWorld,
    id: u32,
    quantity: u32,
) -> TestResult<(std::num::NonZeroU32, u64)> {
    use oteryn_dev_client::client_runtime::npc_shop as runtime;
    use oteryn_protocol_oteryn::npc_service as wire;
    // Parsing the pinned content takes longer than the server waits for liveness.
    let (index, reference, trades) = off_session_task(client, move || {
        let load = || -> TestResult<_> {
            let index = provisioning::item_index()?;
            let reference = provisioning::item_reference(&index, id)?;
            let trades: serde_json::Value = crate::qualification::authored_trade_catalogue()?;
            Ok((index, reference, trades))
        };
        load().map_err(|error| error.to_string())
    })
    .await??;
    let item_key = format!("oteryn:item.tibia.i{id}");
    let sellers: BTreeSet<_> = trades["records"]
        .as_array()
        .ok_or("trade records absent")?
        .iter()
        .filter_map(|record| {
            let declaration = &record["declaration"];
            declaration["offers"]
                .as_array()?
                .iter()
                .any(|offer| {
                    offer["direction"] == "SellToPlayer" && offer["item"]["key"] == item_key
                })
                .then(|| declaration["identity"]["key"].as_str())
                .flatten()
                .and_then(|key| key.strip_prefix("oteryn:service.trade."))
                .map(|name| format!("oteryn:npc.{name}"))
        })
        .collect();
    let bundle = required("NODE_BOOT_WORLD_BUNDLE")?;
    let metadata = off_session_task(client, move || {
        let load = || -> TestResult<_> {
            Ok(crate::qualification::client_world::served_walk(
                &std::fs::read(bundle)?,
            )?)
        };
        load().map_err(|error| error.to_string())
    })
    .await??;
    let here = tile(client.world_spatial().actor_position)?;
    // One search for the nearest seller: a search per seller walks the whole town window again
    // for every one out of reach, and that outlasts server liveness.
    let near = |npc: &oteryn_world_bundle::npc::Npc, at: TilePos| {
        npc.placements
            .iter()
            .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3)
    };
    let offered: Vec<_> = metadata
        .npcs
        .npcs
        .iter()
        .filter(|npc| sellers.contains(&npc.key))
        .collect();
    let found = std::cell::Cell::new(None);
    let reached = route(world, here, |at| {
        found.set(offered.iter().copied().find(|npc| near(npc, at)));
        found.get().is_some()
    });
    let selected = reached.and_then(|_| found.get());
    let Some(npc) = selected else {
        let balances = runtime::balances(client.session_mut()).await?;
        return Err(format!("rune {id} acquisition blocked: no player-walk route within the admitted town window to a compiled-world seller; eligible_sellers={sellers:?}; observed_balances={balances:?}; carried_quantity={}; no item mint or remote vendor interaction; source:crates/gameplay/dispatch-npc/src/gameplay_transport/npc_trade_command.rs:1", rune_quantity(client, reference)?).into());
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(125);
    loop {
        let vendor_route = route(world, tile(client.world_spatial().actor_position)?, |at| {
            npc.placements.iter().any(|placement| {
                placement.floor == at.floor
                    && at.x.abs_diff(placement.x).max(at.y.abs_diff(placement.y)) <= 3
            })
        }).ok_or_else(|| format!("rune {id}: return walking route to {} unavailable", npc.key))?;
        walk(client, world, &vendor_route).await?;
        let actor = npc_lookup::live_npc(client, world, npc).await?;
        for text in ["hi", "trade"] {
            let reply = runtime::talk(
                client.session_mut(),
                &wire::NpcTalkIntent {
                    npc_actor: actor,
                    text: text.into(),
                },
            )
            .await?;
            if reply != wire::NpcIntentDisposition::Ok {
                return Err(format!("rune {id} vendor {} {text} refused: {reply:?}", npc.key).into());
            }
        }
        let delta = client
            .session_mut()
            .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
            .await?;
        let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
            .map_err(|error| format!("rune shop decode: {error:?}"))?;
        let (offer_index, offer) = window
            .offers
            .iter()
            .enumerate()
            .find(|(_, offer)| {
                offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == reference.get()
            })
            .ok_or_else(|| format!("rune {id} not offered by live vendor {}", npc.key))?;
        let before = rune_quantity(client, reference)?;
        let balances = runtime::balances(client.session_mut()).await?;
        client.take_events();
        let reply = runtime::buy(
            client.session_mut(),
            &wire::NpcTradeIntent {
                npc_actor: actor,
                catalogue_revision: window.open.ok_or("rune shop closed")?.1,
                offer_index: u32::try_from(offer_index)?,
                side: offer.side,
                quantity,
                expected_unit_price: offer.unit_price,
            },
        )
        .await?;
        if reply != wire::NpcIntentDisposition::Ok {
            let price = u64::from(offer.unit_price) * u64::from(quantity);
            if reply == wire::NpcIntentDisposition::Rejected
                && balances.is_some_and(|gold| gold.carried_gold.saturating_add(gold.bank_gold) < price)
            {
                verdict::Harness::global().bounded_wait(deadline, "rune-purchase-funds");
                let hunt = async {
                    let (corpse, _) = player_corpse(client, world, &[]).await?;
                    loot_corpse_coins(client, corpse, &index).await
                };
                match tokio::time::timeout_at(deadline, hunt).await {
                    Ok(Ok(())) => continue,
                    Ok(Err(error)) => {
                        return Err(format!("rune {id} funds: real hunt/loot failed: {error}; vendor={} price={price} observed_balances={balances:?}; source:crates/gameplay/dispatch-npc/src/gameplay_transport/npc_trade_command.rs:342", npc.key).into());
                    }
                    Err(_) => {
                        return Err(format!("rune {id} funds: hunt budget exhausted; vendor={} price={price} observed_balances={balances:?}; source:crates/gameplay/dispatch-npc/src/gameplay_transport/npc_trade_command.rs:342", npc.key).into());
                    }
                }
            }
            let room = carried_room(client).await?;
            return Err(format!("rune {id} player purchase refused by {}: {reply:?}; quantity={quantity} unit_price={} observed_balances={balances:?} carried_quantity={before} {room}; no earned funds or rune were granted by this journey; source:crates/gameplay/dispatch-npc/src/gameplay_transport/npc_trade_command.rs:1", npc.key, offer.unit_price).into());
        }
        let expected = before
            .checked_add(u64::from(offer.count) * u64::from(quantity))
            .ok_or("rune quantity overflow")?;
        let sequence = inventory_quantity(client, reference, expected).await?;
        return Ok((reference, sequence));
    }
}

/// What a refused purchase needs to be judged: the direct entries of the main backpack and the
/// free capacity, which the server sends every few seconds.
async fn carried_room(client: &mut DevClientSession) -> TestResult<String> {
    let entries = client
        .inventory()
        .ok_or("inventory absent after a refused purchase")?
        .entries
        .len();
    let until = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        for event in client.take_events() {
            if let SessionEvent::InventoryCapacity(delta) = event {
                return Ok(format!("backpack_entries={entries} {:?}", delta.value));
            }
        }
        if tokio::time::Instant::now() >= until {
            return Ok(format!("backpack_entries={entries} capacity=not-sent"));
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn corpse_coin_handle(
    detail: oteryn_dev_client::EntityDetail,
) -> Option<oteryn_protocol_oteryn::item_view::ItemHandle> {
    use oteryn_dev_client::EntityDetail::{Object, ObjectWithAppearance};
    match detail {
        Object { item_handle, .. } | ObjectWithAppearance { item_handle, .. } => item_handle,
        _ => None,
    }
}

#[test]
fn corpse_coin_loot_uses_handles_from_both_wire_object_variants() {
    use oteryn_dev_client::EntityDetail::{Object, ObjectWithAppearance};
    let handle = Some(std::num::NonZeroU64::MIN);
    for item_handle in [None, handle] {
        assert_eq!(
            corpse_coin_handle(Object {
                item_definition_ref: 402,
                quantity: 1,
                item_handle,
            }),
            item_handle,
        );
        assert_eq!(
            corpse_coin_handle(ObjectWithAppearance {
                item_definition_ref: 402,
                quantity: 1,
                item_handle,
                appearance_id: std::num::NonZeroU16::MIN,
            }),
            item_handle,
        );
    }
}

async fn loot_corpse_coins(
    client: &mut DevClientSession,
    corpse: oteryn_dev_client::WorldSpatialEntity,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    let Some(handle) = corpse_coin_handle(corpse.detail) else {
        return Err("Rat corpse has no server-issued item handle".into());
    };
    let use_reply = client.use_item(handle).await?;
    if use_reply.status != CommandStatus::Accepted
        || use_reply.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("Rat corpse USE refused: {use_reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let entries = loop {
        if let Some(view) = client.open_container().filter(|view| view.container_handle == Some(handle)) {
            break view.entries.clone();
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Rat corpse container frame missing".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    let coins = [3031, 3035, 3043]
        .map(|id| provisioning::item_reference(index, id))
        .into_iter().collect::<TestResult<Vec<_>>>()?;
    for item in entries {
        let Some(reference) = coins.iter().copied().find(|coin| *coin == item.item_definition_ref) else { continue };
        let expected = rune_quantity(client, reference)?.checked_add(u64::from(item.count.get()))
            .ok_or("Rat coin quantity overflow")?;
        client.take_events();
        let reply = client.move_item(&oteryn_dev_client::ItemMoveIntent {
            source: item.handle,
            destination: oteryn_dev_client::ItemMoveDestination::MainBackpack,
        }).await?;
        if reply.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved {
            return Err(format!("Rat coin loot move refused: {reply:?}").into());
        }
        inventory_quantity(client, reference, expected).await?;
    }
    Ok(())
}

async fn inventory_quantity(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
    expected: u64,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event
                && delta
                    .value
                    .entries
                    .iter()
                    .filter(|entry| entry.item_definition_ref == reference)
                    .map(|entry| u64::from(entry.count.get()))
                    .sum::<u64>()
                    == expected
            {
                return Ok(delta.server_sequence);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("rune inventory frame missing: definition={reference} expected={expected} observed={}", rune_quantity(client, reference)?).into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn rune_use(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
    creature: Option<oteryn_dev_client::EntityRef>,
    position: Option<ActorPosition>,
) -> TestResult<(oteryn_protocol_oteryn::world_object::UseDisposition, u64)> {
    use oteryn_protocol_oteryn::{actor_spell::SpellTargetPosition, world_object as wire};
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_RUNE_USE_V1)
    {
        return Err("RUNE_USE_V1 not negotiated on admitted native client".into());
    }
    let payload = wire::encode_item_use_intent(&wire::UseIntent {
        target: wire::UseTarget::Item(rune_handle(client, reference)?),
        use_with: creature,
        use_with_map_item: None,
        use_with_position: position.map(|at| SpellTargetPosition {
            x: at.x,
            y: at.y,
            floor: at.floor,
        }),
    })
    .map_err(|error| format!("rune USE encode: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    // A busy server refuses the USE without spending the rune: press it again, as a player does.
    // Any other refusal is the answer of this USE.
    let (reply, disposition) = loop {
        let reply = client.session_mut().world_context_use(&payload).await?;
        if character_prep::is_busy_refusal(reply.status, &reply.payload)
            && tokio::time::Instant::now() < deadline
        {
            evidence(&format!("busy rune USE repeated: definition={reference}"));
            client.service_liveness(Duration::from_millis(100)).await?;
            continue;
        }
        let (result, detail) =
            oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
                .map_err(|error| format!("rune refusal decode: {error:?} {reply:?}"))?;
        let disposition = wire::decode_use_result(result)
            .map_err(|error| format!("rune USE decode: {error:?} {reply:?}"))?;
        if reply.status != CommandStatus::Accepted {
            evidence(&format!(
                "rune USE refused: definition={reference} detail={detail:?} payload={:?} own={:?} target={creature:?}",
                reply.payload,
                client.world_spatial().actor_position
            ));
        }
        break (reply, disposition);
    };
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "native rune command status={:?} disposition={disposition:?}",
            reply.status
        )
        .into());
    }
    Ok((disposition, reply.server_sequence))
}

/// Whether anything was taken from `before`. Natural regeneration may add health, mana or soul
/// points while a refusal is watched; a spent cast or a hit only lowers them.
fn paid_vitals(
    client: &DevClientSession,
    before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
) -> bool {
    client.actor_vitals().is_none_or(|now| {
        now.health < before.health
            || now.mana < before.mana
            || now.soul < before.soul
            || oteryn_protocol_oteryn::actor_spell::ActorVitals {
                health: before.health,
                mana: before.mana,
                soul: before.soul,
                ..*now
            } != before
    })
}

async fn illegal_floor(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
) -> TestResult<u64> {
    let before = client
        .inventory()
        .cloned()
        .ok_or("rune refusal inventory absent")?;
    let vitals = client
        .actor_vitals()
        .copied()
        .ok_or("rune refusal vitals absent")?;
    let mut wrong = client.world_spatial().actor_position;
    wrong.floor = if wrong.floor == -15 {
        -14
    } else {
        wrong.floor - 1
    };
    let (reply, sequence) = rune_use(client, reference, None, Some(wrong)).await?;
    if reply != oteryn_protocol_oteryn::world_object::UseDisposition::TargetIllegal {
        return Err(format!("cross-floor rune expected TargetIllegal, observed {reply:?}").into());
    }
    // A later native read is an ordering barrier; the final re-admission also
    // checks that neither refusal nor successful use resurrects consumed runes.
    level(client).await?;
    if client.inventory() != Some(&before) || paid_vitals(client, vitals) {
        return Err("cross-floor refusal changed carried items or vitals".into());
    }
    // The refused rune also costs the 2 s cooldown of the next rune.
    client.service_liveness(Duration::from_secs(2)).await?;
    Ok(sequence)
}

pub(super) async fn cast_rune(
    client: &mut DevClientSession,
    spell: &crate::spell::SpellDefinition,
    reference: std::num::NonZeroU32,
    creature: Option<oteryn_dev_client::EntityRef>,
    position: Option<ActorPosition>,
) -> TestResult<(u64, u64)> {
    let before = rune_quantity(client, reference)?;
    let vitals = client
        .actor_vitals()
        .copied()
        .ok_or("rune cast vitals absent")?;
    let player_level = level(client).await?;
    let crate::spell::ManaCost::Fixed(mana) = spell.mana else {
        return Err("rune cast requires fixed authored mana".into());
    };
    client.take_events();
    let (reply, sequence) = rune_use(client, reference, creature, position).await?;
    if reply != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
        return Err(format!("rune {} player USE refused: {reply:?}; from={:?} target={position:?}; observed_level={player_level} required_level={} observed_mana={} required_mana={mana} required_vocations={:?} premium_required={}; current player eligibility/PvP legality was not bypassed; source:crates/gameplay/dispatch-core/src/gameplay_transport/rune_use_bridge.rs:48", spell.key, client.world_spatial().actor_position, spell.level, vitals.mana, spell.vocations, spell.premium).into());
    }
    let remaining = before
        .checked_sub(1)
        .ok_or("cast consumed an absent rune")?;
    // Preserve map deltas for the barrier caller while awaiting the debit frame.
    // The effect frame is checked by that caller before this payment check.
    Ok((sequence, remaining))
}

/// The most points natural regeneration returns in the few seconds between a cast and its
/// vitals: the observed gain was 4.
const PAYMENT_REGENERATION: u32 = 20;

/// Whether exactly `cost` was taken from `before`, apart from natural regeneration that came
/// before the vitals were read.
fn debited(before: u32, after: u32, cost: u32) -> bool {
    before
        .checked_sub(cost)
        .and_then(|floor| after.checked_sub(floor))
        .is_some_and(|regained| regained <= PAYMENT_REGENERATION && (cost == 0 || regained < cost))
}

#[test]
fn a_rune_payment_allows_only_regeneration() {
    assert!(debited(1492, 1496, 0));
    assert!(debited(1000, 604, 400));
    assert!(!debited(1000, 599, 400));
    assert!(!debited(1000, 800, 400));
    assert!(!debited(5, 5, 3));
}

async fn paid_rune(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
    remaining: u64,
    before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    spell: &crate::spell::SpellDefinition,
) -> TestResult<u64> {
    let crate::spell::ManaCost::Fixed(mana) = spell.mana else {
        return Err("rune payment is not fixed".into());
    };
    // Inventory deltas may already have been consumed by the effect observer;
    // query a later native frame, then compare the applied inventory and vitals.
    level(client).await?;
    if rune_quantity(client, reference)? != remaining
        || client.actor_vitals().is_none_or(|after| {
            !debited(before.mana, after.mana, mana) || !debited(before.soul, after.soul, spell.soul)
        })
    {
        return Err(format!(
            "rune cast lacks exact one-item and mana/soul debit in applied server frames: runes={}/{remaining} mana={mana} soul={} before={before:?} after={:?}",
            rune_quantity(client, reference)?,
            spell.soul,
            client.actor_vitals()
        )
        .into());
    }
    Ok(client.last_server_sequence())
}

async fn rune_rejoin(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    tag: u8,
    expected: &[(std::num::NonZeroU32, u64)],
) -> TestResult<u64> {
    let previous = client.join_snapshot().game_session_id;
    let position = client.world_spatial().actor_position;
    player_logout(client).await?;
    *client = admit_row(clients, tag, 1).await?;
    if previous == client.join_snapshot().game_session_id
        || client.world_spatial().actor_position != position
    {
        return Err("rune persistence did not use a fresh session at retained position".into());
    }
    for &(reference, quantity) in expected {
        if rune_quantity(client, reference)? != quantity {
            return Err(format!("fresh admission rune custody mismatch: definition={reference} expected={quantity} observed={}", rune_quantity(client, reference)?).into());
        }
    }
    served_sequence(client).await
}

// Three equal-ground tiles keep the two observed step timestamps inside the
// six-second paralysis lifetime. The caster stands off the measurement path.
pub(super) fn rune_corridor(world: &BundleWorld, from: TilePos) -> Option<Vec<TilePos>> {
    for direction in [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ] {
        let mut cells = vec![from];
        let mut at = from;
        for _ in 0..2 {
            let Some(next) = destination(world, at, direction) else {
                break;
            };
            if next.floor != from.floor
                || world.ground_speed(next) != world.ground_speed(from)
                || world
                    .base()
                    .tile(next.x, next.y, next.floor)
                    .is_none_or(|tile| tile.protection_zone())
            {
                break;
            }
            cells.push(next);
            at = next;
        }
        if cells.len() == 3
            && world
                .base()
                .tile(from.x, from.y, from.floor)
                .is_some_and(|tile| !tile.protection_zone())
        {
            return Some(cells);
        }
    }
    None
}
fn actor_position(at: TilePos, basis: spatial_basis::Basis) -> ActorPosition {
    basis.position(at)
}

/// The tiles where this client sees another player. One who stays connected beside the temple
/// door closes it for good, unlike a creature, which moves on.
fn seen_players(client: &DevClientSession) -> BTreeSet<TilePos> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.others())
        .filter(|entry| entry.kind == oteryn_dev_client::EntityKind::Player)
        .filter_map(|entry| tile(entry.position).ok())
        .collect()
}

/// The caster's way to a tile beside the corridor that does not step on it: the target stands
/// there, and a corridor in the only doorway would close the way.
fn beside_corridor(
    world: &BundleWorld,
    from: TilePos,
    cells: &[TilePos],
) -> Option<Vec<StepDirection>> {
    route_avoiding(
        world,
        from,
        |at| {
            at.floor == cells[0].floor
                && !cells.contains(&at)
                && at.x.abs_diff(cells[0].x).max(at.y.abs_diff(cells[0].y)) <= 3
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        },
        |at| !cells.contains(&at),
    )
}

async fn paralyze(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    peer_cancelled: &mut bool,
) -> TestResult {
    let book = native_spell_book()?;
    let spell = book
        .rune(3165)
        .ok_or("C16b Paralyze rune not in pinned spell book")?;
    let (reference, sequence) = granted_rune(client, 3165).await?;
    row.pass("acquire-paralyze", sequence);
    row.pass(
        "illegal-floor-no-cost",
        illegal_floor(client, reference).await?,
    );
    // The target in slot 0 is a real player of the same Open PvP World.
    let mut peer = admit_row(clients, 0xb1, 0).await?;
    let result: TestResult = tokio::time::timeout(Duration::from_secs(140), async {
        let to_corridor = |peer: &DevClientSession, caster_at: TilePos| -> TestResult<_> {
            let players = seen_players(peer);
            Ok(route_avoiding(
                world,
                tile(peer.world_spatial().actor_position)?,
                |at| rune_corridor(world, at)
                    .is_some_and(|cells| !cells.iter().any(|cell| players.contains(cell))
                        && beside_corridor(world, caster_at, &cells).is_some()),
                |at| !players.contains(&at),
            ))
        };
        let caster_at = tile(client.world_spatial().actor_position)?;
        let mut path = to_corridor(&peer, caster_at)?;
        if path.is_none() {
            // The caster starts where an earlier row left it, which can be the only doorway of
            // the temple. It walks out of the way before the target starts.
            let aside = route(world, caster_at, |at| {
                at.floor == caster_at.floor
                    && at.x.abs_diff(caster_at.x).max(at.y.abs_diff(caster_at.y)) >= 4
                    && rune_corridor(world, at).is_some()
            })
            .ok_or("C16b caster cannot leave the target's way")?;
            with_idle_observer(&mut peer, walk(client, world, &aside)).await?;
            peer.service_liveness(Duration::from_millis(500)).await?;
            path = to_corridor(&peer, tile(client.world_spatial().actor_position)?)?;
        }
        let mut path = path.ok_or("C16b no reachable non-PZ equal-ground target corridor")?;
        let mut replans = 0;
        // The body of an earlier session can close a passage until the server releases it.
        while let Err(error) = with_idle_observer(client, walk(&mut peer, world, &path)).await {
            replans += 1;
            if replans > 3 {
                return Err(error);
            }
            evidence(&format!("C16b target walk replan={replans} after={error}"));
            with_idle_observer(client, async {
                peer.service_liveness(Duration::from_secs(5)).await?;
                Ok(())
            })
            .await?;
            if let Some(next) = to_corridor(&peer, tile(client.world_spatial().actor_position)?)? {
                path = next;
            }
        }
        let cells = rune_corridor(world, tile(peer.world_spatial().actor_position)?)
            .ok_or("C16b target corridor vanished")?;
        let caster_path = beside_corridor(world, tile(client.world_spatial().actor_position)?, &cells)
            .ok_or("C16b caster cannot approach the independent target")?;
        with_idle_observer(&mut peer, walk(client, world, &caster_path)).await?;
        let target_level = level(&mut peer).await?;
        let ground = world.ground_speed(cells[0]);
        let baseline = with_observer_liveness(client, cadence_leg(&mut peer, &cells)).await?;
        if !same_cadence(baseline, expected_cadence(None, target_level, ground)?) {
            return Err("C16b target baseline does not match production movement speed".into());
        }
        let players = seen_players(&peer);
        let back = route_avoiding(
            world,
            tile(peer.world_spatial().actor_position)?,
            |at| at == cells[0],
            |at| !players.contains(&at),
        )
            .ok_or("C16b target cannot return to speed trial start")?;
        with_idle_observer(client, walk(&mut peer, world, &back)).await?;
        row.pass("target-baseline", peer.last_server_sequence());
        client.service_liveness(Duration::from_millis(50)).await?;
        let target = peer.world_entities().and_then(|entities|
            entities.iter().find(|entity| &entity.entity.identity == entities.own_identity()))
            .map(|entity| entity.entity).ok_or("C16b target own native entity absent")?;
        if client.world_entities().is_none_or(|entities| !entities.iter().any(|entity| entity.entity == target)) {
            return Err("C16b independent target generation is not visible to caster".into());
        }
        let vitals = client.actor_vitals().copied().ok_or("C16b caster vitals absent")?;
        with_idle_observer(&mut peer, async {
            // The target is unmarked: secure mode would refuse the rune.
            super::attack_unmarked_players(client).await?;
            // Leaving the protection zone pauses aggression for a moment.
            client.service_liveness(Duration::from_micros(crate::spell::STAIRHOP_MICROS)).await?;
            Ok(())
        }).await?;
        let started = tokio::time::Instant::now();
        let (_, remaining) = cast_rune(client, spell, reference, Some(target), None).await?;
        // The server starts the paralysis when it commits the cast, no later than this reply.
        let paralyzed_by = tokio::time::Instant::now();
        // This is the server's automatic walking path. Both intermediate own
        // position deltas are required; elapsed client sleeps are not evidence.
        let slowed = with_observer_liveness(client, cadence_leg(&mut peer, &cells)).await?;
        let expected = oteryn_gameplay_characters::speed::StepSpeedTable::embedded()
            .and_then(|table| table.step_duration(40, ground)).ok_or("C16b speed-40 table duration absent")?;
        // The paralysis lasts 6 s from the commit of the cast, which is no later than the reply.
        // Counting from the send would charge the server's answer time to the effect.
        let walked = paralyzed_by.elapsed();
        if walked >= Duration::from_secs(6)
            || !same_cadence(slowed, expected) || !faster(baseline, slowed)
        {
            return Err(format!("C16b no active speed-40 paralysis frames: baseline={baseline:?} observed={slowed:?} expected={expected:?} cast_reply={:?} leg_after_reply={walked:?} limit=6s", paralyzed_by - started).into());
        }
        row.pass("target-paralyzed-speed", peer.last_server_sequence());
        row.pass("paralyze-cast-and-debit", paid_rune(client, reference, remaining, vitals, spell).await?);
        while tokio::time::Instant::now() < paralyzed_by + Duration::from_millis(6200) {
            peer.service_liveness(Duration::from_millis(25)).await?;
            client.service_liveness(Duration::from_millis(25)).await?;
        }
        let reverse: Vec<_> = cells.iter().rev().copied().collect();
        if !same_cadence(with_observer_liveness(client, cadence_leg(&mut peer, &reverse)).await?, baseline) {
            return Err("C16b paralysis failed to expire to the original target speed".into());
        }
        row.pass("target-expiry", peer.last_server_sequence());
        row.pass("fresh-admission-rune-custody", with_idle_observer(&mut peer,
            rune_rejoin(client, clients, 0xb2, &[(reference, remaining)])).await?);
        Ok(())
    }).await.map_err(|_| {
        *peer_cancelled = true;
        "C16b independent-target journey exceeded 140s"
    })?;
    // The second character is restored/closed even when a positive cast fails.
    let cleanup = with_idle_observer(client, rune_cleanup(&mut peer, world)).await;
    if let Err(error) = &cleanup {
        evidence(&format!("E2EF5_GAP C16b peer cleanup: {error}"));
    }
    result?;
    cleanup
}

fn barrier_parameters(spell: &crate::spell::SpellDefinition) -> TestResult<(u64, u64, [u32; 2])> {
    let crate::spell::Execution::NativeProfile(profile) = &spell.execution else {
        return Err("C16a native barrier profile absent".into());
    };
    let effect = &profile.dependencies()["effects"][0];
    let minimum = effect["duration_range_ms"]["minimum"]
        .as_u64()
        .ok_or("barrier minimum duration absent")?;
    let maximum = effect["duration_range_ms"]["maximum"]
        .as_u64()
        .ok_or("barrier maximum duration absent")?;
    if minimum == 0 || maximum < minimum || maximum > 60_000 {
        return Err("C16a unsupported barrier lifetime bounds".into());
    }
    let id = |field: &str| -> TestResult<u32> {
        Ok(effect[field]["key"]
            .as_str()
            .and_then(|key| key.strip_prefix("candidate:item/"))
            .ok_or("barrier exact created item absent")?
            .parse()?)
    };
    Ok((
        minimum,
        maximum,
        [id("created_item")?, id("pvp_safe_item")?],
    ))
}

// Only a pushed map frame for this exact tile can satisfy placement or expiry.
async fn barrier_frame(
    client: &mut DevClientSession,
    at: ActorPosition,
    references: &[std::num::NonZeroU32; 2],
    present: bool,
    after: u64,
    deadline: tokio::time::Instant,
) -> TestResult<(u64, Option<std::num::NonZeroU32>)> {
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let started = tokio::time::Instant::now();
    let first_sequence = client.last_server_sequence();
    let mut seen = Vec::new();
    // Every map frame of the wait, and what the last one that carried this tile showed.
    let mut frames = Vec::new();
    let mut shown = None;
    loop {
        for event in client.take_events() {
            if let SessionEvent::WorldMap(delta) = &event {
                frames.push(delta.server_sequence);
                if let Some(tile) = delta.value.tiles.iter().find(|tile| tile.position == at) {
                    shown = Some((
                        delta.server_sequence,
                        tile.items
                            .iter()
                            .map(|item| item.definition)
                            .collect::<Vec<_>>(),
                    ));
                }
                for tile in &delta.value.tiles {
                    if tile.items.iter().any(|item| {
                        matches!(item.definition, MapDefinition::Item(reference) if references.contains(&reference))
                    }) {
                        seen.push((delta.server_sequence, tile.position));
                    }
                }
            }
            if let SessionEvent::WorldMap(delta) = event
                && delta.server_sequence > after
                && let Some(tile) = delta.value.tiles.iter().find(|tile| tile.position == at)
            {
                let found = tile.items.iter().find_map(|item| match item.definition {
                    MapDefinition::Item(reference) if references.contains(&reference) => {
                        Some(reference)
                    }
                    _ => None,
                });
                if found.is_some() == present {
                    return Ok((delta.server_sequence, found));
                }
            }
        }
        if tokio::time::Instant::now() >= deadline {
            // A busy server skips a map poll and tells nobody (bundle_map_position.rs:125): with
            // no frame at all while other domains advanced, the map was not sent.
            return Err(format!(
                "C16a missing exact barrier map frame: tile={at:?} present={present} after={after} barriers_seen={seen:?} map_frames={frames:?} tile_shown={shown:?} waited={:?} sequences={first_sequence}->{} own_position={:?} expected={references:?}",
                started.elapsed(),
                client.last_server_sequence(),
                client.world_spatial().actor_position,
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn barriers(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    let basis = spatial_basis::current(client)?;
    let book = native_spell_book()?;
    let index = provisioning::item_index()?;
    let mut expected = Vec::new();
    for (id, acquire, refusal, cast, map, block, expiry) in [
        (
            3180,
            "acquire-magic-wall",
            "wall-illegal-floor-no-cost",
            "wall-cast-and-debit",
            "wall-map-item",
            "wall-blocked-traversal",
            "wall-expiry-and-traversal",
        ),
        (
            3156,
            "acquire-wild-growth",
            "growth-illegal-floor-no-cost",
            "growth-cast-and-debit",
            "growth-map-item",
            "growth-blocked-traversal",
            "growth-expiry-and-traversal",
        ),
    ] {
        let spell = book
            .rune(id)
            .ok_or_else(|| format!("C16a rune {id} absent from pinned book"))?;
        let (minimum, maximum, ids) = barrier_parameters(spell)?;
        let references = [
            provisioning::item_reference(&index, ids[0])?,
            provisioning::item_reference(&index, ids[1])?,
        ];
        let (reference, sequence) = granted_rune(client, id).await?;
        row.pass(acquire, sequence);
        row.pass(refusal, illegal_floor(client, reference).await?);
        let players = seen_players(client);
        let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
            rune_corridor(world, at)
                .is_some_and(|cells| !cells.iter().any(|cell| players.contains(cell)))
        })
        .ok_or("C16a no reachable non-PZ barrier traversal site")?;
        walk(client, world, &path).await?;
        let from = tile(client.world_spatial().actor_position)?;
        let cells = rune_corridor(world, from).ok_or("C16a barrier approach unavailable")?;
        let target = actor_position(cells[1], basis);
        let direction = [
            StepDirection::North,
            StepDirection::East,
            StepDirection::South,
            StepDirection::West,
        ]
        .into_iter()
        .find(|&direction| destination(world, from, direction) == Some(cells[1]))
        .ok_or("C16a barrier target is not adjacent")?;
        // First prove the target is traversable without the wall, and return.
        walk(client, world, &[direction]).await?;
        let back =
            route(world, cells[1], |at| at == from).ok_or("C16a approach return unavailable")?;
        walk(client, world, &back).await?;
        let vitals = client
            .actor_vitals()
            .copied()
            .ok_or("C16a caster vitals absent")?;
        // Leaving the protection zone pauses aggression for a moment.
        client
            .service_liveness(Duration::from_micros(crate::spell::STAIRHOP_MICROS))
            .await?;
        // The target was free a moment ago, so a barrier frame after this point is this cast's
        // own, also when it arrives before the USE result.
        let before = client.last_server_sequence();
        let started = tokio::time::Instant::now();
        let (sequence, remaining) = cast_rune(client, spell, reference, None, Some(target)).await?;
        evidence(&format!(
            "C16a rune cast: definition={id} from={from:?} target={target:?} before={before} result={sequence} took_ms={}",
            started.elapsed().as_millis()
        ));
        let (placed, definition) = barrier_frame(
            client,
            target,
            &references,
            true,
            before,
            tokio::time::Instant::now() + Duration::from_secs(5),
        )
        .await?;
        row.pass(map, placed);
        row.pass(
            cast,
            paid_rune(client, reference, remaining, vitals, spell).await?,
        );
        if definition == Some(references[1]) {
            return Err(format!("C16a rune {id} produced Optional-PvP safe item {}; current world permits traversal/collapse, so this row's blocked-traversal requirement cannot be asserted without changing world policy; source:crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/native_world_item_cast.rs:812", ids[1]).into());
        }
        let blocked = client.step_retrying(direction).await?;
        if blocked.disposition != StepDisposition::Blocked
            || client.world_spatial().actor_position != actor_position(from, basis)
        {
            return Err(format!(
                "C16a rune {id} normal barrier did not block traversal: {blocked:?}"
            )
            .into());
        }
        row.pass(block, blocked.result_server_sequence);
        let (expired, _) = barrier_frame(
            client,
            target,
            &references,
            false,
            placed,
            started + Duration::from_millis(maximum) + Duration::from_secs(5),
        )
        .await?;
        if tokio::time::Instant::now() + Duration::from_millis(100)
            < started + Duration::from_millis(minimum)
        {
            return Err("C16a barrier disappeared before its minimum authored lifetime".into());
        }
        walk(client, world, &[direction]).await?;
        row.pass(expiry, expired);
        expected.push((reference, remaining));
    }
    row.pass(
        "fresh-admission-barrier-custody",
        rune_rejoin(client, clients, 0xb5, &expected).await?,
    );
    Ok(())
}

#[cfg(test)]
mod rune_tests {
    use super::*;
    #[test]
    fn paralyze_speed_trial_matches_the_selected_condition_lifetime_and_formula() -> TestResult {
        let book = native_spell_book()?;
        let spell = book.rune(3165).ok_or("selected Paralyze rune absent")?;
        assert_eq!(spell.mana, crate::spell::ManaCost::Fixed(1400));
        // Paralyze is compiled through the ordinary condition owner, unlike
        // the NativeProfile barrier callbacks. Its exact authored AST remains.
        let profile = spell
            .authored
            .as_ref()
            .ok_or("selected Paralyze profile absent")?;
        let effect = profile
            .dependencies
            .effects
            .first()
            .ok_or("Paralyze effect absent")?;
        assert_eq!(effect.duration_ms, Some(6000));
        assert_eq!(
            effect
                .condition
                .as_ref()
                .ok_or("Paralyze condition absent")?
                .kind,
            "paralyze"
        );
        let speed = profile
            .dependencies
            .formulas
            .first()
            .and_then(|formula| formula.speed.as_ref())
            .ok_or("Paralyze speed formula absent")?;
        assert_eq!(speed.minimum_multiplier.numerator, 0);
        assert_eq!(speed.maximum_multiplier.numerator, 0);
        assert_eq!(speed.minimum_offset, 40);
        assert_eq!(speed.maximum_offset, 40);
        Ok(())
    }
    #[test]
    fn barrier_lifetimes_and_item_pairs_come_from_selected_rune_profiles() -> TestResult {
        let book = native_spell_book()?;
        for (id, minimum, maximum, items) in [
            (3180, 16_000, 24_000, [2128, 10181]),
            (3156, 30_000, 60_000, [2130, 10182]),
        ] {
            assert_eq!(
                barrier_parameters(book.rune(id).ok_or("selected barrier rune absent")?)?,
                (minimum, maximum, items)
            );
        }
        assert!(barrier_parameters(book.rune(3165).ok_or("Paralyze absent")?).is_err());
        Ok(())
    }
    #[test]
    fn rune_rows_cannot_pass_with_only_acquisition_or_effect_receipts() {
        for (id, actions) in [("C16b", PARALYZE_ACTIONS), ("C16a", BARRIER_ACTIONS)] {
            let mut row = Row::new(id, actions);
            for (index, &action) in actions.iter().enumerate() {
                assert!(!row.complete());
                row.pass(action, index as u64 + 1);
            }
            assert!(row.complete());
        }
    }
}

// Continuation pass 2: independent complete combat rows, before fixture provisioning.
const AIM_ACTIONS: &[&str] = &[
    "player-spell-access",
    "facing-away-misses",
    "selected-target-hit",
    "facing-forward-hit",
    "missing-target-no-cost",
    "fresh-admission-costs",
    "fresh-admission-spell-access",
];
const CHALLENGE_ACTIONS: &[&str] = &[
    "player-challenge-access",
    "competing-player-attacked",
    "challenge-cast-and-cost",
    "cooldown-no-cost",
    "forced-caster-attacked",
    "challenge-holds",
    "expiry-normal-targeting",
    "fresh-admission-costs",
    "fresh-admission-spell-access",
];

async fn combat_row(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    id: &'static str,
    actions: &'static [&'static str],
    tag: u8,
    character: usize,
) {
    let mut row = Row::new(id, actions);
    let watch = row.0.watch();
    let result: TestResult = async {
        let _row = watch.enter();
        let mut client = if id == "C17d" {
            let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
            let metadata = served_walk(&bytes)?;
            challenge_caster(clients, world, &metadata.npcs, tag)
                .await
                .map_err(|error| verdict::not_started("fixture-prepared", &*error))?
        } else {
            admit_row(clients, tag, character).await?
        };
        let mut peer_cancelled = false;
        let mut completed = false;
        let deadline = format!("{id} 420s journey deadline; required actions unproven");
        let result = watch
            .bound(Duration::from_secs(420), deadline, async {
                let result = if id == "C18a" {
                    directional_aim(&mut row, &mut client, clients, world).await
                } else {
                    challenge(&mut row, &mut client, clients, world, &mut peer_cancelled).await
                };
                completed = true;
                result
            })
            .await;
        if !completed || peer_cancelled {
            return result;
        }
        // An empty bow cannot clear the way home.
        if let Err(error) = unequip_hands(&mut client).await {
            evidence(&format!("E2EF5_GAP {id} cleanup hands: {error}"));
        }
        let cleanup = rune_cleanup(&mut client, world).await;
        if let Err(error) = &cleanup {
            evidence(&format!("E2EF5_GAP {id} cleanup: {error}"));
        }
        result?;
        cleanup
    }
    .await;
    row.finish(result);
}

fn player_spell_index(
    book: &crate::spell::SpellBook,
    words: &str,
) -> TestResult<std::num::NonZeroU32> {
    let spell = book.spoken(words).ok_or("player spell words absent")?.spell;
    (1..=book.source_len())
        .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
        .find(|i| book.indexed(*i).is_some_and(|entry| entry.key == spell.key))
        .ok_or_else(|| format!("{words} has no served spell index").into())
}

async fn spell_ready(
    client: &mut DevClientSession,
    spell: &crate::spell::SpellDefinition,
) -> TestResult {
    let wait = spell
        .groups
        .iter()
        .map(|group| group.cooldown_micros)
        .max()
        .unwrap_or(0)
        .max(spell.cooldown_micros);
    let until = tokio::time::Instant::now() + Duration::from_micros(wait.saturating_add(200_000));
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
    Ok(())
}

// Only the reply and its validated ACTOR_VITALS delta can prove payment.
async fn player_spell(
    client: &mut DevClientSession,
    book: &crate::spell::SpellBook,
    words: &str,
    target: oteryn_protocol_oteryn::actor_spell::SpellTarget,
    aim: bool,
) -> TestResult<oteryn_dev_client::CastOutcome> {
    use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
    let spell = book.spoken(words).ok_or("player spell absent")?.spell;
    if spell.learning_required {
        return Err(format!("{words}: compiled spell requires player teacher acquisition; no teacher route implemented in this journey").into());
    }
    let observed_level = level(client).await?;
    let index = player_spell_index(book, words)?;
    // The typed outcome folds a busy refusal into Rejected, so the raw reply tells them apart.
    // Busy changed nothing: the same cast is sent again within the bound of
    // `command_unless_busy`. Any other refusal fails with its payload.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let (before, result, reply, answered) = loop {
        let before = client
            .actor_vitals()
            .copied()
            .ok_or("caster vitals absent")?;
        let sent = tokio::time::Instant::now();
        client.session_mut().capture_command_result();
        let result = client.cast_spell(index, target, aim).await?;
        let frame = client
            .session_mut()
            .take_command_result_capture()
            .ok_or("cast result frame was not retained")?;
        let (_, reply) =
            oteryn_dev_client::native_session::GatedCommandResult::decode_wire_frame(&frame)?;
        let busy = character_prep::is_busy_refusal(reply.status, &reply.payload);
        if !busy || tokio::time::Instant::now() >= deadline {
            break (before, result, reply, sent.elapsed());
        }
        evidence(&format!("PLAYER_SPELL busy words={words:?}, sent again"));
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    let crate::spell::ManaCost::Fixed(cost) = spell.mana else {
        return Err("combat journey requires the pinned fixed mana cost".into());
    };
    if result.status != CommandStatus::Accepted || result.disposition != SpellCastDisposition::Cast
    {
        return Err(format!("{words} native player cast refused: {:?} status={:?} payload={:?} answered_ms={}; observed_level={observed_level} required_level={} observed_mana={} required_mana={cost} required_vocations={:?} premium_required={}; the fixture grants level and vocation only; source:crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:927", result.disposition, reply.status, reply.payload, answered.as_millis(), spell.level, before.mana, spell.vocations, spell.premium).into());
    }
    if result.actor_vitals_delta.as_ref().is_none_or(|delta| {
        delta.server_sequence == 0
            || Some(delta.value.mana) != before.mana.checked_sub(cost)
            || Some(delta.value.soul) != before.soul.checked_sub(spell.soul)
    }) {
        return Err(format!(
            "{words}: cast reply lacks exact mana/soul payment frame: before={before:?} mana_cost={cost} soul_cost={} delta={:?}",
            spell.soul, result.actor_vitals_delta
        )
        .into());
    }
    Ok(result)
}

async fn combat_access(
    client: &mut DevClientSession,
    world: &BundleWorld,
    book: &crate::spell::SpellBook,
    words: &str,
) -> TestResult<u64> {
    let spell = book.spoken(words).ok_or("combat spell absent")?.spell;
    prepare_spell_access(client, spell).await?;
    non_pz(client, world).await?;
    spell_ready(client, spell).await?;
    Ok(player_spell(
        client,
        book,
        words,
        oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
        false,
    ).await?.result_server_sequence)
}

fn own_entity(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let entities = client.world_entities().ok_or("combat entities absent")?;
    entities
        .iter()
        .find(|entry| &entry.entity.identity == entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "own combat entity absent".into())
}

fn creature(
    client: &DevClientSession,
    entity: oteryn_dev_client::EntityRef,
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    client
        .world_entities()
        .and_then(|entities| entities.iter().find(|entry| entry.entity == entity))
        .copied()
        .ok_or_else(|| "tracked creature generation left visibility".into())
}

fn hp(entry: &oteryn_dev_client::WorldSpatialEntity) -> TestResult<u8> {
    match entry.detail {
        oteryn_dev_client::EntityDetail::Actor { health_percent, .. } => Ok(health_percent),
        _ => Err("tracked creature has no HP observation".into()),
    }
}

async fn rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    // The other monsters are killed below, which an empty bow cannot do.
    unequip_hands(client).await?;
    for _ in 0..8 {
        travel_to_spawn(client, world, &metadata.spawns, "oteryn:creature.rat").await?;
        let adjacent = adjacent_creatures(client)?;
        let target = *adjacent
            .first()
            .ok_or("rat spawn has no adjacent live monster")?;
        let Some(extra) = adjacent.get(1) else {
            hp(&target)?;
            return Ok(target);
        };
        // The journey compares hits on one isolated monster, so the others are killed first.
        if let Err(error) = select_monster(client, Some(extra.entity)).await
            && !dead_or_gone(client, extra.entity)
        {
            return Err(error);
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while !dead_or_gone(client, extra.entity) && tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(50)).await?;
        }
        select_monster(client, None).await?;
    }
    Err("combat journey requires one isolated adjacent monster, multiple stayed in range".into())
}

fn adjacent_creatures(
    client: &DevClientSession,
) -> TestResult<Vec<oteryn_dev_client::WorldSpatialEntity>> {
    let here = client.world_spatial().actor_position;
    Ok(client
        .world_entities()
        .ok_or("spawn entities absent")?
        .iter()
        .filter(|entry| {
            entry.kind == oteryn_dev_client::EntityKind::Creature
                && entry.position.floor == here.floor
                && entry
                    .position
                    .x
                    .abs_diff(here.x)
                    .max(entry.position.y.abs_diff(here.y))
                    <= 1
        })
        .copied()
        .collect())
}

fn attributed_damage(
    kind: &oteryn_protocol_oteryn::presentation::PresentationEventKind,
    source: oteryn_dev_client::EntityRef,
    victim: oteryn_dev_client::EntityRef,
) -> bool {
    use oteryn_protocol_oteryn::presentation::{PresentationEventKind, PresentationValueKind};
    matches!(kind, PresentationEventKind::ValueText { kind, target, attacker: Some(attacker), primary, .. }
        if *target == victim && *attacker == source && primary.value > 0
            && matches!(kind, PresentationValueKind::DamageDealt | PresentationValueKind::DamageReceived | PresentationValueKind::DamageOthers))
}

/// Scorch burns; its number is orange, a bare-hand blow's is red.
fn fire_damage(kind: &oteryn_protocol_oteryn::presentation::PresentationEventKind) -> bool {
    use oteryn_protocol_oteryn::presentation::{PresentationColor, PresentationEventKind};
    matches!(kind, PresentationEventKind::ValueText { primary, .. }
        if primary.color == PresentationColor::Orange)
}

fn damage_points(kind: &oteryn_protocol_oteryn::presentation::PresentationEventKind) -> u64 {
    use oteryn_protocol_oteryn::presentation::PresentationEventKind;
    match kind {
        PresentationEventKind::ValueText { primary, .. } => primary.value,
        _ => 0,
    }
}

fn damage_frames(
    client: &mut DevClientSession,
    source: oteryn_dev_client::EntityRef,
    victim: oteryn_dev_client::EntityRef,
) -> u64 {
    client
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::Presentation(delta)
                if delta
                    .value
                    .iter()
                    .any(|event| attributed_damage(&event.kind, source, victim)) =>
            {
                Some(delta.server_sequence)
            }
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// The monsters whose attributed damage to `victim` arrived since the last read, one entry per
/// frame. `shown` keeps every damage number on the victim, so a hit by a monster outside
/// `sources` is not mistaken for a swing that dealt nothing.
fn hits_by(
    client: &mut DevClientSession,
    sources: &[oteryn_dev_client::EntityRef],
    victim: oteryn_dev_client::EntityRef,
    started: tokio::time::Instant,
    shown: &mut Vec<String>,
) -> Vec<(oteryn_dev_client::EntityRef, u64)> {
    use oteryn_protocol_oteryn::presentation::PresentationEventKind;
    let mut hits = Vec::new();
    for event in client.take_events() {
        let SessionEvent::Presentation(delta) = event else {
            continue;
        };
        for event in &delta.value {
            if let PresentationEventKind::ValueText {
                target,
                attacker,
                primary,
                ..
            } = event.kind
                && target == victim
                && shown.len() < 16
            {
                shown.push(format!(
                    "{}ms value={} attacker={attacker:?}",
                    started.elapsed().as_millis(),
                    primary.value
                ));
            }
        }
        hits.extend(
            sources
                .iter()
                .filter(|source| {
                    delta
                        .value
                        .iter()
                        .any(|event| attributed_damage(&event.kind, **source, victim))
                })
                .map(|source| (*source, delta.server_sequence)),
        );
    }
    hits
}

/// The monsters one Challenge forced: the chosen one, and each other one that stood beside the
/// caster both before the cast and after its reply. The spell takes every monster around him.
fn challenged_monsters(
    client: &DevClientSession,
    chosen: oteryn_dev_client::EntityRef,
    before: &[oteryn_dev_client::WorldSpatialEntity],
) -> TestResult<Vec<oteryn_dev_client::EntityRef>> {
    let after = adjacent_creatures(client)?;
    let others = before
        .iter()
        .map(|entry| entry.entity)
        .filter(|entity| *entity != chosen && after.iter().any(|entry| entry.entity == *entity));
    Ok(std::iter::once(chosen).chain(others).collect())
}

async fn select_monster(
    client: &mut DevClientSession,
    target: Option<oteryn_dev_client::EntityRef>,
) -> TestResult {
    use oteryn_protocol_oteryn::attack::{
        AttackIntentDisposition, ChaseMode, FightMode, FightModes,
    };
    let modes = FightModes {
        fight_mode: FightMode::Defensive,
        chase: ChaseMode::Stand,
        secure: true,
    };
    let set = client.session_mut().set_fight_modes(&modes).await?;
    if set.disposition != AttackIntentDisposition::Ok {
        return Err(format!("ordinary attack modes refused: {set:?}").into());
    }
    let attack = client.session_mut().attack_target(target.as_ref()).await?;
    if attack.disposition != AttackIntentDisposition::Ok {
        return Err(format!("ordinary attack target refused: {attack:?}").into());
    }
    // The state is a pushed frame, not part of the reply: the server first reads the expert
    // modes from the store (outbound.rs Dispatch::Attack), and with a busy store it sends the
    // state only on a later combat tick. The exact target and modes stay required.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        client.service_liveness(Duration::from_millis(25)).await?;
        let state = client.session_mut().combat_state().copied();
        if state.is_some_and(|state| state.target == target && state.modes == modes) {
            return Ok(());
        }
        let gone = target.is_some_and(|target| dead_or_gone(client, target));
        if gone || tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "attack state frame did not retain the exact target and stand mode: \
                 expected_target={target:?} expected_modes={modes:?} observed={state:?} \
                 target_dead_or_gone={gone}"
            )
            .into());
        }
    }
}

// The ordinary target-move TURN command changes facing without introducing
// an extra movement/timing difference between the selected-target comparisons.
async fn orient(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: oteryn_dev_client::EntityRef,
    toward: bool,
) -> TestResult<ActorPosition> {
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(position) = orient_once(client, world, target, toward, until).await? {
            return Ok(position);
        }
        if tokio::time::Instant::now() >= until {
            return Err("monster moved while observing native TURN".into());
        }
    }
}

/// `None` when the target left the compared position before the turn was observed.
async fn orient_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: oteryn_dev_client::EntityRef,
    toward: bool,
    until: tokio::time::Instant,
) -> TestResult<Option<ActorPosition>> {
    use oteryn_protocol_oteryn::target_move as wire;
    // The target moves: take a fresh axial tile until it stands on an axis at range 1..3, the
    // whole length of Scorch's authored wave. A woken rat closes in and then stays adjacent, so
    // range 1 is where it stands still; its bare-hand exchange is told apart by the damage colour.
    let (here, target_at) = loop {
        let target_at = creature(client, target)?.position;
        let here = client.world_spatial().actor_position;
        let (dx, dy) = (target_at.x - here.x, target_at.y - here.y);
        if here.floor == target_at.floor
            && (1..=3).contains(&dx.abs().max(dy.abs()))
            && (dx == 0 || dy == 0)
        {
            break (here, target_at);
        }
        if tokio::time::Instant::now() >= until {
            return Err(format!(
                "directional comparison needs an isolated axial target at range 1..3: own={here:?} target={target_at:?}"
            )
            .into());
        }
        let victim = tile(target_at)?;
        let path = route(world, tile(here)?, |at| {
            let (x, y) = (at.x.abs_diff(victim.x), at.y.abs_diff(victim.y));
            at.floor == victim.floor && (1..=3).contains(&x.max(y)) && (x == 0 || y == 0)
        });
        // One step at a time: the next one starts from the target's new tile.
        if let Some(&direction) = path.as_deref().and_then(|path| path.first()) {
            client.step(direction).await?;
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    };
    let (dx, dy) = (target_at.x - here.x, target_at.y - here.y);
    let forward = if dx > 0 {
        StepDirection::East
    } else if dx < 0 {
        StepDirection::West
    } else if dy > 0 {
        StepDirection::South
    } else {
        StepDirection::North
    };
    let direction = if toward {
        forward
    } else {
        match forward {
            StepDirection::North => StepDirection::South,
            StepDirection::East => StepDirection::West,
            StepDirection::South => StepDirection::North,
            StepDirection::West => StepDirection::East,
            StepDirection::NorthEast => StepDirection::SouthWest,
            StepDirection::SouthEast => StepDirection::NorthWest,
            StepDirection::SouthWest => StepDirection::NorthEast,
            StepDirection::NorthWest => StepDirection::SouthEast,
        }
    };
    // TARGET-MOVE-1's oneof field 3 contains the strict STEP direction codec.
    let result = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_TARGET_MOVE_V1,
            wire::COMMAND_TYPE_TARGET_MOVE_INTENT,
            &[26, 2, 8, direction as u8],
        )
        .await?;
    if result.status != CommandStatus::Accepted
        || result.payload != [8, 1]
        || client.world_spatial().actor_position != here
    {
        return Err("native TURN refused or changed the directional comparison positions".into());
    }
    if creature(client, target)?.position != target_at {
        return Ok(None);
    }
    let own = own_entity(client)?;
    let until = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        if creature(client, own).is_ok_and(|entry| matches!(entry.detail,
            oteryn_dev_client::EntityDetail::Actor { direction: observed, .. } if observed == direction)) {
            break;
        }
        if tokio::time::Instant::now() >= until {
            return Err("native TURN has no own-actor facing frame".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
    Ok((creature(client, target)?.position == target_at).then_some(target_at))
}

async fn aim_observation(
    client: &mut DevClientSession,
    target: oteryn_dev_client::EntityRef,
    expected_position: ActorPosition,
    health: u8,
    expect_hit: bool,
    after_sequence: u64,
) -> TestResult<u64> {
    let own = own_entity(client)?;
    let started = tokio::time::Instant::now();
    let mut until = started + Duration::from_millis(700);
    let mut damage = 0;
    let mut points = 0_u64;
    // Bare hands swing at an adjacent target; that blow is not the spell.
    let mut fist = false;
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::Presentation(delta) if delta.server_sequence > after_sequence => {
                    for event in &delta.value {
                        if attributed_damage(&event.kind, own, target) {
                            if fire_damage(&event.kind) {
                                points += damage_points(&event.kind);
                                damage = damage.max(delta.server_sequence);
                            } else {
                                fist = true;
                            }
                        }
                    }
                }
                SessionEvent::WorldSpatialEntities(delta)
                    if delta.value.update.iter().any(|entry| {
                        entry.entity == target && entry.position != expected_position
                    }) =>
                {
                    return Err("monster moved in an intermediate comparison frame".into());
                }
                _ => {}
            }
        }
        if let Ok(entry) = creature(client, target) {
            if entry.position != expected_position {
                return Err("monster moved before the comparison outcome was observed".into());
            }
            if !expect_hit && damage > 0 {
                return Err("facing-away cast hit the monster".into());
            }
            // The HP frame can precede the blow's own frame, so the end of the window judges it.
            if !expect_hit && !fist && hp(&entry)? != health && tokio::time::Instant::now() >= until
            {
                return Err("facing-away comparison changed monster HP".into());
            }
            if expect_hit && damage > after_sequence && hp(&entry)? < health {
                return Ok(damage);
            }
        } else if expect_hit && damage > after_sequence {
            return Ok(damage); // Lethal hit: exact generation left after attributed damage.
        } else if damage > after_sequence {
            return Err("facing-away cast hit the monster".into());
        } else if fist {
            return Err("monster died of a bare-hand blow before the comparison ended".into());
        } else if tokio::time::Instant::now() >= until {
            // No spell hit arrived in the whole window: the target walked away, nothing compared.
            return Err("monster moved out of view before the comparison ended".into());
        }
        if expect_hit && damage > after_sequence {
            // The blow landed; a lethal one shows once the kill has committed.
            until = started + Duration::from_secs(5);
        }
        if tokio::time::Instant::now() >= until {
            if !expect_hit && damage == 0 {
                return Ok(client.last_server_sequence());
            }
            // A creature that died of the blow is shown at 100 % until its kill commits, unless
            // the server knows its body (composed_admission/world_map.rs:200): `points` tells it
            // from a hit that left it alive.
            return Err(format!(
                "directional cast has no attributed damage and HP/removal frames: fire={} points={points} fist={fist} health={health}->{:?} own={:?} target={expected_position:?}",
                damage > after_sequence,
                creature(client, target).and_then(|entry| hp(&entry)).ok(),
                client.world_spatial().actor_position,
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

/// Handles of the items worn in `slots`.
fn held_items(
    client: &DevClientSession,
    slots: &[oteryn_protocol_oteryn::item_view::EquipmentSlot],
) -> TestResult<Vec<oteryn_protocol_oteryn::item_view::ItemHandle>> {
    Ok(client
        .inventory()
        .ok_or("inventory absent while taking items off")?
        .equipment
        .iter()
        .filter(|entry| slots.contains(&entry.slot))
        .map(|entry| entry.item.handle)
        .collect())
}

/// A bow, which the rows below hold without arrows (`hold_bow`).
const BOW: u32 = 3350;

/// Grants the bow unless the character has one. It shows only after the next admission.
async fn seed_bow(client: &DevClientSession, id: &str) -> TestResult {
    let bow = provisioning::item_reference(&provisioning::item_index()?, BOW)?;
    let inventory = client.inventory().ok_or("inventory absent before the bow")?;
    if inventory
        .entries
        .iter()
        .chain(inventory.equipment.iter().map(|entry| &entry.item))
        .any(|item| item.item_definition_ref == bow)
    {
        return Ok(());
    }
    character_prep::declare_seeded(
        id,
        "bow-without-arrows",
        "a held attack must not kill the compared rat, and a rat's bites must not be blocked",
    );
    character_prep::grant_item(client, BOW, 1).await
}

/// Takes the seeded bow into the empty hands, without arrows. Two server rules make the rows
/// decidable: a launcher without ammunition makes no swing at a held target
/// (attack/ranged.rs, `ShotRefusal::NoAmmunition`), while bare hands of a level 100 deal at
/// least level / 5 = 20, a whole rat; and a bow does not defend, while bare hands block 2 to 4
/// points of a rat's bite (combat-rules/src/resolution/player_defence.rs, `hand_defence`).
async fn hold_bow(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{
        EquipmentSlot, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
    };
    let bow = provisioning::item_reference(&provisioning::item_index()?, BOW)?;
    let held = |client: &DevClientSession| {
        client.inventory().is_some_and(|inventory| {
            inventory.equipment.iter().any(|entry| {
                entry.slot == EquipmentSlot::RightHand && entry.item.item_definition_ref == bow
            })
        })
    };
    if held(client) {
        return Ok(());
    }
    unequip(
        client,
        &[
            EquipmentSlot::RightHand,
            EquipmentSlot::LeftHand,
            EquipmentSlot::Ammo,
        ],
    )
    .await?;
    let source = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == bow)
        })
        .map(|entry| entry.handle)
        .ok_or("seeded bow absent from the backpack")?;
    let (moved, payload, answered_ms) = character_prep::move_item_unless_busy(
        client,
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::Equipment(EquipmentSlot::RightHand),
        },
    )
    .await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!(
            "seeded bow could not be held: {moved:?} payload={payload:?} answered_ms={answered_ms}"
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !held(client) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "moved bow is not held: result={moved:?} equipment={:?}",
                client.inventory().map(|inventory| &inventory.equipment)
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
    Ok(())
}

/// Moves the worn items of the starter kit into the main backpack. The move result can arrive
/// before the inventory delta, and a move can give the other hand item a new handle. So each
/// move waits until fewer items are held and then reads the handles again.
async fn unequip_hands(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    unequip(client, &[EquipmentSlot::RightHand, EquipmentSlot::LeftHand]).await
}

pub(super) async fn unequip(
    client: &mut DevClientSession,
    slots: &[oteryn_protocol_oteryn::item_view::EquipmentSlot],
) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome};
    loop {
        let held = held_items(client, slots)?;
        let Some(&source) = held.first() else {
            return Ok(());
        };
        // A refusal fails with its payload and the time it took; the server logs neither a save
        // that is behind (routing/item_move.rs:258, after 600 ms) nor a refusal of the equipment
        // owner (equipment_move.rs:751).
        let (moved, payload, answered_ms) = character_prep::move_item_unless_busy(
            client,
            &ItemMoveIntent {
                source,
                destination: ItemMoveDestination::MainBackpack,
            },
        )
        .await?;
        if moved.outcome != ItemMoveOutcome::Moved {
            return Err(format!(
                "worn item could not be put into the backpack: {moved:?} payload={payload:?} answered_ms={answered_ms}"
            )
            .into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while held_items(client, slots)?.len() >= held.len() {
            if tokio::time::Instant::now() >= deadline {
                // The server answered Moved, so only its inventory frame is missing.
                return Err(format!(
                    "moved item is still worn: {source:?}; result={moved:?} held-before={held:?} held-now={:?} last_sequence={}",
                    held_items(client, slots)?,
                    client.last_server_sequence()
                )
                .into());
            }
            client.service_liveness(Duration::from_millis(20)).await?;
        }
    }
}

#[derive(Clone, Copy)]
struct AimCast {
    toward: bool,
    selected: bool,
    aim: (oteryn_protocol_oteryn::actor_spell::SpellTarget, bool),
    expect_hit: bool,
}

fn dead_or_gone(client: &DevClientSession, target: oteryn_dev_client::EntityRef) -> bool {
    creature(client, target).map_or(true, |entry| hp(&entry).is_ok_and(|health| health == 0))
}

/// One directional cast against a target that stands still. A target that walked away while the
/// cast was watched compares nothing, so the same cast is made again; a hit or a miss that
/// contradicts the expectation is never repeated.
async fn aim_comparison(
    client: &mut DevClientSession,
    world: &BundleWorld,
    book: &crate::spell::SpellBook,
    words: &str,
    target: &mut oteryn_dev_client::EntityRef,
    cast: AimCast,
) -> TestResult<u64> {
    let spell = book.spoken(words).ok_or("compared spell absent")?.spell;
    let mut moves = 0;
    loop {
        // The attack is held only from just before the cast to the end of its observation, with
        // a bow without arrows, so that only the spell can harm the monster.
        select_monster(client, None).await?;
        spell_ready(client, spell).await?;
        // A killed target is replaced through the same real spawn/player route.
        if dead_or_gone(client, *target) {
            *target = rat(client, world).await?.entity;
        }
        if cast.selected {
            hold_bow(client).await?;
        }
        let position = orient(client, world, *target, cast.toward).await?;
        if cast.selected
            && let Err(error) = select_monster(client, Some(*target)).await
        {
            // The held attack can kill the target between two casts, just before the client
            // sees it leave. Only then is the comparison made again, on the next target. A busy
            // durable holder delays the view, so the lag is printed, not judged by this row.
            let refused = tokio::time::Instant::now();
            while !dead_or_gone(client, *target) && refused.elapsed() < Duration::from_secs(20) {
                client.service_liveness(Duration::from_millis(50)).await?;
            }
            let lag_ms = refused.elapsed().as_millis();
            if moves < 5 && dead_or_gone(client, *target) {
                moves += 1;
                evidence(&format!(
                    "C18a comparison repeated: target died attempt={moves} view_lag_ms={lag_ms}"
                ));
                continue;
            }
            return Err(error);
        }
        let health = hp(&creature(client, *target)?)?;
        client.take_events();
        let before = client.last_server_sequence();
        player_spell(client, book, words, cast.aim.0, cast.aim.1).await?;
        match aim_observation(client, *target, position, health, cast.expect_hit, before).await {
            Err(error)
                if moves < 5
                    && ["monster moved", "monster died of a bare-hand blow"]
                        .iter()
                        .any(|start| error.to_string().starts_with(start)) =>
            {
                moves += 1;
                evidence(&format!(
                    "C18a comparison repeated: {error} attempt={moves}"
                ));
            }
            result => return result,
        }
    }
}

/// Out of sight of a monster: farther than any creature wakes or perceives a player.
const OUT_OF_SIGHT: u16 = 12;

/// The way to the nearest tile of the same floor whose distance from `target` fits, around the
/// tiles in `occupied`.
fn stand_off(
    world: &BundleWorld,
    from: TilePos,
    target: TilePos,
    distance: std::ops::RangeInclusive<u16>,
    occupied: &[TilePos],
) -> Option<Vec<town_actions::TownAction>> {
    town_action_route_avoiding(
        world,
        from,
        |at| {
            at.floor == target.floor
                && distance.contains(&town_actions::apart_from(at, target))
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        },
        false,
        |at| !occupied.contains(&at),
    )
}

/// Walks out of the sight of a monster around every creature. The ordinary walk fights a creature
/// that stays in the way, and here that would kill the challenged monster the row still needs.
async fn leave_sight(
    client: &mut DevClientSession,
    world: &BundleWorld,
    monster: TilePos,
    challenged: &[oteryn_dev_client::EntityRef],
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    let mut cleared = false;
    loop {
        let from = tile(client.world_spatial().actor_position)?;
        let occupied: Vec<_> = visible_blocking_tiles(client).into_iter().collect();
        let late = tokio::time::Instant::now() >= deadline;
        let way = stand_off(world, from, monster, OUT_OF_SIGHT..=u16::MAX, &occupied);
        match way.as_deref() {
            Some([]) => return Ok(()),
            // Bystanders shut the caster in; only the challenged monsters belong to the check.
            None if !cleared => {
                cleared = true;
                creature_sweep::clear_other_creatures(client, challenged).await?;
            }
            _ if late => {
                return Err(format!(
                    "C17d did not leave the monster's sight on its floor after expiry: from={from:?} occupied={occupied:?}"
                )
                .into());
            }
            Some([town_actions::TownAction::Step(direction), ..]) => {
                let step = client.step_retrying(*direction).await?;
                if step.disposition == StepDisposition::Moved {
                    continue;
                }
            }
            Some([action, ..]) => {
                walk_town_actions(client, world, std::slice::from_ref(action)).await?;
                continue;
            }
            None => {}
        }
        client.service_liveness(Duration::from_millis(300)).await?;
    }
}

/// The quiet ground of the combat rows: the open place with the fewest authored creatures in
/// view. The nearest rats live in a crowded passage, where another one always joins the pair.
fn quiet_ground(world: &BundleWorld, id: &str) -> TestResult<TilePos> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let spawns = crate::qualification::client_world::served_walk(&bytes)?.spawns;
    character_prep::declare_seeded(
        id,
        "placement",
        "the nearest rats live in a crowded passage; the row compares hits of one monster",
    );
    town_actions::quiet_meeting_place(world, &spawns, "oteryn:creature.rat")
        .ok_or_else(|| format!("{id} fixture: no open place beside an authored spawn").into())
}

/// Checks that a placed player entered beside `at`: a creature there moves the entry a little.
fn entered_beside(client: &DevClientSession, id: &str, at: TilePos) -> TestResult {
    let entered = tile(client.world_spatial().actor_position)?;
    if entered.floor != at.floor || town_actions::apart_from(entered, at) > 2 {
        return Err(format!("{id} fixture: entered at {entered:?} instead of {at:?}").into());
    }
    evidence(&format!("E2EF5_OBSERVATION {id} placed={entered:?}"));
    Ok(())
}

/// Logs the player out in the town and admits it again at `at`.
async fn start_at(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    id: &str,
    (tag, character): (u8, usize),
    at: TilePos,
) -> TestResult {
    let basis = spatial_basis::current(client)?;
    player_logout(client).await?;
    reset_fixture_position(clients, character, actor_position(at, basis)).await?;
    *client = admit_row(clients, tag, character).await?;
    entered_beside(client, id, at)
}

async fn directional_aim(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
    let book = native_spell_book()?;
    let words = "exevo infir flam hur";
    let spell = book
        .spoken(words)
        .ok_or("Scorch absent from served book")?
        .spell;
    let ground = quiet_ground(world, "C18a")?;
    seed_bow(client, "C18a").await?;
    start_at(client, clients, "C18a", (0xe8, 1), ground).await?;
    row.pass(
        "player-spell-access",
        combat_access(client, world, book, words).await?,
    );
    // `rat` empties the hands, and `aim_comparison` holds the empty bow: a held attack target
    // must not introduce automatic ranged/melee damage into the spell-only observation interval.
    let mut target = rat(client, world).await?.entity;
    select_monster(client, None).await?;
    let missed = aim_comparison(
        client,
        world,
        book,
        words,
        &mut target,
        AimCast {
            toward: false,
            selected: true,
            aim: (SpellTarget::None, false),
            expect_hit: false,
        },
    )
    .await?;
    row.pass("facing-away-misses", missed);
    // Select the same target again and keep the wrong facing, changing the cast's
    // explicit target/aim. ACTOR_COMBAT_STATE proves the exact selection.
    let hit = aim_comparison(
        client,
        world,
        book,
        words,
        &mut target,
        AimCast {
            toward: false,
            selected: true,
            aim: (SpellTarget::AttackTarget, true),
            expect_hit: true,
        },
    )
    .await;
    let stop = select_monster(client, None).await;
    row.pass("selected-target-hit", hit?);
    stop?;
    let hit = aim_comparison(
        client,
        world,
        book,
        words,
        &mut target,
        AimCast {
            toward: true,
            selected: false,
            aim: (SpellTarget::None, false),
            expect_hit: true,
        },
    )
    .await?;
    row.pass("facing-forward-hit", hit);
    spell_ready(client, spell).await?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("aim refusal vitals absent")?;
    // A busy server rejects the cast without a reason; nothing was settled, so ask again.
    let until = tokio::time::Instant::now() + Duration::from_secs(15);
    let refusal = loop {
        let refusal = client
            .cast_spell(
                player_spell_index(book, words)?,
                SpellTarget::AttackTarget,
                true,
            )
            .await?;
        let busy = refusal.status == CommandStatus::Rejected && refusal.refusal_detail.is_none();
        if !busy || tokio::time::Instant::now() >= until {
            break refusal;
        }
        client.service_liveness(Duration::from_millis(500)).await?;
    };
    if refusal.status != CommandStatus::Accepted
        || refusal.disposition != SpellCastDisposition::TargetRequired
        || refusal.actor_vitals_delta.is_some()
        || client
            .actor_vitals()
            .is_none_or(|v| v.mana != before.mana || v.soul != before.soul)
    {
        return Err(format!(
            "C18a no-target refusal was not resource-free TargetRequired: {refusal:?}"
        )
        .into());
    }
    row.pass("missing-target-no-cost", refusal.result_server_sequence);
    combat_rejoin(row, client, clients, world, 0xc1).await
}

async fn combat_rejoin(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    tag: u8,
) -> TestResult {
    select_monster(client, None).await?;
    // An empty bow cannot clear the way home.
    unequip_hands(client).await?;
    let from = tile(client.world_spatial().actor_position)?;
    if let Some(back) = route(world, from, |at| at == TOWN) {
        walk(client, world, &back).await?;
    } else {
        // Only a ladder leaves the rat sewer.
        let back = rat_followup_route(world, from, |at| at == TOWN)
            .ok_or("combat row cannot return to TOWN for fresh admission")?;
        walk_town_actions(client, world, &back).await?;
    }
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("combat logout vitals absent")?;
    let previous = client.join_snapshot().game_session_id;
    player_logout(client).await?;
    *client = admit_row(clients, tag, usize::from(row.0.id != "C17d")).await?;
    if client.join_snapshot().game_session_id == previous
        || tile(client.world_spatial().actor_position)? != TOWN
        || client
            .actor_vitals()
            .is_none_or(|v| v.mana != before.mana || v.soul != before.soul)
    {
        return Err(
            "combat fresh admission did not retain paid mana/soul and TOWN under a new session"
                .into(),
        );
    }
    row.pass("fresh-admission-costs", served_sequence(client).await?);
    // In particular, any first vocation obtained from Oressa must survive.
    // Recast directly; reacquiring it here would hide a persistence defect.
    let book = native_spell_book()?;
    let words = if row.0.id == "C17d" {
        "exeta res"
    } else {
        "exevo infir flam hur"
    };
    let spell = book
        .spoken(words)
        .ok_or("fresh-admission spell absent")?
        .spell;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
    })
    .ok_or("fresh admission cannot walk to a non-PZ cast tile")?;
    walk(client, world, &path).await?;
    spell_ready(client, spell).await?;
    let cast = player_spell(
        client,
        book,
        words,
        oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
        false,
    )
    .await?;
    row.pass("fresh-admission-spell-access", cast.result_server_sequence);
    Ok(())
}

/// Whose hit `monster_hit_by` waits for.
#[derive(Clone, Copy, Debug)]
enum Attacker<'a> {
    /// Any of these monsters, each named by its exact identity and generation.
    OneOf(&'a [oteryn_dev_client::EntityRef]),
    /// Any monster on a tile beside the observing player, in reach of his Challenge.
    BesideObserver,
    /// Any monster on a tile beside the victim.
    BesideVictim,
}

/// Waits for one attributed hit on `victim` with its health frame: the monster and the sequence.
async fn monster_hit_by(
    victim: &mut DevClientSession,
    observer: &mut DevClientSession,
    wanted: Attacker<'_>,
    seconds: u64,
) -> TestResult<(oteryn_dev_client::EntityRef, u64)> {
    use oteryn_protocol_oteryn::presentation::PresentationEventKind;
    let own = own_entity(victim)?;
    let health = victim
        .actor_vitals()
        .ok_or("monster victim vitals absent")?
        .health;
    victim.take_events();
    let until = tokio::time::Instant::now() + Duration::from_secs(seconds);
    let mut hit = None;
    let mut effects = std::collections::BTreeMap::<u32, usize>::new();
    let started = tokio::time::Instant::now();
    let mut shown = Vec::new();
    let mut vitals = Vec::new();
    loop {
        victim.service_liveness(Duration::from_millis(20)).await?;
        observer.service_liveness(Duration::from_millis(20)).await?;
        let here = victim.world_spatial().actor_position;
        for event in victim.take_events() {
            if let SessionEvent::ActorVitals(delta) = &event {
                vitals.push((started.elapsed().as_millis(), delta.value.health));
            }
            let SessionEvent::Presentation(delta) = event else {
                continue;
            };
            for event in &delta.value {
                if shown.len() < 12 {
                    shown.push((started.elapsed().as_millis(), event.kind));
                }
                let attacker = match (wanted, event.kind) {
                    (
                        Attacker::OneOf(monsters),
                        PresentationEventKind::ValueText {
                            attacker: Some(attacker),
                            ..
                        },
                    ) => monsters.iter().copied().find(|entity| *entity == attacker),
                    (
                        Attacker::BesideObserver,
                        PresentationEventKind::ValueText {
                            attacker: Some(attacker),
                            ..
                        },
                    ) => adjacent_creatures(observer)?
                        .iter()
                        .map(|entry| entry.entity)
                        .find(|entity| *entity == attacker),
                    (
                        Attacker::BesideVictim,
                        PresentationEventKind::ValueText {
                            attacker: Some(attacker),
                            ..
                        },
                    ) => adjacent_creatures(victim)?
                        .iter()
                        .map(|entry| entry.entity)
                        .find(|entity| *entity == attacker),
                    _ => None,
                };
                if let Some(attacker) = attacker
                    && attributed_damage(&event.kind, attacker, own)
                {
                    hit = Some((attacker, delta.server_sequence));
                }
                if let PresentationEventKind::MagicEffect { position, effect_id, .. } = event.kind
                    && position == here
                {
                    *effects.entry(effect_id).or_default() += 1;
                }
            }
        }
        if let Some(hit) = hit
            && victim.actor_vitals().is_some_and(|v| v.health < health)
        {
            return Ok(hit);
        }
        if tokio::time::Instant::now() >= until {
            // A swing that worn armor absorbs shows an effect on the victim's tile. One that the
            // victim's defence absorbs, or that login protection stops, shows nothing at all
            // (monster_ai_cycle.rs, `armor_blocked`), so it looks like a monster that never swung.
            return Err(format!(
                "no exact monster->victim damage presentation plus health frame within deadline: damage_frame={hit:?} wanted={wanted:?} victim_effects={effects:?} (a swing absorbed by the victim's defence shows nothing) victim_hands={:?} victim_at={:?} beside_victim={:?} health={health}->{:?} vitals_ms={vitals:?} shown_ms={shown:?}",
                victim.inventory().map(|inventory| {
                    inventory
                        .equipment
                        .iter()
                        .map(|entry| (entry.slot, entry.item.item_definition_ref))
                        .collect::<Vec<_>>()
                }),
                victim.world_spatial().actor_position,
                adjacent_creatures(victim)?
                    .iter()
                    .map(|entry| (entry.entity, entry.position))
                    .collect::<Vec<_>>(),
                victim.actor_vitals().map(|vitals| vitals.health),
            )
            .into());
        }
    }
}

async fn challenge(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    peer_cancelled: &mut bool,
) -> TestResult {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    const BLOCKING: [EquipmentSlot; 6] = [
        EquipmentSlot::RightHand,
        EquipmentSlot::LeftHand,
        EquipmentSlot::Head,
        EquipmentSlot::Armor,
        EquipmentSlot::Legs,
        EquipmentSlot::Feet,
    ];
    let basis = spatial_basis::current(client)?;
    use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
    let book = native_spell_book()?;
    let words = "exeta res";
    let spell = book
        .spoken(words)
        .ok_or("Challenge absent from served book")?
        .spell;
    let vocation = current_vocation(client).await?;
    if !spell.vocations.contains(&vocation) {
        return Err(format!(
            "Challenge requires an admitted Elite Knight vocation {:?}; character_index=0 served={vocation:?}; source:tools/qualification/node_boot/stage_scenarios.sh",
            spell.vocations
        ).into());
    }
    // The competing player starts beside the quiet spawn. The caster starts out of its sight, so
    // the rat there meets the competing player first.
    let ground = quiet_ground(world, "C17d")?;
    let mut apart = ground;
    for action in stand_off(world, ground, ground, OUT_OF_SIGHT..=u16::MAX, &[])
        .ok_or("C17d fixture: no place out of sight of the quiet spawn")?
    {
        apart = match action {
            town_actions::TownAction::Step(direction)
            | town_actions::TownAction::OpenDoor {
                step: direction, ..
            } => {
                let (dx, dy) = direction.delta();
                destination(world, apart, direction)
                    .or_else(|| town_actions::offset(apart, dx as i16, dy as i16))
                    .ok_or("C17d fixture: the way out of sight breaks off")?
            }
            town_actions::TownAction::ChangeFloor { landing, .. } => landing,
        };
    }
    seed_bow(client, "C17d").await?;
    start_at(client, clients, "C17d", (0xec, 0), apart).await?;
    row.pass(
        "player-challenge-access",
        combat_access(client, world, book, words).await?,
    );
    let duration = challenge_duration(spell)?;
    // The competing player gets its bow where it stands now; its next admission shows the item.
    with_idle_observer(client, async {
        let mut stocked = admit_row(clients, 0xc5, 1).await?;
        seed_bow(&stocked, "C17d").await?;
        player_logout(&mut stocked).await
    })
    .await?;
    with_idle_observer(
        client,
        reset_fixture_position(clients, 1, actor_position(ground, basis)),
    )
    .await?;
    let mut peer = with_idle_observer(client, admit_row(clients, 0xc5, 1)).await?;
    // Monsters cannot hurt a freshly admitted player for this long, whatever it does.
    let vulnerable = tokio::time::Instant::now()
        + Duration::from_micros(
            oteryn_gameplay_entities::carrier::runtime_actor_reentry::FRESH_LOGIN_PROTECTION_MICROS,
        );
    entered_beside(&peer, "C17d", ground)?;
    let result = tokio::time::timeout(Duration::from_secs(230), async {
        // A shield, a weapon, armor or bare hands block most swings of a rat, and a blocked swing
        // shows no damage. The row needs hits that land, so whoever is to be hit holds the bow.
        with_idle_observer(&mut peer, unequip(client, &BLOCKING)).await?;
        with_idle_observer(client, unequip(&mut peer, &BLOCKING)).await?;
        with_idle_observer(client, rat(&mut peer, world)).await?;
        with_idle_observer(client, hold_bow(&mut peer)).await?;
        while tokio::time::Instant::now() < vulnerable {
            peer.service_liveness(Duration::from_millis(25)).await?;
            peer.take_events();
            client.service_liveness(Duration::from_millis(25)).await?;
            client.take_events();
        }
        // Another monster can reach the peer before the rat found there does: the one that really
        // hits is the one the caster walks to.
        // A rat can also walk away while the protection lasts; the peer then looks for it again.
        let mut searches = 0;
        let (mut monster, attacked) = loop {
            match monster_hit_by(&mut peer, client, Attacker::BesideVictim, 15).await {
                Ok(hit) => break hit,
                Err(error) if searches < 3 && adjacent_creatures(&peer)?.is_empty() => {
                    searches += 1;
                    evidence(&format!("E2EF5_HUNT C17d rat left the peer: {error}"));
                    with_idle_observer(client, rat(&mut peer, world)).await?;
                    with_idle_observer(client, hold_bow(&mut peer)).await?;
                }
                Err(error) => return Err(error),
            }
        };
        row.pass("competing-player-attacked", attacked);
        let mut attempts = 0;
        loop {
            let target_at = creature(&peer, monster)?.position;
            let victim_at = peer.world_spatial().actor_position;
            // The peer followed the rat below the town, so the caster can need the same ladder.
            let from = tile(client.world_spatial().actor_position)?;
            let path = town_action_route_avoiding(world, from, |at| {
                let at = actor_position(at, basis);
                at.floor == target_at.floor
                    && at.x.abs_diff(target_at.x).max(at.y.abs_diff(target_at.y)) == 1
                    && world
                        .base()
                        .tile(
                            u16::try_from(at.x).unwrap_or(0),
                            u16::try_from(at.y).unwrap_or(0),
                            -i8::try_from(at.floor).unwrap_or(0),
                        )
                        .is_some_and(|tile| !tile.protection_zone())
            }, true, |at| {
                let at = actor_position(at, basis);
                at != victim_at && at != target_at
            })
            .ok_or_else(|| format!(
                "C17d no player route to Challenge range from={from:?} rat={target_at:?} victim={victim_at:?}"
            ))?;
            with_idle_observer(&mut peer, walk_town_actions(client, world, &path)).await?;
            with_idle_observer(&mut peer, spell_ready(client, spell)).await?;
            // Clearing the caster's way can kill the chosen rat; another one takes its place.
            if !dead_or_gone(&peer, monster) || attempts == 3 {
                break;
            }
            attempts += 1;
            monster = with_idle_observer(client, rat(&mut peer, world)).await?.entity;
            with_idle_observer(client, hold_bow(&mut peer)).await?;
        }
        with_idle_observer(&mut peer, hold_bow(client)).await?;
        // Prove B is still the victim immediately before the cast, with both
        // players present. No attack, fixture target or AI clock override.
        // Another monster can have joined while the caster walked up, and the first one need not
        // be the one that hits: the one that does, beside the caster, is the one to challenge.
        monster = monster_hit_by(&mut peer, client, Attacker::BesideObserver, 10).await?.0;
        if creature(client, monster)?
            .position
            .x
            .abs_diff(client.world_spatial().actor_position.x)
            .max(
                creature(client, monster)?
                    .position
                    .y
                    .abs_diff(client.world_spatial().actor_position.y),
            )
            > 1
        {
            return Err("C17d monster moved out of the authored Challenge area".into());
        }
        client.take_events();
        peer.take_events();
        let beside = adjacent_creatures(client)?;
        let started = tokio::time::Instant::now();
        let cast = with_observer_liveness(
            &mut peer,
            player_spell(client, book, words, SpellTarget::None, false),
        )
        .await?;
        let mut challenged = challenged_monsters(client, monster, &beside)?;
        // A free monster may have hit the competing player until this cast was accepted.
        peer.take_events();
        row.pass("challenge-cast-and-cost", cast.result_server_sequence);
        let before = client
            .actor_vitals()
            .copied()
            .ok_or("Challenge cooldown vitals absent")?;
        let retry = client
            .cast_spell(player_spell_index(book, words)?, SpellTarget::None, false)
            .await?;
        if retry.status != CommandStatus::Accepted
            || retry.disposition != SpellCastDisposition::CoolingDown
            || retry.actor_vitals_delta.is_some()
            || client
                .actor_vitals()
                // Regeneration may add some between the two reads; a cost would take it away.
                .is_none_or(|v| v.mana < before.mana || v.soul < before.soul)
        {
            return Err(
                format!("C17d immediate retry not resource-free CoolingDown: {retry:?}").into(),
            );
        }
        row.pass("cooldown-no-cost", retry.result_server_sequence);
        let peer_identity = own_entity(&peer)?;
        let own = own_entity(client)?;
        let mut until = started + duration;
        let mut casts = 1;
        let mut forced = false;
        // Repeated, attributed attacks while both players remain present prove the forced
        // interval; a successful cast alone proves none of this. A swing that deals nothing shows
        // no damage, so a caster without two hits in one interval casts again. The two hits always
        // belong to one cast and one monster, and a hit on the competing player by any challenged
        // monster in any interval still fails.
        loop {
            let mut hits = Vec::new();
            let (mut shown, mut peer_shown) = (Vec::new(), Vec::new());
            let interval = tokio::time::Instant::now();
            let mut hurt = false;
            let health = client.actor_vitals().ok_or("challenger vitals absent")?.health;
            while tokio::time::Instant::now() < until {
                client.service_liveness(Duration::from_millis(20)).await?;
                peer.service_liveness(Duration::from_millis(20)).await?;
                let stray = hits_by(&mut peer, &challenged, peer_identity, interval, &mut peer_shown);
                if !stray.is_empty() {
                    return Err(format!(
                        "C17d challenged monster hit the competing player during its forced interval: cast={casts} hits={stray:?} challenged={challenged:?} shown={peer_shown:?}"
                    )
                    .into());
                }
                hits.extend(hits_by(client, &challenged, own, interval, &mut shown));
                hurt |= client.actor_vitals().is_some_and(|v| v.health < health);
            }
            if let Some((_, first)) = hits.first()
                && hurt
                && !forced
            {
                forced = true;
                row.pass("forced-caster-attacked", *first);
            }
            let twice = hits.iter().rev().find(|(source, last)| {
                hits.iter().any(|(other, earlier)| other == source && earlier < last)
            });
            if hurt && let Some(&(source, last)) = twice {
                // The expiry below has to be shown by a monster that was seen to be held.
                monster = source;
                challenged.retain(|entity| {
                    let mut shots = hits.iter().filter(|(source, _)| source == entity);
                    let first = shots.next().map(|(_, sequence)| *sequence);
                    shots.any(|(_, sequence)| Some(*sequence) != first)
                });
                row.pass("challenge-holds", last);
                break;
            }
            evidence(&format!(
                "C17d forced interval cast={casts} watched={:?} hits={hits:?} hurt={hurt} challenged={challenged:?} shown={shown:?} caster={:?} monster={:?} peer={:?}",
                interval.elapsed(),
                client.world_spatial().actor_position,
                creature(client, monster).map(|entry| entry.position).ok(),
                peer.world_spatial().actor_position,
            ));
            if casts == 3 {
                return Err("C17d no second attributed attack during the forced interval".into());
            }
            casts += 1;
            with_idle_observer(&mut peer, spell_ready(client, spell)).await?;
            let beside = adjacent_creatures(client)?;
            until = tokio::time::Instant::now() + duration;
            with_observer_liveness(
                &mut peer,
                player_spell(client, book, words, SpellTarget::None, false),
            )
            .await?;
            challenged = challenged_monsters(client, monster, &beside)?;
            // A free monster may have hit either player until this cast was accepted.
            client.take_events();
            peer.take_events();
        }
        // After real-clock expiry a challenged monster must be free to keep B while A is an
        // eligible visible target. A rat never changes a target it can reach (its authored
        // change_target chance is 0), so A first leaves its sight and B becomes its target.
        // That alone would only prove target invalidation, so A comes back into its sight: a
        // Challenge that still ran would take A again at the next think, whenever A is eligible
        // (monster-ai ai_think/summon_plan.rs, `forced_target`). Only monsters of the last
        // Challenge count, and its time has passed for all of them.
        with_idle_observer(&mut peer, unequip_hands(client)).await?;
        let monster_tile = tile(creature(&peer, monster)?.position)?;
        with_idle_observer(&mut peer, leave_sight(client, world, monster_tile, &challenged)).await?;
        monster = monster_hit_by(&mut peer, client, Attacker::OneOf(&challenged), 30)
            .await?
            .0;
        let monster_tile = tile(creature(&peer, monster)?.position)?;
        let from = tile(client.world_spatial().actor_position)?;
        let peer_tile = tile(peer.world_spatial().actor_position)?;
        let back = stand_off(world, from, monster_tile, 3..=4, &[monster_tile, peer_tile])
            .ok_or("C17d no ordinary way back into the monster's sight after expiry")?;
        with_idle_observer(&mut peer, walk_town_actions(client, world, &back)).await?;
        // Two thinks of the monster with the caster in its sight before a hit counts.
        with_idle_observer(&mut peer, async {
            client.service_liveness(Duration::from_secs(2)).await?;
            TestResult::Ok(())
        })
        .await?;
        let (source, expiry) =
            monster_hit_by(&mut peer, client, Attacker::OneOf(&challenged), 30).await?;
        monster = source;
        let monster_at = creature(client, monster)?.position;
        let caster_at = client.world_spatial().actor_position;
        let cell = tile(caster_at)?;
        if world
            .base()
            .tile(cell.x, cell.y, cell.floor)
            .is_none_or(|tile| tile.protection_zone())
            || client.actor_vitals().is_none_or(|v| v.health == 0)
            || monster_at.floor != caster_at.floor
            || monster_at
                .x
                .abs_diff(caster_at.x)
                .max(monster_at.y.abs_diff(caster_at.y))
                > 5
        {
            return Err(
                "C17d competitor hit after caster became ineligible; cannot prove timer expiry"
                    .into(),
            );
        }
        row.pass("expiry-normal-targeting", expiry);
        // The way home is a narrow sewer passage, and a player who stands in it never leaves by
        // itself. Whoever is nearer to the town goes first.
        with_idle_observer(client, unequip_hands(&mut peer)).await?;
        let steps_home = |from: TilePos| {
            town_action_route(world, from, |at| at == TOWN, true).map(|path| path.len())
        };
        let peer_steps = steps_home(tile(peer.world_spatial().actor_position)?);
        let caster_steps = steps_home(cell);
        if let (Some(peer_steps), Some(caster_steps)) = (peer_steps, caster_steps)
            && peer_steps <= caster_steps
        {
            with_idle_observer(&mut peer, unequip_hands(client)).await?;
            return_together(&mut peer, client, world).await?;
        }
        with_idle_observer(&mut peer, combat_rejoin(row, client, clients, world, 0xc6)).await
    })
    .await
    .map_err(|_| {
        *peer_cancelled = true;
        "C17d 130s peer journey deadline; required actions unproven"
    })?;
    if let Err(error) = with_idle_observer(client, unequip_hands(&mut peer)).await {
        evidence(&format!("E2EF5_GAP C17d peer cleanup hands: {error}"));
    }
    let cleanup = with_idle_observer(client, rune_cleanup(&mut peer, world)).await;
    if let Err(error) = &cleanup {
        evidence(&format!("E2EF5_GAP C17d peer cleanup: {error}"));
    }
    result?;
    cleanup
}

fn challenge_duration(spell: &crate::spell::SpellDefinition) -> TestResult<Duration> {
    let crate::spell::Execution::NativeProfile(profile) = &spell.execution else {
        return Err("Challenge has no authored native behavior".into());
    };
    let recipe = &profile.spell()["execution"]["native_behavior"];
    if recipe["key"] != "monster_ai_override"
        || recipe["parameters"]["challenge_target"] != "caster"
    {
        return Err("Challenge recipe does not force the caster".into());
    }
    let millis = recipe["parameters"]["challenge_ms"]
        .as_u64()
        .filter(|ms| *ms > 0)
        .ok_or("Challenge has no positive authored lifetime")?;
    Ok(Duration::from_millis(millis))
}

#[cfg(test)]
mod continuation_two_tests {
    use super::*;

    #[test]
    fn combat_rows_require_every_nonzero_action_receipt() {
        for (id, actions) in [("C18a", AIM_ACTIONS), ("C17d", CHALLENGE_ACTIONS)] {
            let mut row = Row::new(id, actions);
            for action in &actions[..actions.len() - 1] {
                row.pass(action, 1);
            }
            assert!(!row.complete());
            row.pass(actions[actions.len() - 1], 2);
            assert!(row.complete());
            row.pass(actions[0], 3);
            assert!(!row.complete());
        }
    }

    #[test]
    fn damage_receipts_require_exact_source_victim_generation_and_damage_kind() -> TestResult {
        use oteryn_protocol_oteryn::presentation::{
            PresentationColor, PresentationEventKind, PresentationValue, PresentationValueKind,
        };
        let source = oteryn_dev_client::EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let victim = oteryn_dev_client::EntityRef {
            identity: [2; 16],
            generation: 2,
        };
        let event = |kind, attacker, target| PresentationEventKind::ValueText {
            kind,
            target,
            attacker,
            position: ActorPosition {
                x: 1,
                y: 2,
                floor: 7,
            },
            primary: PresentationValue {
                value: 3,
                color: PresentationColor::Red,
            },
            secondary: None,
            perfect_shot: false,
        };
        assert!(attributed_damage(
            &event(PresentationValueKind::DamageReceived, Some(source), victim),
            source,
            victim
        ));
        assert!(!attributed_damage(
            &event(PresentationValueKind::Healed, Some(source), victim),
            source,
            victim
        ));
        assert!(!attributed_damage(
            &event(PresentationValueKind::DamageReceived, None, victim),
            source,
            victim
        ));
        let stale = oteryn_dev_client::EntityRef {
            generation: 1,
            ..victim
        };
        assert!(!attributed_damage(
            &event(PresentationValueKind::DamageReceived, Some(source), stale),
            source,
            victim
        ));
        let entry = oteryn_dev_client::WorldSpatialEntity {
            motion: None,
            display_name: None,
            entity: victim,
            kind: oteryn_dev_client::EntityKind::Creature,
            position: ActorPosition {
                x: 1,
                y: 2,
                floor: 7,
            },
            detail: oteryn_dev_client::EntityDetail::Actor {
                direction: StepDirection::North,
                appearance_ref: 1,
                health_percent: 80,
            },
        };
        assert_eq!(hp(&entry)?, 80);
        let object = oteryn_dev_client::WorldSpatialEntity {
            detail: oteryn_dev_client::EntityDetail::Object {
                item_definition_ref: 1,
                quantity: 1,
                item_handle: None,
            },
            ..entry
        };
        assert!(hp(&object).is_err());
        Ok(())
    }

    #[test]
    fn combat_spells_resolve_real_selected_player_recipes() -> TestResult {
        let book = native_spell_book()?;
        for words in ["exevo infir flam hur", "exeta res"] {
            let spell = book.spoken(words).ok_or("combat spell absent")?.spell;
            assert_eq!(
                book.indexed(player_spell_index(book, words)?)
                    .map(|s| &s.key),
                Some(&spell.key)
            );
            assert!(!spell.learning_required);
            assert_eq!(
                spell.mana,
                crate::spell::ManaCost::Fixed(if words == "exeta res" { 40 } else { 8 })
            );
        }
        let scorch = book
            .spoken("exevo infir flam hur")
            .ok_or("Scorch absent")?
            .spell;
        assert_eq!(scorch.level, 1);
        assert!(
            scorch
                .authored
                .as_ref()
                .is_some_and(|p| p.header.targeting.needs_direction)
        );
        assert_eq!(
            challenge_duration(book.spoken("exeta res").ok_or("Challenge absent")?.spell)?,
            Duration::from_secs(6)
        );
        Ok(())
    }
}

// Continuation 3: ordinary companion acquisition, behavior and owner end paths.
const SUMMON_ACTIONS: &[&str] = &[
    "summon-payment-spawn",
    "summon-follow-attack",
    "invalid-name-no-cost",
    "summon-cap-no-cost",
    "summon-logout-removal",
    "familiar-payment-spawn",
    "familiar-cooldown-no-cost",
    "familiar-follow-attack",
    "familiar-logout-return",
    "familiar-retained-cooldown",
    "owner-death-removal",
    "death-fresh-admission",
];
const ACQUIRE_ACTIONS: &[&str] = &[
    "buy-convince",
    "carried-animate",
    "convince-floor-refusal",
    "animate-floor-refusal",
    "convince-payment-master",
    "owned-target-refusal",
    "convinced-follow-attack",
    "player-kill-corpse",
    "animate-payment-corpse-removal",
    "animated-follow-attack",
    "summon-cap-no-cost",
    "logout-removes-both",
    "relog-rune-custody",
    "reacquire-for-death",
    "owner-death-removal",
    "death-fresh-admission",
];

/// Admits a fixture that can walk to TOWN. A death in an earlier row, whose verdict is already
/// recorded, leaves the character at a temple without a town route.
async fn admit_in_town(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    tag: u8,
    character: usize,
) -> TestResult<DevClientSession> {
    let mut client = admit_row(clients, tag, character).await?;
    let from = tile(client.world_spatial().actor_position)?;
    if from == TOWN || route(world, from, |at| at == TOWN).is_some() {
        return Ok(client);
    }
    evidence(&format!(
        "E2EF5_RETURN_RESET index={character} from={from:?} cause=no-town-route"
    ));
    let basis = spatial_basis::current(&mut client)?;
    logout(&mut client).await?;
    drop(client);
    reset_fixture_position(clients, character, actor_position(TOWN, basis)).await?;
    admit_row(clients, tag ^ 0x20, character).await
}

async fn companion_rows(clients: &SeamClients<'_>, world: &BundleWorld) {
    character_prep::declare_seeded(
        "C16c",
        "carried-runes",
        "the Animate Dead runes are a fixture: no reachable vendor sells them; the player buys the rest and casts every rune",
    );
    for (id, actions, tag) in [
        ("C13", SUMMON_ACTIONS, 0xd0),
        ("C16c", ACQUIRE_ACTIONS, 0xd8),
    ] {
        let mut row = Row::new(id, actions);
        let watch = row.0.watch();
        let result: TestResult = async {
            let _row = watch.enter();
            if id == "C16c" {
                let mut seeded = admit_with_runes(clients, tag ^ 0x04, id).await?;
                player_logout(&mut seeded).await?;
            }
            let mut client = admit_in_town(clients, world, tag, 1).await?;
            let mut completed = false;
            let deadline =
                format!("{id}: 600s companion journey deadline; required actions unproven");
            let result = watch
                .bound(Duration::from_secs(600), deadline, async {
                    let result = if id == "C13" {
                        summons(&mut row, &mut client, clients, world).await
                    } else {
                        acquired_companions(&mut row, &mut client, clients, world).await
                    };
                    completed = true;
                    result
                })
                .await;
            if !completed {
                return result;
            }
            let cleanup = rune_cleanup(&mut client, world).await;
            if let Err(error) = &cleanup {
                evidence(&format!("E2EF5_GAP {id} cleanup: {error}"));
            }
            result?;
            cleanup
        }
        .await;
        row.finish(result);
    }
}

fn named(entry: &oteryn_dev_client::WorldSpatialEntity, name: &str) -> bool {
    entry.kind == oteryn_dev_client::EntityKind::Creature
        && entry.entity.generation != 0
        && entry
            .display_name
            .as_ref()
            .and_then(|n| n.as_str().ok())
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
}
fn census(client: &DevClientSession) -> TestResult<BTreeSet<oteryn_dev_client::EntityRef>> {
    Ok(client
        .world_entities()
        .ok_or("companion visibility absent")?
        .iter()
        .map(|entry| entry.entity)
        .collect())
}
/// Creatures that were not there before and stand where a refused summon would have put one. A
/// wandering creature comes in at the edge of the view, so it is not a summon.
fn summoned_beside(
    client: &DevClientSession,
    before: &BTreeSet<oteryn_dev_client::EntityRef>,
) -> TestResult<bool> {
    let own = client.world_spatial().actor_position;
    Ok(client
        .world_entities()
        .ok_or("companion visibility absent")?
        .others()
        .any(|entry| {
            let at = entry.position;
            entry.kind == oteryn_dev_client::EntityKind::Creature
                && !before.contains(&entry.entity)
                && at.floor == own.floor
                && at.x.abs_diff(own.x).max(at.y.abs_diff(own.y)) <= 3
        }))
}
fn companion_mana(
    input: &crate::content::native_gameplay::NativeGameplayInput,
    name: &str,
) -> TestResult<u32> {
    let document: serde_json::Value = serde_json::from_slice(&input.creature_profiles.bytes)?;
    // Use the current Game-owned creature, never a similarly named legacy reference.
    let details = document["records"]
        .as_array()
        .ok_or("creature records absent")?
        .iter()
        .find_map(|r| {
            let details = &r["profile"]["data"]["profile"]["details"];
            (r["profile"]["target"]["key"]
                .as_str()
                .is_some_and(|key| key.starts_with("oteryn:"))
                && details["display_name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .then_some(details)
        })
        .ok_or_else(|| format!("exact Game-owned {name} creature policy absent"))?;
    Ok(u32::try_from(
        details["summoning"]["mana_cost"]
            .as_u64()
            .ok_or("creature type mana cost absent")?,
    )?)
}
async fn companion_payment(
    client: &mut DevClientSession,
    before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    mana: u32,
    soul: u32,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::ActorVitals(delta) = event
                && before.mana.checked_sub(mana) == Some(delta.value.mana)
                && before.soul.checked_sub(soul) == Some(delta.value.soul)
            {
                return Ok(delta.server_sequence);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("companion payment frame absent: before_mana={} cost={mana} soul={soul} observed={:?}", before.mana, client.actor_vitals()).into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}
async fn companion_spawn(
    client: &mut DevClientSession,
    before: &BTreeSet<oteryn_dev_client::EntityRef>,
    name: &str,
    origin: ActorPosition,
) -> TestResult<(oteryn_dev_client::EntityRef, u64)> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let candidates: Vec<_> = client
            .world_entities()
            .ok_or("spawn visibility absent")?
            .iter()
            .filter(|entry| {
                !before.contains(&entry.entity)
                    && named(entry, name)
                    && entry.position.floor == origin.floor
                    && entry
                        .position
                        .x
                        .abs_diff(origin.x)
                        .max(entry.position.y.abs_diff(origin.y))
                        <= 1
            })
            .copied()
            .collect();
        if let [entry] = candidates.as_slice() {
            // The applied VIS snapshot/delta, including its name and exact incarnation,
            // is the evidence. An accepted command alone cannot identify a summon.
            return Ok((entry.entity, client.last_server_sequence()));
        }
        if !candidates.is_empty() || tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "{name}: expected exactly one newly observed creature, got {}",
                candidates.len()
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}
async fn non_pz(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = town_action_route(
        world,
        from,
        |at| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
        },
        true,
    )
    .ok_or_else(|| format!("companion: no player walk route outside PZ from {from:?}"))?;
    walk_town_actions(client, world, &path).await
}
async fn summon_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    book: &crate::spell::SpellBook,
    mana: u32,
    check_access: bool,
) -> TestResult<(oteryn_dev_client::EntityRef, u64)> {
    let words = "utevo res \"rat\"";
    let spell = book.spoken(words).ok_or("Summon Creature absent")?.spell;
    if check_access {
        prepare_spell_access(client, spell).await?;
    }
    non_pz(client, world).await?;
    spell_ready(client, spell).await?;
    let before = census(client)?;
    let vitals = client.actor_vitals().copied().ok_or("summon vitals absent")?;
    client.take_events();
    let reply = say(client, words).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != ChatDisposition::Ok {
        return Err(format!(
            "Summon Creature refused: {:?}; required_level={} observed_mana={} creature_type_mana={mana} vocations={:?}; source:crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/native_companion_item_cast.rs:108",
            reply.disposition, spell.level, vitals.mana, spell.vocations
        ).into());
    }
    let sequence = companion_payment(client, vitals, mana, spell.soul).await?;
    let (entity, _) = companion_spawn(client, &before, "Rat", client.world_spatial().actor_position).await?;
    Ok((entity, sequence))
}

async fn companion_speech_refusal(client: &mut DevClientSession, words: &str) -> TestResult<u64> {
    let before = census(client)?;
    let vitals = client
        .actor_vitals()
        .copied()
        .ok_or("refusal vitals absent")?;
    let reply = say(client, words).await?;
    if reply.status != CommandStatus::Rejected || reply.disposition != ChatDisposition::Rejected {
        return Err(format!("{words}: expected native cast refusal, got {reply:?}").into());
    }
    level(client).await?;
    if summoned_beside(client, &before)? || paid_vitals(client, vitals) {
        return Err("refused companion speech changed creature roster or resources".into());
    }
    Ok(reply.result_server_sequence)
}

/// Walk four tiles away, or three in a narrow place. The owner can neither push nor attack its own
/// companion out of a corridor, so no route leads through it, and a step it blocks plans anew.
async fn walk_away_from_companion(
    client: &mut DevClientSession,
    world: &BundleWorld,
    owned: oteryn_dev_client::EntityRef,
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    let mut last = None;
    // The server can refuse a tile on which this client sees nothing: another way comes first.
    let mut refused = BTreeSet::new();
    for _ in 0..6 {
        let from = tile(client.world_spatial().actor_position)?;
        let companion = tile(creature(client, owned)?.position)?;
        let standing = visible_blocking_tiles(client);
        let path = [4, 3].into_iter().find_map(|distance| {
            let away = |at: TilePos| {
                at.floor == here.floor
                    && at.x.abs_diff(here.x).max(at.y.abs_diff(here.y)) == distance
                    && world
                        .base()
                        .tile(at.x, at.y, at.floor)
                        .is_some_and(|tile| !tile.protection_zone())
            };
            route_avoiding(world, from, away, |at| {
                !standing.contains(&at) && !refused.contains(&at)
            })
            .or_else(|| route_avoiding(world, from, away, |at| !standing.contains(&at)))
            .or_else(|| route_avoiding(world, from, away, |at| at != companion))
        });
        if let Some(path) = path {
            if walk_rat_site(client, world, &path, &[]).await? {
                return Ok(());
            }
            let stopped = tile(client.world_spatial().actor_position)?;
            let mut at = from;
            for direction in path {
                let next = destination(world, at, direction).ok_or("companion route left the map")?;
                if at == stopped {
                    refused.insert(next);
                    break;
                }
                at = next;
            }
            last = Some(
                format!("companion follow route blocked at={stopped:?} refused={refused:?}").into(),
            );
        } else {
            last = Some("no ordinary companion follow route".into());
        }
        client.service_liveness(Duration::from_secs(1)).await?;
        client.take_events();
    }
    Err(last.unwrap_or_else(|| "no ordinary companion follow route".into()))
}

// Ownership is behavioral: this exact creature follows the owner's movement,
// then attacks the owner's exact selected enemy. No master bit is inferred
// from a name, placement or a successful cast command.
async fn companion_behavior(
    client: &mut DevClientSession,
    world: &BundleWorld,
    owned: oteryn_dev_client::EntityRef,
    excluded: &[oteryn_dev_client::EntityRef],
) -> TestResult<u64> {
    select_monster(client, None).await?;
    // The wild rats of the passage kill a companion of 20 hitpoints on the way; its enemy is
    // placed beside the owner later.
    creature_sweep::clear_other_creatures(client, excluded).await?;
    // The owner's own wand kills a rat in one hit, before the companion reaches it.
    full_row_p01::prepare_unarmed(client).await?;
    let start = creature(client, owned)?.position;
    client.take_events();
    walk_away_from_companion(client, world, owned).await?;
    let until = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut followed = false;
    loop {
        for event in client.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                followed |= delta
                    .value
                    .update
                    .iter()
                    .any(|entry| entry.entity == owned && entry.position != start);
            }
        }
        let owner = client.world_spatial().actor_position;
        let entry = creature(client, owned)?;
        // The walk itself may already have consumed the companion's step events.
        followed |= entry.position != start;
        if followed
            && entry.position.floor == owner.floor
            && entry
                .position
                .x
                .abs_diff(owner.x)
                .max(entry.position.y.abs_diff(owner.y))
                <= 2
        {
            break;
        }
        if tokio::time::Instant::now() >= until {
            return Err(format!(
                "exact companion did not follow real player movement: start={start:?} now={:?} owner={owner:?}",
                entry.position
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    // In a corridor the owner stands between the two, and its own fists kill the rat first.
    creature_sweep::clear_other_creatures(client, excluded).await?;
    open_ground(client, world, &[owned]).await?;
    // The creature can also lose its enemy to another fighter; the next one is attacked then.
    let mut lost = Vec::new();
    let mut avoided = excluded.to_vec();
    while lost.len() < COMPANION_ENEMIES {
        match companion_attack(client, world, owned, &avoided).await? {
            Ok(sequence) => return Ok(sequence),
            Err((victim, report)) => {
                evidence(&format!("E2EF5_HUNT companion-enemy-lost {report}"));
                avoided.push(victim);
                lost.push(report);
            }
        }
        creature(client, owned).map_err(|error| format!("companion: {error}; {lost:?}"))?;
    }
    Err(format!(
        "companion lacks exact attributed damage and target HP loss after owner selection: {lost:?}"
    )
    .into())
}

/// Enemies a companion is sent at before its attack counts as missing.
const COMPANION_ENEMIES: usize = 6;

/// Selects one enemy and waits for the companion's own damage on it. The inner error names an
/// enemy that left the view or survived unhurt.
async fn companion_attack(
    client: &mut DevClientSession,
    world: &BundleWorld,
    owned: oteryn_dev_client::EntityRef,
    excluded: &[oteryn_dev_client::EntityRef],
) -> TestResult<Result<u64, (oteryn_dev_client::EntityRef, String)>> {
    // A summon walks slower than its owner and does not take stairs, so the enemy is one it can
    // reach: a rat already in sight on this floor, and only without one a rat put beside the owner.
    // On the long way to the next live spawn other creatures kill a companion of 20 hitpoints.
    let victim = match rat_in_sight(client, world, excluded)? {
        Some(victim) => victim,
        None => {
            character_prep::declare_seeded(
                "E2EF5.companion",
                "one rat beside the owner",
                "a rat companion does not survive the way to the next rat spawn",
            );
            full_row_p05::spawn_beside(client, world, "oteryn:creature.rat", "E2EF5.companion")
                .await?
        }
    };
    // Stand beyond fist range where the way is open; the damage counted is the companion's alone.
    let target = tile(victim.position)?;
    let standing = visible_blocking_tiles(client);
    let path = route_avoiding(
        world,
        tile(client.world_spatial().actor_position)?,
        |at| {
            at.floor == target.floor
                && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) == 3
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        },
        |at| !standing.contains(&at),
    );
    if let Some(path) = path.filter(|path| path.len() <= 8)
        && !walk_rat_site(client, world, &path, &[owned]).await?
    {
        return Ok(Err((victim.entity, "companion attack route blocked".into())));
    }
    client.take_events();
    let initial_hp = match creature(client, victim.entity) {
        Ok(entry) => hp(&entry)?,
        Err(error) => return Ok(Err((victim.entity, format!("before selection: {error}")))),
    };
    select_monster(client, Some(victim.entity)).await?;
    let until = tokio::time::Instant::now() + Duration::from_secs(35);
    let mut hit = 0;
    let mut seen = [None, None];
    loop {
        hit = hit.max(damage_frames(client, owned, victim.entity));
        let after = creature(client, victim.entity).ok();
        if hit != 0
            && after
                .as_ref()
                .is_none_or(|entry| hp(entry).is_ok_and(|hp| hp < initial_hp))
        {
            select_monster(client, None).await?;
            return Ok(Ok(hit));
        }
        for (last, entity) in seen.iter_mut().zip([owned, victim.entity]) {
            if let Ok(entry) = creature(client, entity) {
                *last = Some((entry.position, entry.detail));
            }
        }
        if after.is_none() || tokio::time::Instant::now() >= until {
            select_monster(client, None).await?;
            return Ok(Err((
                victim.entity,
                format!(
                    "hit={hit} initial_hp={initial_hp} owner={:?} companion_present={} companion_last={:?} target_present={} target_last={:?}",
                    client.world_spatial().actor_position,
                    creature(client, owned).is_ok(),
                    seen[0],
                    after.is_some(),
                    seen[1],
                ),
            )));
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

fn nearest_named_rat<'a>(
    entries: impl Iterator<Item = &'a oteryn_dev_client::WorldSpatialEntity>,
    here: ActorPosition,
    excluded: &[oteryn_dev_client::EntityRef],
) -> Option<oteryn_dev_client::WorldSpatialEntity> {
    entries
        .filter(|entry| entry.position.floor == here.floor && named(entry, "Rat") && !excluded.contains(&entry.entity))
        .filter_map(|entry| {
            let distance = here.x.abs_diff(entry.position.x).max(here.y.abs_diff(entry.position.y));
            (distance <= 4).then_some((distance, entry))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, entry)| *entry)
}

fn rat_step_blocked(
    disposition: StepDisposition,
    before: ActorPosition,
    after: ActorPosition,
    has_spatial_delta: bool,
) -> bool {
    matches!(disposition, StepDisposition::Blocked | StepDisposition::Rejected)
        && before == after
        && !has_spatial_delta
}

async fn walk_rat_site(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    companions: &[oteryn_dev_client::EntityRef],
) -> TestResult<bool> {
    for (count, &direction) in path.iter().enumerate() {
        if count % 3 == 2 {
            companions_beside(client, companions).await?;
        }
        let before = client.world_spatial().actor_position;
        let expected = destination(world, tile(before)?, direction);
        let outcome = client.step_retrying(direction).await?;
        let after = client.world_spatial().actor_position;
        let has_spatial_delta = outcome.world_spatial_delta.is_some();
        if rat_step_blocked(outcome.disposition, before, after, has_spatial_delta) {
            evidence(&format!("E2EF5_HUNT site-route-blocked direction={direction:?} from={before:?}"));
            client.take_events();
            return Ok(false);
        }
        if outcome.disposition != StepDisposition::Moved
            || !has_spatial_delta
            || Some(tile(after)?) != expected
        {
            return Err(format!("Rat site STEP {direction:?} from={before:?} expected={expected:?} actual={after:?}: {outcome:?}").into());
        }
        verdict::Harness::global().progress("walk");
        client.take_events();
    }
    companions_beside(client, companions).await?;
    Ok(true)
}

/// Walk to the roomiest tile in reach: a second summon needs a free tile beside its owner, and
/// Rats live in narrow passages. Two free neighbours leave one for each of the two companions.
async fn open_ground(
    client: &mut DevClientSession,
    world: &BundleWorld,
    companions: &[oteryn_dev_client::EntityRef],
) -> TestResult {
    use oteryn_dev_client::EntityKind;
    let mut closed = None;
    for _ in 0..5 {
        let here = tile(client.world_spatial().actor_position)?;
        let occupied: BTreeSet<_> = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.iter())
            .filter(|entry| entry.kind == EntityKind::Creature)
            .filter_map(|entry| tile(entry.position).ok())
            .collect();
        let free = |at: TilePos| at.floor == here.floor && !occupied.contains(&at);
        let roomy = |at: TilePos, needed: usize| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
                && [
                    StepDirection::North,
                    StepDirection::East,
                    StepDirection::South,
                    StepDirection::West,
                ]
                .into_iter()
                .filter(|&direction| destination(world, at, direction).is_some_and(free))
                .count()
                    >= needed
        };
        // Creatures in a passage move on, so a closed way is looked at again.
        let Some(path) = [4, 3, 2]
            .into_iter()
            .find_map(|needed| route_avoiding(world, here, |at| roomy(at, needed), free))
        else {
            closed = Some(here);
            client.service_liveness(Duration::from_secs(2)).await?;
            client.take_events();
            continue;
        };
        if walk_rat_site(client, world, &path, companions).await? {
            return Ok(());
        }
        client.service_liveness(Duration::from_millis(500)).await?;
        client.take_events();
    }
    Err(format!(
        "companion: creatures kept the way to open ground blocked; closed-at={closed:?}"
    )
    .into())
}

/// A companion walks slower than its owner. The owner waits, as a player does, before it is lost.
async fn companions_beside(
    client: &mut DevClientSession,
    companions: &[oteryn_dev_client::EntityRef],
) -> TestResult {
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    for companion in companions {
        loop {
            let here = client.world_spatial().actor_position;
            let at = creature(client, *companion)
                .map_err(|error| format!("companion on the way: {error}"))?
                .position;
            if here.x.abs_diff(at.x).max(here.y.abs_diff(at.y)) <= 3
                || tokio::time::Instant::now() >= until
            {
                break;
            }
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
        }
    }
    Ok(())
}

fn rat_in_sight(
    client: &DevClientSession,
    world: &BundleWorld,
    excluded: &[oteryn_dev_client::EntityRef],
) -> TestResult<Option<oteryn_dev_client::WorldSpatialEntity>> {
    let here = client.world_spatial().actor_position;
    let from = tile(here)?;
    let entities = client.world_entities().ok_or("rat visibility absent")?;
    Ok(entities
        .iter()
        .filter(|entry| {
            named(entry, "Rat")
                && !excluded.contains(&entry.entity)
                && entry.position.floor == here.floor
                && tile(entry.position).is_ok_and(|at| {
                    route(world, from, |next| {
                        next.floor == at.floor
                            && next.x.abs_diff(at.x).max(next.y.abs_diff(at.y)) == 3
                    })
                    .is_some_and(|path| path.len() <= 8)
                })
        })
        .min_by_key(|entry| {
            entry
                .position
                .x
                .abs_diff(here.x)
                .max(entry.position.y.abs_diff(here.y))
        })
        .copied())
}

pub(super) async fn wild_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    excluded: &[oteryn_dev_client::EntityRef],
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    rat_hunt(client, world, excluded, &[]).await
}

/// [`wild_rat`] for an owner whose `companions` must come along: they take no stairs, so only
/// sites on this floor count.
async fn rat_hunt(
    client: &mut DevClientSession,
    world: &BundleWorld,
    excluded: &[oteryn_dev_client::EntityRef],
    companions: &[oteryn_dev_client::EntityRef],
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let start = tile(client.world_spatial().actor_position)?;
    let mut sites: Vec<_> = metadata.spawns.sources.iter()
        .flat_map(|source| source.points.iter().map(move |point| (source.floor, point)))
        .filter(|(floor, point)| {
            floor.abs_diff(start.floor) <= if companions.is_empty() { 2 } else { 0 }
                && start.x.abs_diff(point.x).max(start.y.abs_diff(point.y)) <= 161
                && metadata.spawns.creatures.get(point.creature as usize)
                    .is_some_and(|entry| entry.key == "oteryn:creature.rat")
        })
        .collect();
    sites.sort_by_key(|(floor, point)| (start.x.abs_diff(point.x).max(start.y.abs_diff(point.y)), floor.abs_diff(start.floor)));
    let wait = sites.iter().map(|(_, point)| point.respawn_ms).max().unwrap_or(0);
    let deadline = tokio::time::Instant::now() + Duration::from_millis(u64::from(wait).clamp(90_000, 120_000) + 5_000);
    verdict::Harness::global().bounded_wait(deadline, "live-rat-spawn");
    loop {
        let mut reachable = 0;
        for (floor, point) in &sites {
            if tokio::time::Instant::now() >= deadline {
                return Err("earned hunt: timed out waiting for a live Rat across reachable compiled spawns".into());
            }
            let here = tile(client.world_spatial().actor_position)?;
            let occupied: BTreeSet<_> = client.world_entities().into_iter()
                .flat_map(|entities| entities.iter())
                .filter(|entry| entry.kind == oteryn_dev_client::EntityKind::Creature)
                .filter_map(|entry| tile(entry.position).ok())
                .collect();
            let beside = |at: TilePos| {
                at.floor == *floor && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) == 1
                    && world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| !tile.protection_zone())
            };
            let path = if companions.is_empty() {
                town_action_route_avoiding(world, here, beside, true, |at| !occupied.contains(&at))
            } else {
                // The companions walk behind their owner and move off his way.
                route_avoiding(world, here, beside, |at| {
                    at.floor == *floor && !occupied.contains(&at)
                })
                .map(|steps| steps.into_iter().map(TownAction::Step).collect())
            };
            let Some(path) = path else { continue };
            reachable += 1;
            // A floor change or door must not send the rest of the hunt through
            // town combat recovery. The blocker may be the prey or our companion.
            let mut steps = Vec::new();
            let mut blocked = false;
            for action in path {
                if let TownAction::Step(direction) = action {
                    steps.push(direction);
                    continue;
                }
                if !walk_rat_site(client, world, &steps, companions).await? {
                    blocked = true;
                    break;
                }
                steps.clear();
                walk_town_actions(client, world, &[action]).await?;
            }
            // Whoever blocks the way may be the prey, so a cut walk still looks around once.
            let blocked = blocked || !walk_rat_site(client, world, &steps, companions).await?;
            if blocked {
                client.service_liveness(Duration::from_millis(50)).await?;
                client.take_events();
            }
            let visit = Duration::from_secs(if blocked { 0 } else { 2 });
            let visit_deadline = deadline.min(tokio::time::Instant::now() + visit);
            loop {
                let here = client.world_spatial().actor_position;
                let target = client.world_entities()
                    .and_then(|entities| nearest_named_rat(entities.iter(), here, excluded));
                if let Some(target) = target {
                    return Ok(target);
                }
                if tokio::time::Instant::now() >= visit_deadline {
                    break;
                }
                client.service_liveness(Duration::from_millis(50)).await?;
                client.take_events();
            }
        }
        if reachable == 0 {
            // A creature can hold a narrow passage for a while. A Rat that does so is the prey.
            let here = client.world_spatial().actor_position;
            if let Some(target) = client
                .world_entities()
                .and_then(|entities| nearest_named_rat(entities.iter(), here, excluded))
            {
                return Ok(target);
            }
            let from = tile(here)?;
            let ever = sites.iter().any(|(floor, point)| {
                town_action_route(world, from, |at| {
                    at.floor == *floor
                        && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) == 1
                        && world
                            .base()
                            .tile(at.x, at.y, at.floor)
                            .is_some_and(|tile| !tile.protection_zone())
                }, true)
                .is_some()
            });
            if ever && tokio::time::Instant::now() < deadline {
                evidence(&format!("E2EF5_HUNT passage-held from={here:?}"));
                client.service_liveness(Duration::from_secs(1)).await?;
                client.take_events();
                continue;
            }
            return Err("earned hunt requires a reachable compiled Rat spawn outside PZ".into());
        }
    }
}

// A second, ordinary player stays at the owner position and witnesses exact
// generation removal. Fresh admission checks physical return and retained cost.
async fn companion_logout(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    owned: &[oteryn_dev_client::EntityRef],
    familiar: bool,
    tag: u8,
) -> TestResult<(Option<oteryn_dev_client::EntityRef>, u64)> {
    select_monster(client, None).await?;
    // An ordinary summon takes no stairs: its owner logs out where they hunted.
    if familiar {
        let path = town_action_route(world, tile(client.world_spatial().actor_position)?, |at| {
            at == TOWN
        }, true)
        .ok_or("companion logout: no player route back to town")?;
        walk_town_actions(client, world, &path).await?;
    }
    let home = tile(client.world_spatial().actor_position)?;
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while owned
        .iter()
        .any(|entity| creature(client, *entity).is_err())
    {
        if tokio::time::Instant::now() >= until {
            return Err("companion lost before logout; removal would be unproven".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    // The owner stands among the wild creatures of the hunting ground while the witness comes.
    // A walk from town takes over a minute, and the owner died in it.
    if !familiar {
        let seen: BTreeSet<_> = client
            .world_entities()
            .ok_or("companion logout entities absent")?
            .iter()
            .filter_map(|entry| tile(entry.position).ok())
            .collect();
        let beside = route_avoiding(
            world,
            home,
            |at| at != home && at.floor == home.floor && !seen.contains(&at),
            |at| at == home || !seen.contains(&at),
        )
        .and_then(|path| {
            path.iter()
                .try_fold(home, |at, step| destination(world, at, *step))
        })
        .ok_or("companion logout: no free tile beside the owner")?;
        with_idle_observer(
            client,
            character_prep::place_released_character(
                clients,
                0,
                "E2EF5",
                beside,
                "logout-witness-beside-owner",
            ),
        )
        .await?;
    }
    let mut observer = admit_row(clients, tag, 0).await?;
    let result: TestResult<_> = async {
        let owner_position = tile(client.world_spatial().actor_position)?;
        let path = town_action_route(
            world,
            tile(observer.world_spatial().actor_position)?,
            |at| {
                at.floor == owner_position.floor
                    && at
                        .x
                        .abs_diff(owner_position.x)
                        .max(at.y.abs_diff(owner_position.y))
                        <= 2
                    && at != owner_position
            },
            true,
        )
        .ok_or("companion observer cannot reach logout site")?;
        with_idle_observer(client, walk_town_actions(&mut observer, world, &path)).await?;
        for entity in owned {
            creature(&observer, *entity)?;
        }
        let session = client.join_snapshot().game_session_id;
        let vitals = client
            .actor_vitals()
            .copied()
            .ok_or("logout companion vitals absent")?;
        observer.take_events();
        with_observer_liveness(&mut observer, player_logout(client)).await?;
        let removal = companion_leaves(&mut observer, owned).await?;
        // The wild creatures of the hunting ground are known before the owner returns.
        let mut wild = census(&observer)?;
        *client = with_observer_liveness(&mut observer, admit_row(clients, tag + 1, 1)).await?;
        if client.join_snapshot().game_session_id == session
            || tile(client.world_spatial().actor_position)? != home
            || client
                .actor_vitals()
                .is_none_or(|after| after.mana != vitals.mana || after.soul != vitals.soul)
            || owned.iter().any(|entity| creature(client, *entity).is_ok())
        {
            return Err(
                "fresh admission lost companion cost/position or retained old actor generation"
                    .into(),
            );
        }
        let returned = if familiar {
            let before = owned.iter().copied().collect();
            let (entity, _) = with_observer_liveness(
                &mut observer,
                companion_spawn(
                    client,
                    &before,
                    "Sorcerer familiar",
                    client.world_spatial().actor_position,
                ),
            )
            .await?;
            Some(entity)
        } else {
            // A five-second visible observation catches an erroneously restored
            // ordinary summon; neither an empty command reply nor logout suffices.
            let until = tokio::time::Instant::now() + Duration::from_secs(5);
            while tokio::time::Instant::now() < until {
                with_observer_liveness(&mut observer, async {
                    client.service_liveness(Duration::from_millis(50)).await?;
                    Ok(())
                })
                .await?;
                let owner = client.world_spatial().actor_position;
                for entry in client.world_entities().ok_or("relog entities absent")?.iter() {
                    if !(named(entry, "Rat") || named(entry, "Skeleton"))
                        || wild.contains(&entry.entity)
                    {
                        continue;
                    }
                    // A summon comes back beside its owner; a wild creature walks in from afar.
                    if owner.x.abs_diff(entry.position.x).max(owner.y.abs_diff(entry.position.y))
                        <= 2
                    {
                        return Err("ordinary summon returned after logout".into());
                    }
                    wild.insert(entry.entity);
                }
            }
            None
        };
        Ok((returned, removal))
    }
    .await;
    let cleanup = with_idle_observer(client, rune_cleanup(&mut observer, world)).await;
    if let Err(error) = &cleanup {
        evidence(&format!("E2EF5_GAP companion observer cleanup: {error}"));
    }
    let value = result?;
    cleanup?;
    Ok(value)
}
async fn companion_leaves(
    client: &mut DevClientSession,
    owned: &[oteryn_dev_client::EntityRef],
) -> TestResult<u64> {
    let mut remaining: BTreeSet<_> = owned.iter().copied().collect();
    let mut sequence = 0;
    let until = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        for event in client.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                for entity in delta.value.leave {
                    if remaining.remove(&entity) {
                        sequence = sequence.max(delta.server_sequence);
                    }
                }
            }
        }
        if remaining.is_empty() && sequence != 0 {
            return Ok(sequence);
        }
        if tokio::time::Instant::now() >= until {
            return Err(
                format!("companion owner end lacks exact VIS leave frames: {remaining:?}").into(),
            );
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

async fn summons(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    let input = native_input()?;
    let book = native_spell_book()?;
    let mana = companion_mana(input, "Rat")?;
    // The summon starts where its enemies live: it does not follow its owner over stairs.
    wild_rat(client, world, &[]).await?;
    let (rat, sequence) = summon_rat(client, world, book, mana, true).await?;
    row.pass("summon-payment-spawn", sequence);
    row.pass(
        "summon-follow-attack",
        companion_behavior(client, world, rat, &[rat]).await?,
    );
    let spell = book
        .spoken("utevo res \"rat\"")
        .ok_or("summon profile absent")?
        .spell;
    spell_ready(client, spell).await?;
    row.pass(
        "invalid-name-no-cost",
        companion_speech_refusal(client, "utevo res \"E2EF5 nonexistent creature\"").await?,
    );
    // The cap is about the owner's two companions: the wild rats of the passage would kill the
    // first one on the way.
    creature_sweep::clear_other_creatures(client, &[rat]).await?;
    open_ground(client, world, &[rat]).await?;
    let (second, _) = summon_rat(client, world, book, mana, false).await?;
    spell_ready(client, spell).await?;
    if client.actor_vitals().is_none_or(|v| v.mana < mana) {
        return Err(format!("summon-cap comparison prerequisite: needs {mana} spare mana so insufficient mana cannot explain the refusal; observed={:?}", client.actor_vitals()).into());
    }
    row.pass(
        "summon-cap-no-cost",
        companion_speech_refusal(client, "utevo res \"rat\"").await?,
    );
    let (_, sequence) =
        companion_logout(client, clients, world, &[rat, second], false, 0xd1).await?;
    row.pass("summon-logout-removal", sequence);

    let path = town_action_route(
        world,
        tile(client.world_spatial().actor_position)?,
        |at| at == TOWN,
        true,
    )
    .ok_or("familiar: no player route back to town")?;
    walk_town_actions(client, world, &path).await?;
    non_pz(client, world).await?;
    let words = "utevo gran res ven";
    let before = census(client)?;
    client.take_events();
    let cast = player_spell(
        client,
        book,
        words,
        oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
        false,
    )
    .await?;
    let (familiar, sequence) = companion_spawn(
        client,
        &before,
        "Sorcerer familiar",
        client.world_spatial().actor_position,
    )
    .await?;
    row.pass(
        "familiar-payment-spawn",
        sequence.max(cast.result_server_sequence),
    );
    row.pass(
        "familiar-cooldown-no-cost",
        familiar_cooldown(client, book).await?,
    );
    row.pass(
        "familiar-follow-attack",
        companion_behavior(client, world, familiar, &[familiar]).await?,
    );
    let (returned, sequence) =
        companion_logout(client, clients, world, &[familiar], true, 0xd3).await?;
    let returned = returned.ok_or("familiar did not return on ordinary admission")?;
    row.pass("familiar-logout-return", sequence);
    row.pass(
        "familiar-retained-cooldown",
        familiar_cooldown(client, book).await?,
    );
    // Ordinary summons and the familiar must both end on the same real death.
    let (rat, _) = summon_rat(client, world, book, mana, false).await?;
    row.pass(
        "owner-death-removal",
        companion_owner_death(client, clients, world, &[returned, rat], 0xd5).await?,
    );
    row.pass(
        "death-fresh-admission",
        companion_after_death(client, clients, world, true, &[], 0xd7).await?,
    );
    Ok(())
}
async fn familiar_cooldown(
    client: &mut DevClientSession,
    book: &crate::spell::SpellBook,
) -> TestResult<u64> {
    let vitals = client
        .actor_vitals()
        .copied()
        .ok_or("familiar cooldown vitals absent")?;
    let before = census(client)?;
    let reply = client
        .cast_spell(
            player_spell_index(book, "utevo gran res ven")?,
            oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
            false,
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition
            != oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::CoolingDown
    {
        return Err(format!(
            "familiar expected retained CoolingDown, observed {:?}",
            reply.disposition
        )
        .into());
    }
    level(client).await?;
    if paid_vitals(client, vitals) || summoned_beside(client, &before)? {
        return Err("familiar cooldown refusal changed resources/roster".into());
    }
    Ok(reply.result_server_sequence)
}

// A real hostile spawn supplies lethal damage. The witness stays in the same
// viewport as the live companions until death, so walking out of visibility
// cannot masquerade as owner-death cleanup.
async fn companion_owner_death(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    owned: &[oteryn_dev_client::EntityRef],
    tag: u8,
) -> TestResult<u64> {
    select_monster(client, None).await?;
    let previous_death = recent_player_deaths(client).await?.0.first().cloned();
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    travel_to_spawn(client, world, &metadata.spawns, "oteryn:creature.dragon")
        .await
        .map_err(|error| {
            format!(
                "owner-death prerequisite: real lethal dragon spawn not player-reachable: {error}"
            )
        })?;
    let encounter = client.world_spatial().actor_position;
    let attacker = client
        .world_entities()
        .ok_or("death encounter visibility absent")?
        .iter()
        .find(|entry| {
            named(entry, "Dragon")
                && entry.position.floor == encounter.floor
                && entry
                    .position
                    .x
                    .abs_diff(encounter.x)
                    .max(entry.position.y.abs_diff(encounter.y))
                    <= 4
        })
        .map(|entry| entry.entity)
        .ok_or("owner death: compiled dragon spawn has no live named hostile")?;
    for entity in owned {
        creature(client, *entity)?;
    }
    let mut observer = admit_row(clients, tag, 0).await?;
    let result: TestResult<_> = async {
        let site = tile(encounter)?;
        let path = route(world, tile(observer.world_spatial().actor_position)?, |at| {
            at.floor == site.floor && at.x.abs_diff(site.x).max(at.y.abs_diff(site.y)) <= 3 && at != site
        }).ok_or("ordinary witness cannot reach the lethal encounter")?;
        with_observer_liveness(client, walk(&mut observer, world, &path)).await?;
        for entity in owned { creature(&observer, *entity)?; }
        if client.world_spatial().actor_position != encounter {
            return Err("owner respawned before witness reached encounter; end-of-life unproven".into());
        }
        let observer_position = observer.world_spatial().actor_position;
        let mut positions: std::collections::BTreeMap<_, _> = owned.iter().map(|entity| {
            Ok((*entity, creature(&observer, *entity)?.position))
        }).collect::<TestResult<_>>()?;
        let owner = own_entity(client)?;
        let before_health = client.actor_vitals().ok_or("owner death vitals absent")?.health;
        client.take_events();
        observer.take_events();
        let until = tokio::time::Instant::now() + Duration::from_secs(150);
        let mut damaged = false;
        let mut attributed = false;
        let mut left = BTreeSet::new();
        let mut sequence = 0;
        loop {
            verdict::Harness::global().bounded_wait(until, "companion-owner-death");
            client.service_liveness(Duration::from_millis(25)).await?;
            observer.service_liveness(Duration::from_millis(25)).await?;
            for event in client.take_events() {
                match event {
                    SessionEvent::Presentation(delta) => {
                        attributed |= delta.value.iter().any(|event| attributed_damage(&event.kind, attacker, owner));
                    }
                    SessionEvent::ActorVitals(delta) => {
                        damaged |= delta.value.health < before_health;
                    }
                    _ => {}
                }
            }
            for event in observer.take_events() {
                match event {
                    SessionEvent::Presentation(delta) => {
                        if delta.value.iter().any(|event| matches!(&event.kind,
                            oteryn_protocol_oteryn::presentation::PresentationEventKind::ValueText {
                                kind, target, primary, ..
                            } if owned.contains(target) && primary.value > 0
                                && matches!(kind, oteryn_protocol_oteryn::presentation::PresentationValueKind::DamageOthers
                                    | oteryn_protocol_oteryn::presentation::PresentationValueKind::DamageReceived
                                    | oteryn_protocol_oteryn::presentation::PresentationValueKind::DamageDealt))) {
                            return Err("companion took hostile damage during owner death; independent companion death would make cleanup ambiguous".into());
                        }
                    }
                    SessionEvent::WorldSpatialEntities(delta) => {
                        for entry in &delta.value.update {
                            if owned.contains(&entry.entity) { positions.insert(entry.entity, entry.position); }
                        }
                        for entity in delta.value.leave {
                            if owned.contains(&entity) {
                                let at = positions.get(&entity).ok_or("death witness lost companion position")?;
                                if at.floor != observer_position.floor
                                    || at.x.abs_diff(observer_position.x).max(at.y.abs_diff(observer_position.y)) > 5 {
                                    return Err("companion left stationary witness viewport before death; removal unproven".into());
                                }
                                left.insert(entity);
                                sequence = sequence.max(delta.server_sequence);
                            }
                        }
                    }
                    _ => {}
                }
            }
            let now = client.world_spatial().actor_position;
            let respawned = now.floor != encounter.floor
                || now.x.abs_diff(encounter.x).max(now.y.abs_diff(encounter.y)) > 8;
            if attributed && damaged && respawned
                && client.actor_vitals().is_some_and(|v| v.health == v.max_health)
                && owned.iter().all(|entity| left.contains(entity))
            {
                // The cadence may coalesce zero HP and respawn into one vitals
                // frame. A new native durable death-history entry proves the
                // death without demanding an unpublished intermediate frame.
                let (deaths, _) = with_observer_liveness(&mut observer, recent_player_deaths(client)).await?;
                if !deaths.is_empty() && deaths.first() != previous_death.as_ref() {
                    return Ok(sequence);
                }
            }
            if tokio::time::Instant::now() >= until {
                return Err(format!("real owner death incomplete: attributed={attributed} damaged={damaged} respawned={respawned} companion_leaves={left:?}; no synthetic death or state mutation").into());
            }
        }
    }.await;
    let cleanup = with_idle_observer(client, rune_cleanup(&mut observer, world)).await;
    if let Err(error) = &cleanup {
        evidence(&format!("E2EF5_GAP death observer cleanup: {error}"));
    }
    let sequence = result?;
    cleanup?;
    Ok(sequence)
}
async fn companion_after_death(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    familiar: bool,
    quantities: &[(std::num::NonZeroU32, u64)],
    tag: u8,
) -> TestResult<u64> {
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at == TOWN
    })
    .ok_or("post-death return to town unavailable")?;
    walk(client, world, &path).await?;
    let death = recent_player_deaths(client)
        .await?
        .0
        .first()
        .cloned()
        .ok_or("post-death history absent")?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("post-death vitals absent")?;
    let sequence = rune_rejoin(client, clients, tag, quantities).await?;
    if recent_player_deaths(client).await?.0.first() != Some(&death)
        || client
            .actor_vitals()
            .is_none_or(|after| after.mana != before.mana || after.soul != before.soul)
    {
        return Err("death history or post-death resources lost across fresh admission".into());
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(50)).await?;
        if client
            .world_entities()
            .ok_or("post-death visibility absent")?
            .iter()
            .any(|entry| {
                named(entry, "Rat") || named(entry, "Skeleton") || named(entry, "Sorcerer familiar")
            })
        {
            return Err(
                "owner-death companion removal did not survive fresh admission at town".into(),
            );
        }
    }
    if familiar {
        familiar_cooldown(client, native_spell_book()?).await?;
    }
    Ok(sequence)
}

async fn companion_rune_refusal(
    client: &mut DevClientSession,
    spell: &crate::spell::SpellDefinition,
    reference: std::num::NonZeroU32,
    target: oteryn_dev_client::EntityRef,
) -> TestResult<u64> {
    spell_ready(client, spell).await?;
    let quantity = rune_quantity(client, reference)?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("utility rune refusal vitals absent")?;
    let reply = rune_use(client, reference, Some(target), None).await?;
    if reply.0 != oteryn_protocol_oteryn::world_object::UseDisposition::TargetIllegal {
        return Err(format!(
            "utility companion rune must refuse target, got {:?}",
            reply.0
        )
        .into());
    }
    level(client).await?;
    if rune_quantity(client, reference)? != quantity
        || client.actor_vitals().copied() != Some(before)
    {
        return Err("refused companion rune consumed a charge or resources".into());
    }
    Ok(reply.1)
}
async fn convince_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spell: &crate::spell::SpellDefinition,
    reference: std::num::NonZeroU32,
    excluded: &[oteryn_dev_client::EntityRef],
    mana: u32,
) -> TestResult<(oteryn_dev_client::EntityRef, u64)> {
    let target = wild_rat(client, world, excluded).await?;
    spell_ready(client, spell).await?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("convince vitals absent")?;
    client.take_events();
    let (_, remaining) = cast_rune(client, spell, reference, Some(target.entity), None).await
        .map_err(|error| format!("{error}; Convince Creature additionally requires current creature mana={mana}; observed_mana={}", before.mana))?;
    let sequence = companion_payment(client, before, mana, spell.soul).await?;
    inventory_quantity_or_applied(client, reference, remaining).await?;
    creature(client, target.entity)?;
    // Conversion retains the existing generation; follow/attack proves master.
    Ok((target.entity, sequence))
}
async fn inventory_quantity_or_applied(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
    remaining: u64,
) -> TestResult {
    level(client).await?;
    if rune_quantity(client, reference)? != remaining {
        return Err(format!(
            "companion rune exact charge debit absent: expected={remaining} observed={}",
            rune_quantity(client, reference)?
        )
        .into());
    }
    Ok(())
}

pub(super) async fn approach_melee(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: ActorPosition,
) -> TestResult {
    let target = tile(target)?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at.floor == target.floor && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= 1
    })
    .ok_or("no ordinary melee approach to the hunt target")?;
    walk(client, world, &path).await
}

fn rat_corpse_item(
    detail: oteryn_dev_client::EntityDetail,
    expected: u32,
    require_handle: bool,
) -> bool {
    use oteryn_dev_client::EntityDetail::{Object, ObjectWithAppearance};
    matches!(detail,
        Object { item_definition_ref, item_handle, .. }
        | ObjectWithAppearance { item_definition_ref, item_handle, .. }
            if item_definition_ref == expected && (!require_handle || item_handle.is_some()))
}

#[test]
fn rat_corpse_matches_both_wire_object_variants() {
    use oteryn_dev_client::EntityDetail::{Object, ObjectWithAppearance};
    let appearance_id = std::num::NonZeroU16::MIN;
    let legacy = Object {
        item_definition_ref: 402,
        quantity: 1,
        item_handle: None,
    };
    let native = ObjectWithAppearance {
        item_definition_ref: 402,
        quantity: 1,
        item_handle: None,
        appearance_id,
    };
    let with_handle = ObjectWithAppearance {
        item_definition_ref: 402,
        quantity: 1,
        item_handle: Some(std::num::NonZeroU64::MIN),
        appearance_id,
    };
    assert!(rat_corpse_item(with_handle, 402, true));
    for detail in [legacy, native] {
        assert!(rat_corpse_item(detail, 402, false));
        assert!(!rat_corpse_item(detail, 403, false));
        assert!(!rat_corpse_item(detail, 402, true));
    }
}

async fn player_corpse(
    client: &mut DevClientSession,
    world: &BundleWorld,
    owned: &[oteryn_dev_client::EntityRef],
) -> TestResult<(oteryn_dev_client::WorldSpatialEntity, u64)> {
    let target = rat_hunt(client, world, owned, owned).await?;
    let index = provisioning::item_index()?;
    let corpse_ref = provisioning::item_reference(&index, 5964)?;
    let existing = census(client)?;
    let owner = own_entity(client)?;
    approach_melee(client, world, target.position).await?;
    client.take_events();
    select_monster(client, Some(target.entity)).await?;
    let until = tokio::time::Instant::now() + Duration::from_secs(75);
    let mut damage = false;
    let mut removed = false;
    let mut last = target.position;
    let mut corpse = None;
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::Presentation(delta) => {
                    damage |= delta
                        .value
                        .iter()
                        .any(|event| attributed_damage(&event.kind, owner, target.entity));
                }
                SessionEvent::WorldSpatialEntities(delta) => {
                    for entry in &delta.value.update {
                        if entry.entity == target.entity {
                            last = entry.position;
                        }
                    }
                    removed |= delta.value.leave.contains(&target.entity);
                    for entry in delta.value.enter {
                        if entry.kind == oteryn_dev_client::EntityKind::Corpse
                            && !existing.contains(&entry.entity)
                            && entry.position == last
                            && rat_corpse_item(entry.detail, corpse_ref.get(), true)
                        {
                            corpse = Some((entry, delta.server_sequence));
                        }
                    }
                }
                _ => {}
            }
        }
        if damage
            && removed
            && let Some(corpse) = corpse
        {
            select_monster(client, None).await?;
            return Ok(corpse);
        }
        if tokio::time::Instant::now() >= until {
            return Err(format!("ordinary player kill lacks attributed fist damage, victim leave and exact rat corpse: damage={damage} removed={removed} corpse={}", corpse.is_some()).into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}
async fn animate_corpse(
    client: &mut DevClientSession,
    spell: &crate::spell::SpellDefinition,
    reference: std::num::NonZeroU32,
    corpse: oteryn_dev_client::WorldSpatialEntity,
) -> TestResult<(oteryn_dev_client::EntityRef, u64)> {
    spell_ready(client, spell).await?;
    // Wait for the server to publish the first movable Rat corpse appearance.
    // Global's initial death appearance cannot be used to summon a Skeleton.
    let index = provisioning::item_index()?;
    let movable = provisioning::item_reference(&index, 3994)?;
    let shown = tokio::time::Instant::now();
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    let corpse = loop {
        let current = creature(client, corpse.entity)?;
        if rat_corpse_item(current.detail, movable.get(), false) {
            break current;
        }
        if tokio::time::Instant::now() >= until {
            return Err("Rat corpse did not become movable before Animate Dead USE".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    };
    let before = census(client)?;
    let vitals = client
        .actor_vitals()
        .copied()
        .ok_or("animate vitals absent")?;
    client.take_events();
    let pile: Vec<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entity| entity.position == corpse.position)
        .map(|entity| (entity.entity.generation, entity.kind, entity.detail))
        .collect();
    evidence(&format!(
        "E2EF5_OBSERVATION C16c animate at={:?} waited={:?} corpse={:?} pile={pile:?}",
        corpse.position,
        shown.elapsed(),
        corpse.detail,
    ));
    let (_, remaining) = cast_rune(client, spell, reference, None, Some(corpse.position)).await?;
    // A zero-mana rune need not emit an unchanged vitals delta. The charge
    // delta and exact corpse removal/creature spawn are still mandatory.
    let sequence = inventory_quantity(client, reference, remaining).await?;
    level(client).await?;
    if client
        .actor_vitals()
        .is_none_or(|after| after.mana != vitals.mana || after.soul != vitals.soul)
    {
        return Err("Animate Dead changed mana or soul".into());
    }
    // The corpse view reconciles from durable custody on the item clock.
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while creature(client, corpse.entity).is_ok() {
        if tokio::time::Instant::now() >= until {
            return Err("Animate Dead did not remove the exact corpse".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    let (skeleton, _) = companion_spawn(client, &before, "Skeleton", corpse.position).await?;
    Ok((skeleton, sequence))
}
async fn acquired_companions(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    let input = native_input()?;
    let book = native_spell_book()?;
    let convince = book.rune(3177).ok_or("Convince Creature rune absent")?;
    let animate = book.rune(3203).ok_or("Animate Dead rune absent")?;
    let mana = companion_mana(input, "Rat")?;
    let (convince_ref, sequence) = acquire_rune(client, world, 3177).await?;
    row.pass("buy-convince", sequence);
    let (animate_ref, sequence) = granted_rune(client, 3203).await?;
    row.pass("carried-animate", sequence);
    non_pz(client, world).await?;
    row.pass(
        "convince-floor-refusal",
        illegal_floor(client, convince_ref).await?,
    );
    row.pass(
        "animate-floor-refusal",
        illegal_floor(client, animate_ref).await?,
    );
    let (rat, sequence) = convince_rat(client, world, convince, convince_ref, &[], mana).await?;
    // This receipt is only marked after follow/attack, which proves conversion.
    let behavior = companion_behavior(client, world, rat, &[rat]).await?;
    row.pass("convince-payment-master", sequence);
    row.pass("convinced-follow-attack", behavior);
    row.pass(
        "owned-target-refusal",
        companion_rune_refusal(client, convince, convince_ref, rat).await?,
    );
    let (corpse, sequence) = player_corpse(client, world, &[rat]).await?;
    row.pass("player-kill-corpse", sequence);
    let (skeleton, sequence) = animate_corpse(client, animate, animate_ref, corpse).await?;
    row.pass("animate-payment-corpse-removal", sequence);
    row.pass(
        "animated-follow-attack",
        companion_behavior(client, world, skeleton, &[rat, skeleton]).await?,
    );
    let third = rat_hunt(client, world, &[rat, skeleton], &[rat, skeleton]).await?;
    if client.actor_vitals().is_none_or(|v| v.mana < mana) {
        return Err(format!("convince-cap comparison prerequisite: needs {mana} spare mana to isolate the cap refusal; observed={:?}", client.actor_vitals()).into());
    }
    row.pass(
        "summon-cap-no-cost",
        companion_rune_refusal(client, convince, convince_ref, third.entity).await?,
    );
    let retained = [
        (convince_ref, rune_quantity(client, convince_ref)?),
        (animate_ref, rune_quantity(client, animate_ref)?),
    ];
    let (_, sequence) =
        companion_logout(client, clients, world, &[rat, skeleton], false, 0xd9).await?;
    row.pass("logout-removes-both", sequence);
    for (reference, expected) in retained {
        if rune_quantity(client, reference)? != expected {
            return Err("relog companion rune debit was lost".into());
        }
    }
    row.pass("relog-rune-custody", served_sequence(client).await?);
    // Use the second legitimately purchased charge of each rune; nothing is
    // resurrected or replenished after the clean logout.
    let (rat, _) = convince_rat(client, world, convince, convince_ref, &[], mana).await?;
    let (corpse, _) = player_corpse(client, world, &[rat]).await?;
    let (skeleton, sequence) = animate_corpse(client, animate, animate_ref, corpse).await?;
    row.pass("reacquire-for-death", sequence);
    row.pass(
        "owner-death-removal",
        companion_owner_death(client, clients, world, &[rat, skeleton], 0xdb).await?,
    );
    // Death can legitimately drop carried items; record the observed post-death
    // quantities and require their retention, never assume a fixture blessing.
    let retained = [
        (convince_ref, rune_quantity(client, convince_ref)?),
        (animate_ref, rune_quantity(client, animate_ref)?),
    ];
    row.pass(
        "death-fresh-admission",
        companion_after_death(client, clients, world, false, &retained, 0xdd).await?,
    );
    Ok(())
}

#[cfg(test)]
mod continuation_three_tests {
    use super::*;
    #[test]
    fn companion_rows_fail_closed_on_each_missing_action() {
        for (id, actions) in [("C13", SUMMON_ACTIONS), ("C16c", ACQUIRE_ACTIONS)] {
            for omitted in actions {
                let mut row = Row::new(id, actions);
                for action in actions {
                    if action != omitted {
                        row.pass(action, 1);
                    }
                }
                assert!(!row.complete(), "omitting {omitted} must fail {id}");
            }
            let mut row = Row::new(id, actions);
            for action in actions {
                row.pass(action, 1);
            }
            assert!(row.complete());
            row.pass(actions[0], 2);
            assert!(!row.complete());
        }
    }
    #[test]
    fn review_companion_identity_requires_named_live_creature() -> TestResult {
        use oteryn_dev_client::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
        let mut entry = WorldSpatialEntity {
            motion: None,
            display_name: Some(
                oteryn_protocol_oteryn::entity_names::EntityDisplayName::new("Rat")
                    .map_err(|error| format!("display name: {error:?}"))?,
            ),
            kind: EntityKind::Creature,
            entity: EntityRef {
                identity: [7; 16],
                generation: 1,
            },
            position: actor_position(TOWN, spatial_basis::Basis::Legacy),
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        assert!(named(&entry, "rat"));
        assert!(!named(&entry, "Skeleton"));
        let mut farther = entry;
        farther.entity.identity = [8; 16];
        farther.position.x += 3;
        let mut wrong_species = entry;
        wrong_species.entity.identity = [9; 16];
        wrong_species.display_name = Some(
            oteryn_protocol_oteryn::entity_names::EntityDisplayName::new("Cave Rat")
                .map_err(|error| format!("display name: {error:?}"))?,
        );
        let candidates = [farther, wrong_species, entry];
        assert_eq!(nearest_named_rat(candidates.iter(), entry.position, &[]), Some(entry));
        assert_eq!(
            nearest_named_rat(candidates.iter(), entry.position, &[entry.entity]),
            Some(farther)
        );
        entry.entity.generation = 0;
        assert!(!named(&entry, "Rat"));
        entry.entity.generation = 1;
        entry.kind = EntityKind::Player;
        assert!(!named(&entry, "Rat"));
        entry.kind = EntityKind::Creature;
        entry.display_name = None;
        assert!(!named(&entry, "Rat"));
        Ok(())
    }
    #[test]
    fn companion_cost_is_the_current_game_creature_cost() -> TestResult {
        assert_eq!(companion_mana(native_input()?, "Rat")?, 200);
        assert_eq!(companion_mana(native_input()?, "Skeleton")?, 300);
        assert!(companion_mana(native_input()?, "E2EF5 nonexistent creature").is_err());
        Ok(())
    }
}

// Bounded native Cyclopedia page, never a database receipt read.
fn decode_companion_deaths(payload: &[u8]) -> TestResult<Vec<(i64, String)>> {
    use oteryn_protocol_oteryn::cyclopedia_character::CharacterTab;
    if payload.len() < 3 || payload[0] != CharacterTab::RecentDeaths as u8 {
        return Err("invalid native death-history header".into());
    }
    let count = usize::from(u16::from_le_bytes([payload[1], payload[2]]));
    if count > 2 {
        return Err("native death-history page exceeds requested limit".into());
    }
    let mut cursor = 3;
    let mut deaths = Vec::with_capacity(count);
    for _ in 0..count {
        let timestamp = payload
            .get(cursor..cursor + 8)
            .ok_or("truncated death timestamp")?;
        let timestamp = i64::from_le_bytes(timestamp.try_into()?);
        cursor += 8;
        let length = usize::from(*payload.get(cursor).ok_or("missing death text length")?);
        cursor += 1;
        let text = std::str::from_utf8(
            payload
                .get(cursor..cursor + length)
                .ok_or("truncated death text")?,
        )?;
        cursor += length;
        deaths.push((timestamp, text.to_owned()));
    }
    if cursor != payload.len() {
        return Err("native death history has trailing bytes".into());
    }
    Ok(deaths)
}
async fn recent_player_deaths(
    client: &mut DevClientSession,
) -> TestResult<(Vec<(i64, String)>, u64)> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let result = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[wire::CharacterTab::RecentDeaths as u8, 0, 0, 2],
        )
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err("native RecentDeaths player request refused".into());
    }
    Ok((
        decode_companion_deaths(&result.payload)?,
        result.server_sequence,
    ))
}

#[cfg(test)]
mod companion_death_tests {
    use super::*;
    #[test]
    fn native_death_history_rejects_truncated_unbounded_and_wrong_tab_pages() -> TestResult {
        use oteryn_protocol_oteryn::cyclopedia_character::TabView;
        let encoded = TabView::RecentDeaths(vec![(42, "Died at Level 25".into())])
            .encode()
            .map_err(|error| format!("death page: {error:?}"))?;
        assert_eq!(
            decode_companion_deaths(&encoded)?,
            vec![(42, "Died at Level 25".into())]
        );
        for end in 0..encoded.len() {
            assert!(decode_companion_deaths(&encoded[..end]).is_err());
        }
        let mut trailing = encoded.clone();
        trailing.push(0);
        assert!(decode_companion_deaths(&trailing).is_err());
        assert!(decode_companion_deaths(&[2, 3, 0]).is_err());
        assert!(decode_companion_deaths(&[1, 0, 0]).is_err());
        assert!(decode_companion_deaths(&[2, 0, 0])?.is_empty());
        Ok(())
    }
}

const TILE_ITEM_ACTIONS: &[&str] = &[
    "buy-chameleon",
    "carried-disintegrate",
    "carried-movable-target",
    "player-drop-target",
    "chameleon-floor-refusal",
    "chameleon-creature-refusal",
    "chameleon-payment-appearance",
    "chameleon-fresh-admission",
    "disintegrate-floor-refusal",
    "disintegrate-payment-removal",
    "empty-tile-success",
    "removal-fresh-admission",
    "chameleon-natural-expiry",
    "expiry-fresh-admission",
];

async fn tile_item_row(clients: &SeamClients<'_>, world: &BundleWorld) {
    character_prep::declare_seeded(
        "C16d",
        "carried-runes,one-backpack",
        "no reachable vendor sells the Disintegrate runes, and the walk to a backpack seller leaves no time for the 200 s illusion to end; the player buys the Chameleon runes and casts every rune",
    );
    let mut row = Row::new("C16d", TILE_ITEM_ACTIONS);
    let watch = row.0.watch();
    let result: TestResult = async {
        let _row = watch.enter();
        let mut seeded = admit_with_runes(clients, 0xe0, "C16d").await?;
        player_logout(&mut seeded).await?;
        drop(seeded);
        let mut client = admit_in_town(clients, world, 0xe7, 1).await?;
        let mut completed = false;
        let result = watch
            .bound(
                Duration::from_secs(400),
                "C16d 400s journey deadline; required actions unproven",
                async {
                    let result = tile_items(&mut row, &mut client, clients, world).await;
                    completed = true;
                    result
                },
            )
            .await;
        if !completed {
            return result;
        }
        let cleanup = rune_cleanup(&mut client, world).await;
        if let Err(error) = &cleanup {
            evidence(&format!("E2EF5_GAP C16d cleanup: {error}"));
        }
        result?;
        cleanup
    }
    .await;
    row.finish(result);
}

fn tile_item_duration(spell: &crate::spell::SpellDefinition) -> TestResult<Duration> {
    let crate::spell::Execution::NativeProfile(profile) = &spell.execution else {
        return Err("C16d Chameleon native profile absent".into());
    };
    let parameters = &profile.spell()["execution"]["native_behavior"]["parameters"];
    if parameters["operation"] != "mimic_item" {
        return Err("C16d Chameleon item operation changed".into());
    }
    Ok(Duration::from_millis(
        parameters["duration_ms"]
            .as_u64()
            .filter(|ms| *ms > 0 && *ms <= 200_000)
            .ok_or("C16d unqualified item illusion lifetime")?,
    ))
}

// This API is the join snapshot, not the accumulated live map. Only call after
// admission or before any mutation. Mutation assertions use pushed frames below.
fn admission_tile_contents(
    client: &mut DevClientSession,
    at: ActorPosition,
) -> TestResult<Vec<(oteryn_protocol_oteryn::world_map::MapDefinition, u32, u32)>> {
    let snapshot = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("C16d native map snapshot absent")?;
    let tile = snapshot
        .tiles
        .iter()
        .find(|tile| tile.position == at)
        .filter(|tile| !tile.more)
        .ok_or("C16d target tile absent or truncated in native map")?;
    Ok(tile
        .items
        .iter()
        .map(|item| (item.definition, item.count, item.sub_type))
        .collect())
}

type TileItemContents = Vec<(oteryn_protocol_oteryn::world_map::MapDefinition, u32, u32)>;

async fn tile_item_frame(
    client: &mut DevClientSession,
    at: ActorPosition,
    reference: std::num::NonZeroU32,
    present: bool,
    after: u64,
) -> TestResult<(u64, TileItemContents)> {
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::WorldMap(delta) = event
                && delta.server_sequence > after
                && let Some(tile) = delta
                    .value
                    .tiles
                    .iter()
                    .find(|tile| tile.position == at && !tile.more)
                && tile
                    .items
                    .iter()
                    .any(|item| item.definition == MapDefinition::Item(reference))
                    == present
            {
                return Ok((
                    delta.server_sequence,
                    tile.items
                        .iter()
                        .map(|item| (item.definition, item.count, item.sub_type))
                        .collect(),
                ));
            }
        }
        if tokio::time::Instant::now() >= until {
            return Err(format!("C16d missing pushed target map frame: tile={at:?} definition={reference} present={present}").into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn tile_item_rejoin(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    tag: u8,
    quantities: &[(std::num::NonZeroU32, u64)],
) -> TestResult<u64> {
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C16d pre-logout vitals absent")?;
    let sequence = rune_rejoin(client, clients, tag, quantities).await?;
    if client
        .actor_vitals()
        .is_none_or(|after| after.mana != before.mana || after.soul != before.soul)
    {
        return Err("C16d fresh admission lost paid mana/soul".into());
    }
    Ok(sequence)
}

async fn tile_item_refusal(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
) -> TestResult<u64> {
    let inventory = client.inventory().cloned().ok_or("C16d inventory absent")?;
    let vitals = client.actor_vitals().copied().ok_or("C16d vitals absent")?;
    let appearance = own_look(client)?;
    let (reply, sequence) = rune_use(client, reference, Some(own_entity(client)?), None).await?;
    if reply != oteryn_protocol_oteryn::world_object::UseDisposition::TargetIllegal {
        return Err(
            format!("C16d Chameleon creature target expected TargetIllegal: {reply:?}").into(),
        );
    }
    level(client).await?;
    if client.inventory() != Some(&inventory)
        || paid_vitals(client, vitals)
        || own_look(client)? != appearance
    {
        return Err("C16d creature-target refusal changed inventory/vitals/appearance".into());
    }
    Ok(sequence)
}

/// An empty ground tile next to the actor, read from the current join map.
pub(super) fn empty_adjacent_tile(client: &mut DevClientSession) -> TestResult<ActorPosition> {
    let here = client.world_spatial().actor_position;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("C16d map absent")?;
    map.tiles
        .iter()
        .find(|tile| {
            let p = tile.position;
            p.floor == here.floor
                && p != here
                && p.x.abs_diff(here.x).max(p.y.abs_diff(here.y)) <= 1
                && tile.ground_speed > 0
                && !tile.more
                && tile.items.len() == 1
                && client
                    .world_entities()
                    .is_some_and(|entities| !entities.iter().any(|entity| entity.position == p))
        })
        .map(|tile| tile.position)
        .ok_or_else(|| {
            "C16d no fully visible adjacent empty ground tile for a player-dropped target".into()
        })
}

/// Drops one carried single item on `at`; returns the server sequence before the move.
pub(super) async fn drop_single_item(
    client: &mut DevClientSession,
    target_ref: std::num::NonZeroU32,
    at: ActorPosition,
) -> TestResult<u64> {
    let handle = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == target_ref && entry.count.get() == 1)
        })
        .map(|entry| entry.handle)
        .ok_or("C16d carried single backpack handle absent")?;
    client.take_events();
    let after = client.last_server_sequence();
    let moved = client
        .move_item(&oteryn_dev_client::ItemMoveIntent {
            source: handle,
            destination: oteryn_dev_client::ItemMoveDestination::Ground(
                oteryn_protocol_oteryn::item_view::WorldTilePosition {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
            ),
        })
        .await?;
    if moved.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved {
        return Err(format!("C16d ordinary backpack drop refused: {moved:?}").into());
    }
    Ok(after)
}

async fn tile_items(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let book = native_spell_book()?;
    let chameleon = book.rune(3178).ok_or("C16d Chameleon rune absent")?;
    let disintegrate = book.rune(3197).ok_or("C16d Disintegrate rune absent")?;
    let duration = tile_item_duration(chameleon)?;
    let baseline = own_binding(client)?.look;
    let (chameleon_ref, sequence) = acquire_rune(client, world, 3178).await?;
    row.pass("buy-chameleon", sequence);
    let (disintegrate_ref, sequence) = granted_rune(client, 3197).await?;
    row.pass("carried-disintegrate", sequence);
    // The player's own backpack, never a pre-existing map item whose disappearance could be
    // decay. Backpacks have no decay clock.
    let target_ref = provisioning::item_reference(&provisioning::item_index()?, 2854)?;
    if rune_quantity(client, target_ref)? == 0 {
        return Err("C16d fixture backpack not served".into());
    }
    row.pass("carried-movable-target", sequence);
    // Shop travel changes the live viewport; obtain a current join map before
    // choosing a tile. Session::world_map_snapshot exposes only that join map.
    let purchased = [
        (chameleon_ref, rune_quantity(client, chameleon_ref)?),
        (disintegrate_ref, rune_quantity(client, disintegrate_ref)?),
        (target_ref, rune_quantity(client, target_ref)?),
    ];
    tile_item_rejoin(client, clients, 0xe4, &purchased).await?;
    let at = empty_adjacent_tile(client)?;
    let underlying = admission_tile_contents(client, at)?;
    let target_count = rune_quantity(client, target_ref)?;
    let sequence = drop_single_item(client, target_ref, at).await?;
    let (sequence, placed) = tile_item_frame(client, at, target_ref, true, sequence).await?;
    level(client).await?;
    if rune_quantity(client, target_ref)?.checked_add(1) != Some(target_count)
        || placed.len() != underlying.len() + 1
        || !placed.starts_with(&underlying)
        || placed.last() != Some(&(MapDefinition::Item(target_ref), 1, 0))
    {
        return Err("C16d drop lacks exact carried debit and single backpack map addition".into());
    }
    row.pass("player-drop-target", sequence);
    row.pass(
        "chameleon-floor-refusal",
        illegal_floor(client, chameleon_ref).await?,
    );
    row.pass(
        "chameleon-creature-refusal",
        tile_item_refusal(client, chameleon_ref).await?,
    );
    spell_ready(client, chameleon).await?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C16d Chameleon vitals absent")?;
    let started = tokio::time::Instant::now();
    let (cast_sequence, chameleon_left) =
        cast_rune(client, chameleon, chameleon_ref, None, Some(at)).await?;
    let expected = Look::Item {
        definition_ref: target_ref.get(),
    };
    let mut appearance_sequence = 0;
    let mut messages = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while appearance_sequence <= cast_sequence || own_look(client)? != expected {
        pump(client, &mut appearance_sequence, &mut messages).await?;
        if tokio::time::Instant::now() >= until {
            return Err("C16d Chameleon cast lacks changed own-actor appearance frame".into());
        }
    }
    paid_rune(client, chameleon_ref, chameleon_left, before, chameleon).await?;
    let mut quantities = [
        (chameleon_ref, chameleon_left),
        (disintegrate_ref, rune_quantity(client, disintegrate_ref)?),
        (target_ref, target_count - 1),
    ];
    tile_item_rejoin(client, clients, 0xe1, &quantities).await?;
    let binding = own_binding(client)?;
    if binding.look != expected
        || binding.condition_revision == 0
        || admission_tile_contents(client, at)? != placed
    {
        return Err(
            "C16d fresh admission lost exact backpack appearance/condition or changed its target"
                .into(),
        );
    }
    row.pass("chameleon-payment-appearance", appearance_sequence);
    row.pass("chameleon-fresh-admission", served_sequence(client).await?);
    row.pass(
        "disintegrate-floor-refusal",
        illegal_floor(client, disintegrate_ref).await?,
    );
    spell_ready(client, disintegrate).await?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C16d Disintegrate vitals absent")?;
    let (cast_sequence, remaining) =
        cast_rune(client, disintegrate, disintegrate_ref, None, Some(at)).await?;
    let (sequence, removed) = tile_item_frame(client, at, target_ref, false, cast_sequence).await?;
    paid_rune(client, disintegrate_ref, remaining, before, disintegrate).await?;
    if removed != underlying {
        return Err("C16d Disintegrate removed or changed underlying protected ground".into());
    }
    row.pass("disintegrate-payment-removal", sequence);
    spell_ready(client, disintegrate).await?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C16d empty tile vitals absent")?;
    let (_, remaining) = cast_rune(client, disintegrate, disintegrate_ref, None, Some(at)).await?;
    let sequence = inventory_quantity(client, disintegrate_ref, remaining).await?;
    paid_rune(client, disintegrate_ref, remaining, before, disintegrate).await?;
    let empty_sequence = sequence;
    quantities[1].1 = remaining;
    tile_item_rejoin(client, clients, 0xe2, &quantities).await?;
    if admission_tile_contents(client, at)? != underlying || own_binding(client)?.look != expected {
        return Err(
            "C16d removal not durable or active item illusion lost after its source was destroyed"
                .into(),
        );
    }
    row.pass("empty-tile-success", empty_sequence);
    row.pass("removal-fresh-admission", served_sequence(client).await?);
    appearance_sequence = 0;
    while own_look(client)? != baseline || appearance_sequence == 0 {
        let expiry = started + duration + Duration::from_secs(10);
        verdict::Harness::global().bounded_wait(expiry, "c16d-illusion-expiry");
        if tokio::time::Instant::now() >= expiry {
            return Err("C16d Chameleon did not expire on real server clock".into());
        }
        pump(client, &mut appearance_sequence, &mut messages).await?;
    }
    if tokio::time::Instant::now() + Duration::from_secs(1) < started + duration {
        return Err("C16d item illusion expired before its authored lifetime".into());
    }
    let expiry_sequence = appearance_sequence;
    tile_item_rejoin(client, clients, 0xe3, &quantities).await?;
    if own_binding(client)?.look != baseline || admission_tile_contents(client, at)? != underlying {
        return Err(
            "C16d expired item illusion or destroyed backpack returned on fresh admission".into(),
        );
    }
    row.pass("chameleon-natural-expiry", expiry_sequence);
    row.pass("expiry-fresh-admission", served_sequence(client).await?);
    Ok(())
}

#[cfg(test)]
mod tile_item_tests {
    use super::*;
    #[test]
    fn every_tile_item_action_is_required_for_a_verdict() {
        for omitted in TILE_ITEM_ACTIONS {
            let mut row = Row::new("C16d", TILE_ITEM_ACTIONS);
            for action in TILE_ITEM_ACTIONS {
                if action != omitted {
                    row.pass(action, 1);
                }
            }
            assert!(!row.complete());
            row.pass(omitted, 2);
            assert!(row.complete());
        }
    }
    #[test]
    fn tile_item_verdict_rejects_invalid_receipts() {
        for (action, sequence) in [("buy-chameleon", 0), ("unknown", 1), ("buy-chameleon", 1)] {
            let mut row = Row::new("C16d", TILE_ITEM_ACTIONS);
            for required in TILE_ITEM_ACTIONS {
                row.pass(required, 1);
            }
            row.pass(action, sequence);
            assert!(!row.complete());
        }
    }
    #[test]
    fn item_illusion_uses_the_pinned_two_hundred_second_lifetime() -> TestResult {
        let book = native_spell_book()?;
        assert_eq!(
            tile_item_duration(book.rune(3178).ok_or("Chameleon absent")?)?,
            Duration::from_secs(200)
        );
        assert!(tile_item_duration(book.rune(3197).ok_or("Disintegrate absent")?).is_err());
        Ok(())
    }
}
