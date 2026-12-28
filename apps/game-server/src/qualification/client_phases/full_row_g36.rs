//! G36: Soulpit entrance, fight entry and early exit. The owners are `use_soulpit_obelisk`
//! (`gameplay_transport/soulpit/entry.rs`) and `use_soulpit_exit` with the lobby steps
//! (`gameplay_transport/soulpit/passages.rs`).
//! 1. Step onto the surface entrance: the character arrives in the lobby.
//! 2. USE of a carried Soul Core on the obelisk from the lobby is `TooFar`; the core stays.
//! 3. On the entry tile, USE by definition of a core that is not carried is `StaleState`.
//! 4. USE of the carried core takes it and moves the character into the arena.
//! 5. USE of the arena exit ends the fight early: the character stands on the exit tile, the core
//!    is spent and no survival reward is stored.
//! 6. Step onto the lobby exit: the character stands on the surface again.
use super::*;
use full_row_w07::{
    FIGHTER, MINOTAUR_CORE, RAT_CORE, arena, await_other_session, enter, entry_tile, fighter_slots,
    prepare_fighter, require_outside, survivals, use_core_on_obelisk, use_exit, walk_to,
};
use full_row_w19b::{await_carried, carried, changed, report_items};
use oteryn_gameplay_domain::domain::soulpit;
use oteryn_protocol_oteryn::world_object::UseDisposition;

const SURFACE: TilePos = TilePos {
    x: 32349,
    y: 31032,
    floor: -3,
};
const ENTRANCE: TilePos = TilePos {
    x: 32349,
    y: 31030,
    floor: -3,
};
const LOBBY: TilePos = TilePos {
    x: 32374,
    y: 31171,
    floor: -8,
};
const LOBBY_EXIT: TilePos = TilePos {
    x: 32374,
    y: 31173,
    floor: -8,
};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report_items(
        "G36.full",
        "entered-by-core-left-by-exit",
        Duration::from_secs(420),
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

fn require(step: &str, observed: UseDisposition, expected: UseDisposition) -> TestResult {
    if observed != expected {
        return Err(format!("step={step} observed={observed:?} need={expected:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    prepare_fighter(clients, "G36.full").await?;
    let arena = arena(clients)?;
    let mut seed = connect_character(clients, 0xe7, FIGHTER).await?;
    if carried(&seed)?.contains_key(&MINOTAUR_CORE) {
        return Err("step=seed observed=minotaur-core-carried need=none".into());
    }
    character_prep::grant_item(&seed, RAT_CORE, 1).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    character_prep::place_released_character(
        clients,
        FIGHTER,
        "G36.full",
        SURFACE,
        "soulpit-surface",
    )
    .await?;
    let mut client = connect_character(clients, 0xe7, FIGHTER).await?;
    let items = carried(&client)?;
    walk_to(&mut client, arena.world, "entrance", ENTRANCE).await?;
    let at = tile(client.world_spatial().actor_position)?;
    if at != LOBBY {
        return Err(format!("step=entrance observed={at:?} need={LOBBY:?}").into());
    }

    let (_, far) = use_core_on_obelisk(&mut client, &arena, RAT_CORE).await?;
    require("core-from-lobby", far, UseDisposition::TooFar)?;
    walk_to(&mut client, arena.world, "entry-tile", entry_tile()).await?;
    let (_, absent) = use_core_on_obelisk(&mut client, &arena, MINOTAUR_CORE).await?;
    require("core-not-carried", absent, UseDisposition::StaleState)?;
    await_carried(&mut client, "refusals", &items).await?;

    let survived = survivals(clients, "oteryn:creature.rat").await?;
    let instance = enter(&mut client, &arena, RAT_CORE).await?;
    let near_exit = |at: TilePos| {
        let exit = soulpit::ARENA_EXIT_POSITION;
        at.floor == exit.floor && at.x.abs_diff(exit.x).max(at.y.abs_diff(exit.y)) <= 1
    };
    let here = tile(client.world_spatial().actor_position)?;
    if !near_exit(here) {
        let path = route(arena.world, here, near_exit)
            .ok_or_else(|| format!("step=arena-exit observed=no-route from={here:?}"))?;
        walk(&mut client, arena.world, &path).await?;
    }
    let (_, left) = use_exit(&mut client, &arena).await?;
    require("arena-exit", left, UseDisposition::Committed)?;
    await_other_session(&mut client, instance, "arena-exit").await?;
    require_outside(&mut client)?;
    let spent = changed(&items, &[(RAT_CORE, -1)])?;
    await_carried(&mut client, "early-exit", &spent).await?;
    if survivals(clients, "oteryn:creature.rat").await? != survived {
        return Err("step=early-exit observed=survival-reward-without-victory".into());
    }

    walk_to(&mut client, arena.world, "lobby-exit", LOBBY_EXIT).await?;
    let at = tile(client.world_spatial().actor_position)?;
    if at != SURFACE {
        return Err(format!("step=lobby-exit observed={at:?} need={SURFACE:?}").into());
    }
    full_row_p05::logout_after_combat(&mut client).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use soulpit::{PassageTrigger, SoulpitPassage, soulpit_passage};

    #[test]
    fn the_passages_join_the_surface_and_the_lobby() {
        let lobby = |at| soulpit_passage(PassageTrigger::StepIn, at);
        assert_eq!(lobby(ENTRANCE), Some(SoulpitPassage::Lobby(LOBBY)));
        assert_eq!(lobby(LOBBY_EXIT), Some(SoulpitPassage::Lobby(SURFACE)));
    }
}
