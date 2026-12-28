//! A03: representative casts by vocation, observer cues, and a paid gem reshape.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::{
    actor_spell::{SpellCastDisposition, SpellTarget},
    atelier::{self, v2},
    presentation::{PresentationEventKind, PresentationSource},
    world_object::UseDisposition,
};
use std::num::NonZeroU32;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut failures = Vec::new();
    let result = verdict::indexed_timeout(
        Duration::from_secs(445),
        verdict::observe(journey(clients, &mut failures)),
    )
    .await
    .unwrap_or_else(|_| Err("journey timed out".into()));
    record(&mut failures, "journey", result);
    let (status, detail) = if failures.is_empty() {
        (
            "PASS",
            "vocation-casts-observer-cues-and-gem-choice".to_owned(),
        )
    } else {
        ("FAIL", failures.join(";").replace(char::is_whitespace, "_"))
    };
    evidence(&format!(
        "e2e_all scenario=A03.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn record(failures: &mut Vec<String>, step: &str, result: TestResult) {
    match result {
        Ok(()) => evidence(&format!("A03_CHECK step={step} status=PASS")),
        Err(error) => {
            verdict::record_assertion(step);
            failures.push(format!("step={step},observed={error}"));
        }
    }
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let (result, detail, _, _) = fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("logout refused: {detail}").into());
    }
    Ok(())
}

async fn paid_cast(client: &mut DevClientSession, words: &str) -> TestResult<NonZeroU32> {
    let book = native_spell_book()?;
    let index = client_spell_journey::spell_index(book, words)?;
    let spell = book.indexed(index).ok_or("cast absent from source")?;
    let crate::spell::ManaCost::Fixed(cost) = spell.mana else {
        return Err("expected a fixed-cost heal".into());
    };
    let before = *client.actor_vitals().ok_or("caster vitals absent")?;
    let cast = client.cast_spell(index, SpellTarget::None, false).await?;
    if cast.status != CommandStatus::Accepted
        || cast.disposition != SpellCastDisposition::Cast
        || cast
            .actor_vitals_delta
            .as_ref()
            .is_none_or(|delta| Some(delta.value.mana) != before.mana.checked_sub(cost))
    {
        return Err(format!("{words}: expected paid cast costing {cost}, got {cast:?}").into());
    }
    Ok(index)
}

async fn vocation(
    clients: &SeamClients<'_>,
    account: &str,
    profile: &'static str,
    expected: crate::spell::Vocation,
    words: &str,
) -> TestResult {
    let identity = character_prep::dedicated_character(clients, account).await?;
    let clients = &identity.clients(clients);
    character_prep::declare_seeded(
        "A03.full",
        &format!("level 100 {profile}"),
        "exercise a common authored healing spell on the ordinary cast route",
    );
    character_prep::prepare_build(clients, 0, 100, profile).await?;
    let mut client = connect_character(clients, 0xad, 0).await?;
    let result: TestResult = async {
        let actual = full_e2ef5::current_vocation(&mut client).await?;
        let book = native_spell_book()?;
        let spell = book
            .spoken(words)
            .ok_or("healing spell absent from native book")?
            .spell;
        if actual != expected || !spell.vocations.contains(&expected) {
            return Err(format!("{words}: expected eligible {expected:?}, got {actual:?}").into());
        }
        paid_cast(&mut client, words).await?;
        Ok(())
    }
    .await;
    let closed = logout(&mut client).await;
    result?;
    closed
}

fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let view = client.world_entities().ok_or("entity view absent")?;
    view.iter()
        .find(|entry| &entry.entity.identity == view.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "own actor absent".into())
}

async fn move_observer(
    caster: &mut DevClientSession,
    observer: &mut DevClientSession,
    world: &BundleWorld,
    near: bool,
) -> TestResult {
    let source = tile(caster.world_spatial().actor_position)?;
    let start = tile(observer.world_spatial().actor_position)?;
    let goal = |at: TilePos| {
        if at.floor != source.floor || at == source {
            return false;
        }
        let x = i32::from(source.x) - i32::from(at.x);
        let y = i32::from(source.y) - i32::from(at.y);
        if near {
            x.abs().max(y.abs()) <= 2
        } else {
            // Reference view is [-8,9] × [-6,7], but SAY reaches only ±8 × ±6.
            // Stay on the visible east/south edge so the sight gate cannot mask a leak.
            ((-8..=9).contains(&x) && (-6..=7).contains(&y)) && (x == 9 || y == 7)
        }
    };
    let path = route_avoiding(world, start, goal, |at| at != source)
        .ok_or("no reachable observation tile")?;
    full_e2ef4::keep_alive(caster, walk(observer, world, &path)).await?;
    if !goal(tile(observer.world_spatial().actor_position)?) {
        return Err("observer did not reach the required range".into());
    }
    let entity = own(caster)?;
    character_prep::await_state(observer, "caster visible at observation tile", |peer, _| {
        peer.world_entities()?.get(&entity).map(|_| ())
    })
    .await
}

