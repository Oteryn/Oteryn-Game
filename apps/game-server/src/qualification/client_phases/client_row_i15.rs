//! Captures the real actor-vitals payload consumed by the native session reducer for I15.
use super::*;
use oteryn_dev_client::SessionEvent;
use oteryn_protocol_oteryn::{actor_spell, item_view as items};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients))).await;
    match result {
        Ok(Ok(())) => evidence("e2e_all scenario=I15.client status=PASS evidence=actor-vitals-2-to-1-mana-shield"),
        Ok(Err(error)) => evidence(&format!("e2e_all scenario=I15.client status=FAIL evidence={error}")),
        Err(_) => evidence("e2e_all scenario=I15.client status=FAIL evidence=damage-delta-timeout"),
    }
}

fn capture(name: &str, bytes: &[u8]) {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else { return; };
    if let Err(error) = std::fs::write(Path::new(&path).join(name), bytes) {
        evidence(&format!("I15_CAPTURE_WRITE_ERROR file={name} error={error}"));
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(bytes, &pin, WorldId::decode(&clients.world)?, ChannelId::decode(&clients.channel)?)?;
    let active = provisioning::item_reference(&provisioning::item_index()?, 3088)?;
    // Only knights, monks and paladins wear the ring: the dedicated Paladin of the I17 rows plays.
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_I17_ACCOUNT")]).await?;
    let clients = &SeamClients { accounts: &accounts, characters: &characters, ..*clients };
    character_prep::declare_seeded("I15.client", "an energy ring", "the capture proves the mana shield, not the purchase");
    let mut client = character_prep::connect_world_with_items(clients, 0xb2, &[(3051, 1)]).await?;
    let ring = provisioning::item_reference(&provisioning::item_index()?, 3051)?;
    let result: TestResult = async {
        let (moved, payload, _) = character_prep::equip_unless_busy(&mut client, ring).await?;
        if moved.outcome != items::ItemMoveOutcome::Moved {
            return Err(format!("I15 ring equip refused: {moved:?} payload={payload:?}").into());
        }
        let worn = character_prep::await_state(&mut client, "active Energy Ring 3088", |client, _| {
            client.inventory()?.equipment.iter().any(|entry| {
                entry.slot == items::EquipmentSlot::Ring && entry.item.item_definition_ref == active
            }).then_some(())
        }).await;
        if let Err(error) = worn {
            let slot = client.inventory().and_then(|view| view.equipment.iter()
                .find(|entry| entry.slot == items::EquipmentSlot::Ring));
            return Err(format!("{error}: ring_slot={slot:?} base={ring} active={active} equip_payload={payload:?}").into());
        }

        let mut previous = *client.actor_vitals().ok_or("I15 admission vitals absent")?;
        client.take_events();
        travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            for event in client.take_events() {
                if let SessionEvent::ActorVitals(delta) = event {
                    let current = delta.value;
                    if current.health == previous.health && previous.mana > current.mana {
                        let paid = previous.mana - current.mana;
                        if paid % 2 != 0 { return Err(format!("I15 mana debit is not an accepted 2:1 cost: {paid}").into()); }
                        let before = actor_spell::encode_actor_vitals(&previous).map_err(|error| format!("I15 before encode: {error:?}"))?;
                        let after = actor_spell::encode_actor_vitals(&current).map_err(|error| format!("I15 after encode: {error:?}"))?;
                        capture("i15-before.bin", &before);
                        capture("i15-after.bin", &after);
                        capture("i15-expected.txt", format!("{} {}\n", current.health, current.mana).as_bytes());
                        return Ok(());
                    }
                    previous = current;
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("I15 no shielded damage payload; last_vitals={previous:?}").into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    }.await;
    let logout = client.session_mut().logout().await;
    result.and(logout.map(|_| ()).map_err(Into::into))
}
