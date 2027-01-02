//! The obelisk of the Soulpit opens the Soulseals.
use crate::combat_input::PlayCommand;
use crate::play::play_channel;
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_renderer::TileCoord;
use oteryn_session::world_map::MapOrigin;

#[test]
fn using_the_obelisk_beside_the_player_opens_the_soulseals()
-> Result<(), Box<dyn std::error::Error>> {
    // The object, its distance to the player and whether it opens the list. An obelisk that
    // burns belongs to a fight that is running.
    for (appearance, far, opens) in [(47_367, 0, true), (47_367, 2, false), (47_379, 0, false)] {
        let mut view = crate::play::tests::view()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.world_context_initialize(true, true);
        outbox.task_board_initialize(true);
        let mut map = super::super::feature_local_world_view::live_snapshot(101);
        let mut obelisk = map.tiles[0].clone();
        obelisk.position.x += far;
        obelisk.items[0].origin = MapOrigin::BaseOrdinal {
            ordinal: 2,
            object_revision: 7,
        };
        obelisk.items[0].appearance_id = appearance;
        if far == 0 {
            map.tiles[0] = obelisk;
        } else {
            map.tiles.push(obelisk);
        }
        view.set_live_map(&map)?;
        let menu = view
            .world_context(TileCoord::new(101 + far, 200), &link)
            .ok_or("menu")?;
        assert!(matches!(menu.target, Target::Object(_)));
        assert!(view.world_context_choose(&link, &menu, Action::Use));
        let panel = link.task_board_panel();
        assert_eq!(
            (panel.open, panel.soulseals_open),
            (opens, opens),
            "{appearance} {far}"
        );
        let mut used = false;
        while let Ok(command) = commands.try_recv() {
            used |= matches!(command, PlayCommand::WorldContext(_));
        }
        assert_eq!(used, !opens, "{appearance} {far}");
    }
    Ok(())
}