async fn sees(
    observer: &mut DevClientSession,
    predicate: impl Fn(PresentationEventKind) -> bool,
) -> TestResult<bool> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if observer.take_events().into_iter().any(|event| {
            matches!(event, SessionEvent::Presentation(delta) if delta.value.iter().any(|cue| predicate(cue.kind)))
        }) {
            return Ok(true);
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(false);
        }
        observer.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn words_range(
    caster: &mut DevClientSession,
    peer: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    move_observer(caster, peer, world, true).await?;
    peer.take_events();
    let index = paid_cast(caster, "exura").await?;
    let actor = own(caster)?;
    let is_words = |cue| matches!(cue, PresentationEventKind::SpellWords { caster, spell, .. } if caster == actor && spell == index.get());
    let book = native_spell_book()?;
    let spell = book
        .indexed(index)
        .ok_or("Light Healing absent from pinned book")?;
    let cooldown = spell
        .groups
        .iter()
        .map(|group| group.cooldown_micros)
        .chain([spell.cooldown_micros])
        .max()
        .ok_or("missing cooldown")?;
    let ready = tokio::time::Instant::now() + Duration::from_micros(cooldown);
    let nearby = sees(peer, is_words).await?;
    move_observer(caster, peer, world, false).await?;
    while tokio::time::Instant::now() < ready {
        caster.service_liveness(Duration::from_millis(50)).await?;
        peer.service_liveness(Duration::from_millis(50)).await?;
    }
    peer.take_events();
    paid_cast(caster, "exura").await?;
    let far = sees(peer, is_words).await?;
    if !nearby || far {
        return Err(format!("expected only nearby spell words, near={nearby} far={far}").into());
    }
    Ok(())
}

const HEAL_RUNE: u32 = 3152;

async fn rune_sound(
    caster: &mut DevClientSession,
    peer: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    move_observer(caster, peer, world, true).await?;
    let index = provisioning::item_index()?;
    let rune = provisioning::item_reference(&index, HEAL_RUNE)?;
    let actor = own(caster)?;
    let at = caster.world_spatial().actor_position;
    peer.take_events();
    let (outcome, _) = full_row_c06::use_rune(caster, rune, Some(actor)).await?;
    if outcome != UseDisposition::Committed {
        return Err(format!("Intense Healing Rune refused: {outcome:?}").into());
    }
    // The authored cast cue canary.sound:spell_or_rune has client ID 10.
    if !sees(peer, |cue| {
        matches!(cue, PresentationEventKind::Sound {
        position, cue_id: 10, source: PresentationSource::Others, ..
    } if position == at)
    })
    .await?
    {
        return Err("observer did not receive the rune cast sound at the caster's tile".into());
    }
    Ok(())
}

async fn observers(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    failures: &mut Vec<String>,
) -> TestResult {
    let (accounts, characters) = character_prep::dedicated_slots(
        clients,
        &[
            (1, "NODE_BOOT_C06_CASTER_ACCOUNT"),
            (0, "NODE_BOOT_C06_PEER_ACCOUNT"),
        ],
    )
    .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        "A03.full",
        "level 100 Sorcerer with magic level 4 and one Intense Healing Rune",
        "isolate the observer cues from earned levels and shop travel",
    );
    character_prep::prepare_build(clients, 1, 100, "c16c-sorcerer").await?;
    character_prep::place_released_character(
        clients,
        1,
        "A03.full",
        TOWN,
        "cast on the town floor",
    )
    .await?;
    let start = character_prep::nearby_start(world, TOWN, |at| is_logout_rest_tile(world, at))
        .ok_or("no nearby walkable protection tile")?;
    character_prep::place_released_character(
        clients,
        0,
        "A03.full",
        start,
        "observe on the same town floor",
    )
    .await?;
    let mut caster =
        character_prep::connect_world_with_items(clients, 0xae, &[(HEAL_RUNE, 1)]).await?;
    let mut peer = full_e2ef4::keep_alive(&mut caster, connect_character(clients, 0xaf, 0)).await?;
    let words = tokio::time::timeout(
        Duration::from_secs(38),
        words_range(&mut caster, &mut peer, world),
    )
    .await;
    record(
        failures,
        "spell-words-range",
        words.unwrap_or_else(|_| Err("word observation timed out".into())),
    );
    let rune = tokio::time::timeout(
        Duration::from_secs(38),
        rune_sound(&mut caster, &mut peer, world),
    )
    .await;
    record(
        failures,
        "observer-rune-sound",
        rune.unwrap_or_else(|_| Err("rune observation timed out".into())),
    );
    record(failures, "observer-logout", logout(&mut peer).await);
    record(failures, "caster-logout", logout(&mut caster).await);
    Ok(())
}

