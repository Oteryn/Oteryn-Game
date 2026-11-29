//! S13c client replay capture, and the shared party-spell observation S13a and S13b reuse. Two
//! admitted characters (caster Character one, member Character zero) form a party; the caster
//! first casts its vocation's party spell while still solo (the party gate refusal), then casts it
//! inside the party (a mana delta and a condition on both members), queries PARTY EFFECTS on both
//! sockets, and casts again during the cooldown (a refusal). The raw PARTY EFFECTS payloads are
//! written byte for byte (`s13c-caster-effects.bin`, `s13c-member-effects.bin`); the observed cast
//! outcomes and vitals go to `s13c-expected.txt`. The journey runs once per process; S13a and S13b
//! read its observation instead of repeating the party formation.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{actor_spell as casts, party as parties, party_effects};
use tokio::sync::OnceCell;

pub(super) struct Observed {
    pub(super) words: &'static str,
    pub(super) slot: usize,
    pub(super) solo_disposition: casts::SpellCastDisposition,
    pub(super) solo_status: CommandStatus,
    pub(super) mana_before: u32,
    pub(super) mana_after: u32,
    pub(super) vitals_before: String,
    pub(super) vitals_after: String,
    pub(super) caster_effects: Vec<u8>,
    pub(super) member_effects: Vec<u8>,
    pub(super) refusal_disposition: casts::SpellCastDisposition,
    pub(super) refusal_status: CommandStatus,
}

static OBSERVED: OnceCell<Result<Observed, String>> = OnceCell::const_new();

fn vitals_line(vitals: &oteryn_protocol_oteryn::actor_spell::ActorVitals) -> String {
    format!(
        "{} {} {} {} {} {} {}",
        vitals.health,
        vitals.max_health,
        vitals.mana,
        vitals.max_mana,
        vitals.soul,
        vitals.harmony,
        u8::from(vitals.serene)
    )
}

pub(super) fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!("S13_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"));
    }
}

async fn party(
    client: &mut DevClientSession,
    intent: Option<parties::PartyIntent>,
) -> TestResult<parties::PartyResult> {
    let (kind, payload) = match intent {
        Some(value) => (
            parties::COMMAND_TYPE_PARTY_INTENT,
            parties::encode_party_intent(value).map_err(|e| format!("party encode: {e:?}"))?,
        ),
        None => (parties::COMMAND_TYPE_PARTY_QUERY, Vec::new()),
    };
    let reply = client
        .session_mut()
        .gated_command(parties::CAPABILITY_PARTY_V1, kind, &payload)
        .await?;
    let state =
        parties::decode_party_result(&reply.payload).map_err(|e| format!("party decode: {e:?}"))?;
    if reply.status != CommandStatus::Accepted || state.disposition != parties::PartyDisposition::Ok
    {
        return Err(format!("step=party status={:?} disposition={:?}", reply.status, state.disposition).into());
    }
    Ok(state)
}

async fn effects(client: &mut DevClientSession) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(
            party_effects::CAPABILITY_PARTY_EFFECTS_V1,
            party_effects::COMMAND_TYPE_PARTY_EFFECTS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || party_effects::PartyEffects::decode(&reply.payload).is_none()
    {
        return Err(format!("step=effects status={:?} malformed", reply.status).into());
    }
    Ok(reply.payload)
}

fn own_ref(
    client: &DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::world_spatial_entities::EntityRef> {
    let entities = client.world_entities().ok_or("own entities absent")?;
    entities
        .iter()
        .find(|e| e.entity.identity == *entities.own_identity())
        .map(|e| e.entity)
        .ok_or_else(|| "own entity absent".into())
}

fn spell_index(words: &str) -> TestResult<std::num::NonZeroU32> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let input = crate::content::native_gameplay::NativeGameplayInput::from_manifest(
        &root.join("content/spells.manifest.json"),
    )?;
    let catalog =
        crate::spell::executable_catalog::compile(&input.catalog.bytes, &input.catalog.sha256)?;
    let selected = crate::spell::executable_catalog::compile_source_selection(
        &input.source_selection.bytes,
        &input.source_selection.sha256,
        &catalog,
    )?;
    let book = catalog.into_spell_book_with_selections(&selected)?;
    let key = &book
        .spoken(words)
        .ok_or_else(|| format!("compiled spell missing: {words}"))?
        .spell
        .key;
    (1..=book.source_len())
        .filter_map(|n| u32::try_from(n).ok().and_then(std::num::NonZeroU32::new))
        .find(|n| book.indexed(*n).is_some_and(|s| &s.key == key))
        .ok_or_else(|| format!("compiled spell has no index: {words}").into())
}

