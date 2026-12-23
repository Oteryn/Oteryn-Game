//! Captures the real C18a combat-state and spell-result payloads consumed by
//! `crates/session/src/domain_dispatch.rs::Session::apply_domain_delta` and
//! `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs::run_cast`.

use super::*;
use oteryn_protocol_oteryn::{actor_spell, attack};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::observe(capture(clients)).await {
        Ok(detail) => evidence(&format!(
            "e2e_all scenario=C18a.client status=CAPTURED evidence={detail}"
        )),
        Err(error) => evidence(&format!(
            "e2e_all scenario=C18a.client status=FAIL evidence={error}"
        )),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let mut client = connect_character(clients, 0xca, 1).await?;
    travel_to_spawn(
        &mut client,
        world,
        &metadata.spawns,
        "oteryn:creature.rat",
    )
    .await?;
    let rat = creature_sweep::display_name("oteryn:creature.rat")?;
    let target = super::character_prep::await_state(&mut client, "C18a visible rat", |client, _| {
        client.world_entities().and_then(|entities| {
            entities
                .iter()
                .find(|entry| creature_sweep::creature_named(entry, rat))
                .map(|entry| entry.entity)
        })
    })
    .await?;
    client.session_mut().attack_target(Some(&target)).await?;
    let combat = super::character_prep::await_state(
        &mut client,
        "C18a server retaining the selected target",
        |client, _| {
            client
                .session_mut()
                .combat_state()
                .copied()
                .filter(|combat| combat.target == Some(target))
        },
    )
    .await?;
    let result = client
        .cast_spell(std::num::NonZeroU32::MIN, actor_spell::SpellTarget::AttackTarget, true)
        .await?;
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Err("E2E_ALL_CAPTURE_DIR is not set".into());
    };
    let write = || -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let root = Path::new(&root);
        std::fs::write(
            root.join("c18a-combat.bin"),
            attack::encode_actor_combat_state(&combat).map_err(|error| format!("{error:?}"))?,
        )?;
        std::fs::write(
            root.join("c18a-result.bin"),
            actor_spell::encode_spell_cast_result(result.disposition),
        )?;
        std::fs::write(
            root.join("c18a-expected.txt"),
            format!("{:?}\n", result.disposition),
        )?;
        Ok(())
    };
    write().map_err(|error| format!("C18a capture write: {error}"))?;
    super::full_row_p05::logout_after_combat(&mut client).await?;
    Ok(format!("disposition={:?}", result.disposition))
}