async fn board(
    client: &mut DevClientSession,
    command: u32,
    payload: &[u8],
) -> TestResult<(v2::AtelierReply, Option<v2::ReshapeOffer>)> {
    let reply = character_prep::command_unless_busy(
        client,
        v2::CAPABILITY_GEM_ATELIER_V2,
        command,
        payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Atelier command {command} refused: {reply:?}").into());
    }
    let result = v2::decode_choice_reply(&reply.payload)
        .map_err(|error| format!("Atelier command {command}: {error:?}"))?;
    if result.0.refused {
        return Err(format!("Atelier command {command} did not commit: {result:?}").into());
    }
    Ok(result)
}

async fn reshape_choice(
    client: &mut DevClientSession,
    family: &serde_json::Value,
    failures: &mut Vec<String>,
) -> TestResult {
    let query = v2::COMMAND_TYPE_ATELIER_V2_QUERY;
    let (initial, pending) = board(client, query, &[]).await?;
    if !initial.premium || !initial.in_temple || pending.is_some() {
        return Err(format!("expected premium, location permission and no preexisting offer: {initial:?}/{pending:?}").into());
    }
    let session = client.join_snapshot().game_session_id;
    let gem_id = full_row_p07::occurrence(session, 1);
    let reveal = atelier::encode_mutate(&atelier::MutateRequest {
        occurrence: gem_id,
        expected_revision: initial.revision,
        mutation: atelier::Mutation::Reveal { quality: 0 },
    })
    .map_err(|error| format!("reveal encode: {error:?}"))?;
    let (revealed, _) = board(client, v2::COMMAND_TYPE_ATELIER_V2_MUTATE, &reveal).await?;
    let gem = revealed
        .gems
        .iter()
        .find(|gem| gem.id == gem_id)
        .ok_or("revealed gem absent")?;
    let [old] = gem.modifiers.as_slice() else {
        return Err("lesser gem must have one modifier".into());
    };
    let pool = family["basic_mods_position_1"]
        .as_array()
        .ok_or("authored position-one pool absent")?;
    full_row_p07::wheel_action_ready(client).await?;
    let offer_id = full_row_p07::occurrence(session, 2);
    let request = v2::encode_reshape(&v2::ReshapeRequest {
        occurrence: offer_id,
        expected_revision: revealed.revision,
        gem: gem_id,
        position: 1,
    })
    .map_err(|error| format!("reshape encode: {error:?}"))?;
    let offer: TestResult<u16> = async {
        let (offered, pending) =
            board(client, v2::COMMAND_TYPE_ATELIER_V2_RESHAPE, &request).await?;
        let (queried, readback) = board(client, query, &[]).await?;
        let pending = pending.ok_or("reshape omitted the pending choice")?;
        if pending.id != offer_id
            || pending.gem != gem_id
            || pending.position != 1
            || pending.current != *old
            || pending.draw == *old
            || !pool
                .iter()
                .any(|row| row.as_u64() == Some(u64::from(pending.draw)))
            || offered.gems != revealed.gems
            || queried.gems != revealed.gems
            || readback != Some(pending)
        {
            return Err(format!(
                "invalid offer or gem changed before accepting: {pending:?} readback={readback:?}"
            )
            .into());
        }
        Ok(pending.draw)
    }
    .await;
    let expected = offer.as_ref().ok().copied();
    record(failures, "gem-reshape-offer", offer.map(|_| ()));

    let resolve = async {
        // This action uses the occurrence set by the player. The previous, validated
        // offer supplies the random modifier the player explicitly chose.
        let request = v2::encode_resolve(v2::ResolveReshape {
            offer: offer_id,
            take: true,
        });
        let reply = character_prep::command_unless_busy(
            client,
            v2::CAPABILITY_GEM_RESHAPE_CHOICE,
            v2::COMMAND_TYPE_RESOLVE_RESHAPE,
            &request,
        )
        .await;
        let (after, pending) = board(client, query, &[]).await?;
        let reply = reply?;
        // Resolve has a one-byte semantic outcome: zero means applied.
        if reply.status != CommandStatus::Accepted || reply.payload != [0] {
            return Err(format!("reshape choice refused: {reply:?}").into());
        }
        let mut chosen = gem.clone();
        chosen.modifiers[0] =
            expected.ok_or("no verified offer to compare with the resolved gem")?;
        if pending.is_some() || !after.gems.contains(&chosen) {
            return Err(format!(
                "expected {chosen:?} and no pending choice, got {:?}/{pending:?}",
                after.gems
            )
            .into());
        }
        Ok(())
    }
    .await;
    record(failures, "gem-reshape-resolve", resolve);
    Ok(())
}