pub(super) async fn flow(clients: &SeamClients<'_>) -> TestResult<Observed> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut caster = connect_character(clients, 0x65, 1).await?;
    let mut peer = connect_character(clients, 0x66, 0).await?;
    for client in [&mut caster, &mut peer] {
        if !party(client, None).await?.members.is_empty() {
            party(client, Some(parties::PartyIntent::Leave)).await?;
            if !party(client, None).await?.members.is_empty() {
                return Err("step=setup party roster remains populated after Leave".into());
            }
        }
    }
    use crate::spell::Vocation;
    let vocation = full_e2ef5::current_vocation(&mut caster).await?;
    let (words, slot) = match vocation {
        Vocation::Knight | Vocation::EliteKnight => ("utito mas sio", 0),
        Vocation::Paladin | Vocation::RoyalPaladin => ("utamo mas sio", 1),
        Vocation::Sorcerer | Vocation::MasterSorcerer => ("utori mas sio", 2),
        Vocation::Druid | Vocation::ElderDruid => ("utura mas sio", 3),
        Vocation::Monk | Vocation::ExaltedMonk => ("utevo mas sio", 4),
        _ => return Err(format!("step=vocation {vocation:?} has no party spell").into()),
    };
    let index = spell_index(words)?;

    // The party gate: the same spell cast while solo must not be cast.
    let vitals = caster.actor_vitals().copied().ok_or("caster vitals absent")?;
    let solo = caster.cast_spell(index, casts::SpellTarget::None, false).await?;
    if solo.disposition == casts::SpellCastDisposition::Cast
        || caster.actor_vitals().copied() != Some(vitals)
    {
        return Err(format!("step=solo-gate observed {solo:?}, expected a refusal without a vitals change").into());
    }

    let caster_start = tile(caster.world_spatial().actor_position)?;
    let peer_start = tile(peer.world_spatial().actor_position)?;
    let path = route(world, caster_start, |at| {
        at != peer_start
            && at.floor == peer_start.floor
            && at.x.abs_diff(peer_start.x).max(at.y.abs_diff(peer_start.y)) <= 1
    })
    .ok_or("step=walk no route beside the member")?;
    full_e2ef7::party_walk(&mut caster, Some(&mut peer), world, &path).await?;
    caster.service_liveness(Duration::from_millis(100)).await?;
    peer.service_liveness(Duration::from_millis(100)).await?;
    party(&mut caster, Some(parties::PartyIntent::Invite(own_ref(&peer)?))).await?;
    let invitations = party(&mut peer, None).await?.invitations;
    let [invitation] = invitations.as_slice() else {
        return Err(format!("step=invite expected one invitation, got {invitations:?}").into());
    };
    let caster_ref = own_ref(&caster)?;
    let inviter_name = peer.world_entities()
        .and_then(|view| view.iter().find(|entry| entry.entity == caster_ref))
        .and_then(|entry| entry.display_name)
        .ok_or("step=invite caster has no exact visible identity and name")?;
    if invitation.handle == 0 || invitation.name != inviter_name.as_str().map_err(|error| format!("step=invite invalid caster name: {error:?}"))? {
        return Err(format!("step=invite wrong inviter: {invitation:?}").into());
    }
    party(&mut peer, Some(parties::PartyIntent::Accept(invitation.handle))).await?;
    let peer_ref = own_ref(&peer)?;
    for client in [&mut caster, &mut peer] {
        let roster = party(client, None).await?;
        if roster.members.len() != 2 || !roster.invitations.is_empty() {
            return Err(format!("step=accept wrong roster: {roster:?}").into());
        }
        for (expected, leader) in [(caster_ref, true), (peer_ref, false)] {
            if roster.members.iter().filter(|member| {
                member.leader == leader && member.list.first().is_some_and(|entry|
                    entry.entity.identity == expected.identity && !entry.summon)
            }).count() != 1 {
                return Err(format!("step=accept missing exact member {expected:?}: {roster:?}").into());
            }
        }
    }

    let before = caster.actor_vitals().copied().ok_or("caster vitals absent")?;
    let cast = caster.cast_spell(index, casts::SpellTarget::None, false).await?;
    let after = caster.actor_vitals().copied().ok_or("caster vitals lost")?;
    if cast.disposition != casts::SpellCastDisposition::Cast || after.mana >= before.mana {
        return Err(format!("step=cast observed {cast:?} before={before:?} after={after:?}").into());
    }
    let caster_effects = effects(&mut caster).await?;
    let member_effects = effects(&mut peer).await?;
    let refused_vitals = caster.actor_vitals().copied();
    let refused = caster.cast_spell(index, casts::SpellTarget::None, false).await?;
    if refused.disposition != casts::SpellCastDisposition::CoolingDown
        || caster.actor_vitals().copied() != refused_vitals
    {
        return Err(format!("step=cooldown observed {refused:?}").into());
    }
    party(&mut peer, Some(parties::PartyIntent::Leave)).await?;
    if !party(&mut peer, None).await?.members.is_empty() {
        return Err("step=leave departing member still has a roster".into());
    }
    let remaining = party(&mut caster, None).await?;
    if remaining.members.len() > 1 || remaining.members.iter().any(|member|
        !member.leader || !member.list.first().is_some_and(|entry| entry.entity.identity == caster_ref.identity))
    {
        return Err(format!("step=leave wrong remaining roster: {remaining:?}").into());
    }
    if !remaining.members.is_empty() {
        party(&mut caster, Some(parties::PartyIntent::Leave)).await?;
    }
    let mut saved = Vec::with_capacity(2);
    for client in [&mut peer, &mut caster] {
        if !party(client, None).await?.members.is_empty() {
            return Err("step=logout nonempty post-leave roster".into());
        }
        saved.push((
            client.join_snapshot().game_session_id,
            *client.actor_vitals().ok_or("step=logout missing saved vitals")?,
        ));
        let outcome = client.session_mut().logout().await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        {
            return Err(format!("step=logout expected Accepted on first request, got {outcome:?}").into());
        }
    }
    drop(peer);
    drop(caster);
    for (index, (previous, vitals)) in saved.into_iter().enumerate() {
        let mut client = connect_character(clients, 0x67 + u8::try_from(index)?, index).await?;
        if client.join_snapshot().game_session_id == previous
            || client.actor_vitals() != Some(&vitals)
            || !party(&mut client, None).await?.members.is_empty()
        {
            return Err(format!("step=relog wrong persisted vitals/party for slot {index}").into());
        }
        let outcome = client.session_mut().logout().await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        {
            return Err(format!("step=relog logout refused: {outcome:?}").into());
        }
    }
    Ok(Observed {
        words,
        slot,
        solo_disposition: solo.disposition,
        solo_status: solo.status,
        mana_before: before.mana,
        mana_after: after.mana,
        vitals_before: vitals_line(&before),
        vitals_after: vitals_line(&after),
        caster_effects,
        member_effects,
        refusal_disposition: refused.disposition,
        refusal_status: refused.status,
    })
}

