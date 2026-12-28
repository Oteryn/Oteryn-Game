//! W08 full-row journey: Animus Mastery completion and species XP multiplier.
//!
//! 1. Command 232 answers the bounded, sorted mastery page; minotaur is not on it.
//! 2. A page of zero entries is refused and changes nothing.
//! 3. Without the mastery, a killed minotaur gives its authored 50 experience.
//! 4. The character wins the Soulpit of the minotaur with a declared Soul Core: the victory text
//!    comes and the page now holds minotaur, once.
//! 5. After a new login the page is the same.
//! 6. The next minotaur gives 2 percent more raw experience: 51.
use super::*;
use full_row_w07::{
    FIGHTER, MINOTAUR_CORE, arena, enter, entry_tile, fight, fighter_slots, prepare_fighter,
    require_outside, survivals,
};
use full_row_w19b::report_items;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::animus_mastery as wire;

const SPECIES: &str = "oteryn:creature.minotaur";
const BASE_XP: u64 = 50;
const MASTERED_XP: u64 = 51;
/// The Thais temple, from where the hunt fixture finds an open tile.
const TOWN: TilePos = TilePos {
    x: 32369,
    y: 32238,
    floor: -7,
};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report_items(
        "W08.full",
        "minotaur-mastered-kept-and-worth-more",
        Duration::from_secs(1500),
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

async fn command(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_ANIMUS_MASTERY_V1,
            wire::COMMAND_TYPE_ANIMUS_MASTERY_QUERY,
            payload,
        )
        .await?)
}

async fn page(client: &mut DevClientSession) -> TestResult<wire::AnimusMasteries> {
    let payload = wire::AnimusPage {
        offset: 0,
        limit: wire::MAX_ANIMUS_PAGE_KEYS,
    }
    .encode()
    .ok_or("W08 valid page did not encode")?;
    let reply = command(client, &payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("valid command-232 reply={reply:?}").into());
    }
    wire::decode_page(&reply.payload)
        .ok_or_else(|| format!("accepted command-232 malformed-page={:?}", reply.payload).into())
}

/// Raw experience of one minotaur, killed beside the town.
async fn minotaur_xp(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<u64> {
    character_prep::place_released_character(clients, FIGHTER, "W08.full", TOWN, "minotaur-hunt")
        .await?;
    let mut client = connect_character(clients, 0xc9, FIGHTER).await?;
    let target = full_row_p05::spawn_beside(&mut client, world, SPECIES, "W08.full").await?;
    let kill = full_row_p05::hunt_target(&mut client, SPECIES, target).await?;
    evidence(&format!(
        "W08_KILL raw={} gained={}",
        kill.raw_xp, kill.gained_xp
    ));
    full_row_p05::logout_after_combat(&mut client).await?;
    Ok(kill.raw_xp)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    prepare_fighter(clients, "W08.full").await?;
    let arena = arena(clients)?;
    let mut client = connect_character(clients, 0xc8, FIGHTER).await?;
    let before = page(&mut client).await?;
    if before.keys.iter().any(|key| key == SPECIES) {
        return Err(format!("step=initial-query observed={before:?} need=no-minotaur").into());
    }
    let refused = command(&mut client, &[0, 0, 0, 0]).await?;
    if refused.status != CommandStatus::Rejected || !refused.payload.is_empty() {
        return Err(format!("step=invalid-query observed={refused:?}").into());
    }
    let after_refusal = page(&mut client).await?;
    if after_refusal != before {
        return Err(format!("step=invalid-query observed={before:?}->{after_refusal:?}").into());
    }
    character_prep::grant_item(&client, MINOTAUR_CORE, 1).await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);

    let plain = minotaur_xp(clients, arena.world).await?;
    if plain != BASE_XP {
        return Err(format!("step=plain-kill observed={plain} need={BASE_XP}").into());
    }

    character_prep::place_released_character(
        clients,
        FIGHTER,
        "W08.full",
        entry_tile(),
        "soulpit-entry",
    )
    .await?;
    let mut client = connect_character(clients, 0xc8, FIGHTER).await?;
    let survived = survivals(clients, SPECIES).await?;
    let instance = enter(&mut client, &arena, MINOTAUR_CORE).await?;
    let victory = fight(&mut client, instance).await?;
    require_outside(&mut client)?;
    if !victory.texts.iter().any(|text| {
        text.to_lowercase()
            .contains("the core of the minotaur soul")
    }) || survivals(clients, SPECIES).await? != survived + 1
    {
        return Err(format!("step=victory observed={:?}", victory.texts).into());
    }
    let mastered = page(&mut client).await?;
    let mut expected = before.keys.clone();
    expected.push(SPECIES.to_owned());
    expected.sort();
    if mastered.keys != expected || mastered.total != before.total + 1 {
        return Err(format!("step=mastery-page observed={mastered:?} need={expected:?}").into());
    }
    full_row_p05::logout_after_combat(&mut client).await?;
    drop(client);

    let raised = minotaur_xp(clients, arena.world).await?;
    if raised != MASTERED_XP {
        return Err(format!("step=mastered-kill observed={raised} need={MASTERED_XP}").into());
    }
    let mut fresh = connect_character(clients, 0xc8, FIGHTER).await?;
    let durable = page(&mut fresh).await?;
    if durable != mastered {
        return Err(format!("step=relog observed={durable:?} need={mastered:?}").into());
    }
    harness_support::seed_logout(&mut fresh).await
}
