//! W01c captures the original server envelope for the live damage delta.
use super::full_row_w01c::{ENCOUNTER, adjacent_spiders, walk_to};
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::analyser::{
    AnalyserDamageSource, AnalyserFact, AttributedFact, CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::{actor_spell, decode_wire_envelope};
use sha2::{Digest, Sha256};
use std::io::Write;

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    let result =
        std::fs::File::create_new(root.join(name)).and_then(|mut file| file.write_all(bytes));
    result.map_err(|error| format!("W01c client capture: {name}: {error}"))?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IncomingDamage {
    Melee { attacker: EntityRef, amount: u32 },
    Poison { amount: u32 },
}

impl IncomingDamage {
    fn amount(self) -> u32 {
        match self {
            Self::Melee { amount, .. } | Self::Poison { amount } => amount,
        }
    }
}

fn incoming_damage(
    fact: &AttributedFact,
    spiders: &[EntityRef],
) -> TestResult<Option<IncomingDamage>> {
    let AnalyserFact::DamageInput {
        value,
        element,
        source,
    } = &fact.fact
    else {
        return Ok(None);
    };
    let amount = value.get();
    match (element, source, fact.attacker) {
        (DamageElement::Physical, AnalyserDamageSource::Creature(_), Some(attacker))
            if amount <= 20 && spiders.contains(&attacker) =>
        {
            Ok(Some(IncomingDamage::Melee { attacker, amount }))
        }
        // The native poison tick projects a creature source without a live attacker.
        // Global Poison Spider poison deals at most two damage per tick.
        (DamageElement::Earth, AnalyserDamageSource::Creature(None), None) if amount <= 2 => {
            Ok(Some(IncomingDamage::Poison { amount }))
        }
        _ => Err(format!("W01c unexpected incoming damage: {fact:?}").into()),
    }
}

fn verify_relog<T: Eq, P: Eq, V: Eq>(
    original: T,
    admitted: T,
    position: P,
    observed_position: P,
    saved: V,
    observed: Option<V>,
) -> TestResult {
    if admitted == original || observed_position != position || observed != Some(saved) {
        return Err("W01c relog did not restore the exact saved position and vitals".into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let capture_root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("W01c client capture: E2E_ALL_CAPTURE_DIR missing")?;
    let capture_root = Path::new(&capture_root);
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_world(clients, 0x0d).await?;
    if !metadata.spawns.sources.iter().any(|source| {
        source.floor == ENCOUNTER.floor
            && source.points.iter().any(|point| {
                point
                    .x
                    .abs_diff(ENCOUNTER.x)
                    .max(point.y.abs_diff(ENCOUNTER.y))
                    == 1
                    && metadata
                        .spawns
                        .creatures
                        .get(point.creature as usize)
                        .is_some_and(|creature| creature.key == "oteryn:creature.poison_spider")
            })
    }) {
        return Err("W01c fixed encounter has no authored adjacent spider spawn".into());
    }
    walk_to(&mut client, world, ENCOUNTER).await?;
    let spiders = adjacent_spiders(&client)?;
    let damage = observe_damage(&mut client, &spiders).await?;
    let before = damage.before;
    let session_id = client.join_snapshot().game_session_id;

    // Release the character through the normal logout path. Dropping the
    // session at the encounter leaves the fixture held by combat loss/grace.
    walk_to(&mut client, world, TOWN).await?;
    let first_session = client.join_snapshot().game_session_id;
    let position = client.world_spatial().actor_position;
    let saved = *client
        .actor_vitals()
        .ok_or("W01c pre-logout vitals absent")?;
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(LogoutResult::Accepted) {
        return Err(format!("W01c client capture: town logout refused: {logout:?}").into());
    }

    if saved.health == 0
        || saved.health >= before.health
        || !logout_preserved_vitals(saved, client.actor_vitals().copied())
        || client.world_spatial().actor_position != position
    {
        return Err("W01c logout did not preserve a damaged actor at town".into());
    }
    drop(client);
    let mut client = connect_world(clients, 0x0e).await?;
    verify_relog(
        first_session,
        client.join_snapshot().game_session_id,
        position,
        client.world_spatial().actor_position,
        saved,
        client.actor_vitals().copied(),
    )?;
    evidence(&format!(
        "W01C_CLIENT_RELOG position={position:?} vitals={saved:?}"
    ));
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(LogoutResult::Accepted) {
        return Err(format!("W01c client cleanup logout refused: {logout:?}").into());
    }

    write_capture(capture_root, session_id.as_bytes(), damage)
}

pub(super) struct DamageCapture {
    frame: Vec<u8>,
    pub(super) before: actor_spell::ActorVitals,
    pub(super) damaged: actor_spell::ActorVitals,
    revision: u64,
    previous_sequence: u64,
}

fn damage_matches(
    vitals_sequence: u64,
    hit_sequence: u64,
    before: u32,
    after: u32,
    amount: u32,
) -> bool {
    // Vitals refresh and analyser delivery are scheduled independently on the same wire.
    vitals_sequence.abs_diff(hit_sequence) == 1 && before.checked_sub(amount) == Some(after)
}

fn logout_preserved_vitals(
    saved: actor_spell::ActorVitals,
    observed: Option<actor_spell::ActorVitals>,
) -> bool {
    observed == Some(saved)
}

fn reject_uncaptured_damage(
    events: &[SessionEvent],
    mut health: u32,
    captured_sequence: Option<u64>,
    during_cancel: bool,
) -> TestResult<u32> {
    for event in events {
        match event {
            SessionEvent::ActorVitals(delta) => {
                if delta.value.health < health && captured_sequence != Some(delta.server_sequence) {
                    return Err(format!(
                        "W01c uncaptured damage at sequence {}: HP {health} -> {}",
                        delta.server_sequence, delta.value.health
                    )
                    .into());
                }
                health = delta.value.health;
            }
            SessionEvent::AnalyserAttributedFacts(delta) if during_cancel => {
                if delta
                    .value
                    .iter()
                    .any(|fact| matches!(fact.fact, AnalyserFact::DamageInput { .. }))
                {
                    return Err(format!(
                        "W01c damage attribution during attack cancel at sequence {}",
                        delta.server_sequence
                    )
                    .into());
                }
            }
            SessionEvent::GatedSnapshotReplaced(_) => {
                return Err("W01c encounter snapshot replaced during damage observation".into());
            }
            _ => {}
        }
    }
    Ok(health)
}

fn update_spider_position(
    positions: &mut Vec<(EntityRef, ActorPosition)>,
    id: EntityRef,
    position: Option<ActorPosition>,
) {
    positions.retain(|(tracked, _)| *tracked != id);
    if let Some(position) = position {
        positions.push((id, position));
    }
}

fn melee_adjacent(actor: ActorPosition, attacker: Option<ActorPosition>) -> bool {
    attacker.is_some_and(|attacker| {
        actor.floor == attacker.floor
            && actor
                .x
                .abs_diff(attacker.x)
                .max(actor.y.abs_diff(attacker.y))
                == 1
    })
}

pub(super) async fn observe_damage(
    client: &mut DevClientSession,
    spiders: &[EntityRef],
) -> TestResult<DamageCapture> {
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err("W01c missing hit attribution capability".into());
    }
    let initial_health = client
        .actor_vitals()
        .ok_or("W01c encounter vitals absent")?
        .health;
    let cancel = client.session_mut().attack_target(None).await?;
    if cancel.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W01c client capture: attack-cancel refused: {cancel:?}").into());
    }
    let mut health = reject_uncaptured_damage(&client.take_events(), initial_health, None, true)?;
    if client.actor_vitals().map(|vitals| vitals.health) != Some(health) {
        return Err("W01c attack cancel changed HP without a captured delta".into());
    }
    let mut actor = client.world_spatial().actor_position;
    let mut positions = client
        .world_entities()
        .ok_or("W01c encounter entities absent")?
        .iter()
        .filter(|entity| spiders.contains(&entity.entity))
        .map(|entity| (entity.entity, entity.position))
        .collect::<Vec<_>>();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    let mut captured = None;
    let mut hit = None;
    loop {
        if captured.is_none() {
            client
                .session_mut()
                .capture_vitals_damage(
                    Duration::from_millis(50),
                    |frame, before, after, revision, sequence| {
                        captured = Some(DamageCapture {
                            frame: frame.to_vec(),
                            before: *before,
                            damaged: *after,
                            revision,
                            previous_sequence: sequence,
                        });
                    },
                )
                .await?;
        } else {
            client.service_liveness(Duration::from_millis(50)).await?;
        }
        let events = client.take_events();
        let captured_sequence = captured
            .as_ref()
            .map(|capture| {
                decode_wire_envelope(&capture.frame).map(|envelope| envelope.server_sequence())
            })
            .transpose()?;
        // Keep the original command barrier strict, then account for every HP decrease
        // while following the position updates in their wire order.
        health = reject_uncaptured_damage(&events, health, captured_sequence, false)?;
        for event in events {
            match event {
                SessionEvent::WorldSpatialEntities(delta) => {
                    actor = delta.value.actor_position;
                    for id in delta.value.leave {
                        update_spider_position(&mut positions, id, None);
                    }
                    for entity in delta.value.enter.into_iter().chain(delta.value.update) {
                        if spiders.contains(&entity.entity) {
                            update_spider_position(
                                &mut positions,
                                entity.entity,
                                Some(entity.position),
                            );
                        }
                    }
                }
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    for fact in delta.value {
                        if let Some(damage) = incoming_damage(&fact, spiders)? {
                            if let IncomingDamage::Melee { attacker, .. } = damage
                                && !melee_adjacent(
                                    actor,
                                    positions
                                        .iter()
                                        .find(|(id, _)| *id == attacker)
                                        .map(|(_, position)| *position),
                                )
                            {
                                return Err(format!("W01c attacker {attacker:?} was outside melee range at sequence {}", delta.server_sequence).into());
                            }
                            if hit.replace((delta.server_sequence, damage)).is_some() {
                                return Err("W01c ambiguous damage attribution".into());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let (Some(capture), Some((hit_sequence, damage))) = (&captured, hit) {
            let amount = damage.amount();
            let vitals_sequence = decode_wire_envelope(&capture.frame)?.server_sequence();
            if !damage_matches(
                vitals_sequence,
                hit_sequence,
                capture.before.health,
                capture.damaged.health,
                amount,
            ) {
                return Err(format!("W01c unrelated damage: vitals sequence={vitals_sequence} hit sequence={hit_sequence} amount={amount} HP {} -> {}", capture.before.health, capture.damaged.health).into());
            }
            match damage {
                IncomingDamage::Melee { attacker, .. } => {
                    evidence(&format!(
                        "W01C_MELEE vitals_sequence={vitals_sequence} attribution_sequence={hit_sequence} attacker={attacker:?} amount={amount}"
                    ));
                    return captured.ok_or("W01c damage capture missing".into());
                }
                IncomingDamage::Poison { .. } => {
                    evidence(&format!(
                        "W01C_POISON vitals_sequence={vitals_sequence} attribution_sequence={hit_sequence} amount={amount}"
                    ));
                    // Consume this verified poison pair. The original deadline still
                    // applies and only the physical melee pair can return a capture.
                    captured = None;
                    hit = None;
                }
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("W01c client capture: no spider damage delta in 45s".into());
        }
    }
}

pub(super) fn write_capture(
    capture_root: &Path,
    session_id: &[u8; 16],
    damage: DamageCapture,
) -> TestResult<String> {
    let DamageCapture {
        frame,
        before,
        damaged,
        revision,
        previous_sequence,
    } = damage;
    let generation = decode_wire_envelope(&frame)?.connection_generation();
    let session = uuid_text(session_id);
    let frame = [session_id.as_slice(), frame.as_slice()].concat();
    capture(capture_root, "w01c-vitals.bin", &frame)?;
    let checkpoint = actor_spell::encode_actor_vitals(&before)
        .map_err(|error| format!("encode prior vitals: {error:?}"))?;
    let checkpoint = [session_id.as_slice(), checkpoint.as_slice()].concat();
    capture(capture_root, "w01c-before.bin", &checkpoint)?;
    let frame_sha = sha256_hex(&frame);
    let checkpoint_sha = sha256_hex(&checkpoint);
    let expected = format!(
        "session={session}\nframe_sha256={frame_sha}\ncheckpoint_sha256={checkpoint_sha}\ngeneration={generation}\nprevious_sequence={previous_sequence}\nrevision={revision}\nhealth_before={}\nhealth={}\nmax_health={}\nmana={}\nmax_mana={}\nsoul={}\n",
        before.health,
        damaged.health,
        damaged.max_health,
        damaged.mana,
        damaged.max_mana,
        damaged.soul
    );
    capture(capture_root, "w01c-expected.txt", expected.as_bytes())?;
    Ok(expected)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    // Include both live town traversals and the bounded damage observation.
    match verdict::indexed_timeout(Duration::from_secs(540), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=W01c.client status=CAPTURED evidence={:?}",
            expected.replace('\n', ";")
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W01c.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W01c.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_vitals(health: u32, mana: u32) -> actor_spell::ActorVitals {
        actor_spell::ActorVitals {
            health,
            max_health: 150,
            mana,
            max_mana: 55,
            soul: 100,
            harmony: 0,
            serene: false,
        }
    }

    #[test]
    fn logout_rejects_hp_and_mana_mutations_even_when_the_new_baseline_would_relog() {
        let saved = test_vitals(117, 55);
        for changed in [test_vitals(116, 55), test_vitals(117, 54)] {
            assert!(verify_relog(1, 2, 3, 3, changed, Some(changed)).is_ok());
            assert!(!logout_preserved_vitals(saved, Some(changed)));
        }
        assert!(logout_preserved_vitals(saved, Some(saved)));
    }

    #[test]
    fn cancel_damage_and_additional_uncaptured_hp_loss_fail_closed() -> TestResult {
        let damage = SessionEvent::AnalyserAttributedFacts(oteryn_dev_client::AppliedDelta {
            server_sequence: 10,
            base_revision: 1,
            new_revision: 2,
            value: vec![AttributedFact {
                attacker: None,
                fact: AnalyserFact::DamageInput {
                    value: std::num::NonZeroU32::new(6).ok_or("zero test damage")?,
                    element: DamageElement::Physical,
                    source: AnalyserDamageSource::Creature(None),
                },
            }],
        });
        let vitals = |sequence, health| {
            SessionEvent::ActorVitals(oteryn_dev_client::AppliedDelta {
                server_sequence: sequence,
                base_revision: 1,
                new_revision: 2,
                value: test_vitals(health, 55),
            })
        };
        assert!(reject_uncaptured_damage(&[damage], 150, None, true).is_err());
        assert!(
            reject_uncaptured_damage(&[vitals(10, 144), vitals(11, 150)], 150, None, true).is_err()
        );
        assert_eq!(
            reject_uncaptured_damage(&[vitals(10, 144)], 150, Some(10), false)?,
            144
        );
        assert!(
            reject_uncaptured_damage(&[vitals(10, 144), vitals(11, 143)], 150, Some(10), false)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn moving_a_known_spider_out_of_range_invalidates_its_next_hit() {
        let id = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let actor = ActorPosition {
            x: 10,
            y: 10,
            floor: 7,
        };
        let adjacent = ActorPosition { x: 11, ..actor };
        let mut positions = vec![(id, adjacent)];
        assert!(melee_adjacent(actor, Some(positions[0].1)));
        update_spider_position(&mut positions, id, Some(ActorPosition { x: 12, ..actor }));
        assert!(!melee_adjacent(actor, Some(positions[0].1)));
        update_spider_position(
            &mut positions,
            id,
            Some(ActorPosition {
                floor: 8,
                ..adjacent
            }),
        );
        assert!(!melee_adjacent(actor, Some(positions[0].1)));
        update_spider_position(&mut positions, id, None);
        assert!(!melee_adjacent(
            actor,
            positions.first().map(|(_, position)| *position)
        ));
    }

    #[test]
    fn only_adjacent_spider_physical_melee_in_global_range_qualifies() -> TestResult {
        let spider = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let other = EntityRef {
            identity: [2; 16],
            generation: 1,
        };
        for (attacker, element, amount, accepted) in [
            (Some(spider), DamageElement::Physical, 20, true),
            (Some(other), DamageElement::Physical, 14, false),
            (None, DamageElement::Physical, 14, false),
            (Some(spider), DamageElement::Earth, 2, false),
            (Some(spider), DamageElement::Physical, 21, false),
        ] {
            let fact = AttributedFact {
                fact: AnalyserFact::DamageInput {
                    value: std::num::NonZeroU32::new(amount).ok_or("test amount is zero")?,
                    element,
                    source: AnalyserDamageSource::Creature(None),
                },
                attacker,
            };
            assert_eq!(
                incoming_damage(&fact, &[spider]).ok().flatten(),
                accepted.then_some(IncomingDamage::Melee {
                    attacker: spider,
                    amount
                })
            );
        }
        Ok(())
    }

    #[test]
    fn unattributed_earth_tick_can_only_be_classified_as_poison() -> TestResult {
        let mut fact = AttributedFact {
            fact: AnalyserFact::DamageInput {
                value: std::num::NonZeroU32::new(2).ok_or("test amount is zero")?,
                element: DamageElement::Earth,
                source: AnalyserDamageSource::Creature(None),
            },
            attacker: None,
        };
        assert_eq!(
            incoming_damage(&fact, &[])?,
            Some(IncomingDamage::Poison { amount: 2 })
        );
        let AnalyserFact::DamageInput { value, .. } = &mut fact.fact else {
            return Err("missing test damage input".into());
        };
        *value = std::num::NonZeroU32::new(3).ok_or("test amount is zero")?;
        assert!(incoming_damage(&fact, &[]).is_err());
        Ok(())
    }

    #[test]
    fn matching_amount_from_another_sequence_is_rejected() {
        assert!(damage_matches(10, 11, 150, 136, 14));
        assert!(!damage_matches(10, 12, 150, 136, 14));
        assert!(damage_matches(10, 9, 150, 136, 14));
        assert!(!damage_matches(10, 8, 150, 136, 14));
        assert!(!damage_matches(10, 11, 150, 136, 13));
    }

    #[test]
    fn relog_rejects_old_session_wrong_tile_and_restored_health() {
        assert!(verify_relog(1, 2, 3, 3, 138, Some(138)).is_ok());
        assert!(verify_relog(1, 1, 3, 3, 138, Some(138)).is_err());
        assert!(verify_relog(1, 2, 3, 4, 138, Some(138)).is_err());
        assert!(verify_relog(1, 2, 3, 3, 138, Some(150)).is_err());
    }
}