/// The shared observation, computed at most once per process.
pub(super) async fn observed(clients: &SeamClients<'_>) -> &'static Result<Observed, String> {
    let result = OBSERVED
        .get_or_init(|| async {
            match verdict::indexed_timeout(Duration::from_secs(420), flow(clients)).await {
                Ok(Ok(value)) => Ok(value),
                Ok(Err(error)) => Err(error.to_string().replace(' ', "_")),
                Err(_) => Err("timeout".to_owned()),
            }
        })
        .await;
    if result.is_err() {
        verdict::Harness::global().shared_failure("S13-party-observation");
    }
    result
}

pub(super) fn report(row: &str, observed: &Result<Observed, String>, detail: impl FnOnce(&Observed) -> String) {
    match observed {
        Ok(value) => evidence(&format!(
            "e2e_all scenario={row}.client status=CAPTURED evidence={}",
            detail(value)
        )),
        Err(error) => evidence(&format!(
            "e2e_all scenario={row}.client status=FAIL evidence={error}"
        )),
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        return;
    }
    let observed = observed(clients).await;
    if let Ok(value) = observed {
        capture("s13c-caster-effects.bin", &value.caster_effects);
        capture("s13c-member-effects.bin", &value.member_effects);
        capture(
            "s13c-expected.txt",
            format!("slot={}\nwords={}\n", value.slot, value.words).as_bytes(),
        );
    }
    report("S13c", observed, |value| {
        format!("slot={} words={}", value.slot, value.words)
    });
}