async fn reshape(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    failures: &mut Vec<String>,
) -> TestResult {
    use oteryn_gameplay_progression::{atelier::reshape, wheel_gem_data::WheelGemData};
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_P07_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let data = WheelGemData::embedded()?;
    let family = &data.gems()["vocations"]["sorcerer"];
    let gem = character_prep::item_id(
        family["gem_family"]["items"]["lesser"]
            .as_str()
            .ok_or("lesser gem absent from pinned content")?,
    )?;
    let reveal = data.gems()["catalogue"]["atelier"]["fees"]["reveal"]["lesser"]
        .as_u64()
        .ok_or("reveal fee absent")?;
    let (fee, _, fragments) = reshape::cost(1).ok_or("position-one reshape fee absent")?;
    // A crystal coin is worth 10,000 gold. Reserve the NPC's promotion fee as well.
    let gold = reveal + fee + oteryn_gameplay_progression::promotion::PROMOTION_PRICE;
    let coins = u32::try_from(gold.div_ceil(10_000))?;
    character_prep::declare_seeded(
        "A03.full",
        "level 100 Sorcerer, premium, one lesser gem, basic fragments and crystal coins",
        "fund the first paid reshape and its promotion prerequisite",
    );
    character_prep::prepare_build(clients, 0, 100, "g23").await?;
    let mut seed = connect_character(clients, 0xb0, 0).await?;
    character_prep::grant_premium(&seed).await?;
    character_prep::grant_items(&seed, &[(gem, 1), (46625, fragments), (3043, coins)]).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    let seed = connect_character(clients, 0xb1, 0).await?;
    let mut client = if full_row_p20::promotion_for(clients, &clients.characters[0])
        .await?
        .is_some()
    {
        seed
    } else {
        full_row_g23::purchase_promotion(seed, clients, world, npcs).await?
    };
    let result = reshape_choice(&mut client, family, failures).await;
    let closed = logout(&mut client).await;
    result?;
    closed
}

async fn journey(clients: &SeamClients<'_>, failures: &mut Vec<String>) -> TestResult {
    use crate::spell::Vocation;
    for (step, account, profile, class, words) in [
        (
            "cast-sorcerer",
            "NODE_BOOT_C19B_SORCERER_ACCOUNT",
            "sorcerer",
            Vocation::Sorcerer,
            "exura",
        ),
        (
            "cast-druid",
            "NODE_BOOT_C19B_DRUID_ACCOUNT",
            "druid",
            Vocation::Druid,
            "exura",
        ),
        (
            "cast-paladin",
            "NODE_BOOT_C19B_PALADIN_ACCOUNT",
            "paladin",
            Vocation::Paladin,
            "exura",
        ),
        (
            "cast-knight",
            "NODE_BOOT_C19B_KNIGHT_ACCOUNT",
            "knight",
            Vocation::Knight,
            "exura infir ico",
        ),
        (
            "cast-monk",
            "NODE_BOOT_C19B_MONK_ACCOUNT",
            "monk",
            Vocation::Monk,
            "exura",
        ),
    ] {
        let result = tokio::time::timeout(
            Duration::from_secs(29),
            vocation(clients, account, profile, class, words),
        )
        .await;
        record(
            failures,
            step,
            result.unwrap_or_else(|_| Err("vocation cast timed out".into())),
        );
    }
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let result = tokio::time::timeout(
        Duration::from_secs(140),
        observers(clients, world, failures),
    )
    .await;
    record(
        failures,
        "observer-journey",
        result.unwrap_or_else(|_| Err("observer journey timed out".into())),
    );
    let result = tokio::time::timeout(
        Duration::from_secs(145),
        reshape(clients, world, &metadata.npcs, failures),
    )
    .await;
    record(
        failures,
        "gem-reshape-journey",
        result.unwrap_or_else(|_| Err("reshape journey timed out".into())),
    );
    Ok(())
}
