//! The reward shrine of the map opens the Reward Wall.
use crate::combat_input::PlayCommand;
use crate::play::play_channel;
use oteryn_client_runtime::{
    daily_reward::DailyRewardCommand,
    world_interaction::{Action, Target},
};
use oteryn_renderer::TileCoord;
use oteryn_session::world_map::MapOrigin;

#[test]
fn using_a_reward_shrine_beside_the_player_opens_the_wall() -> Result<(), Box<dyn std::error::Error>>
{
    // The object, its distance to the player and whether it opens the wall.
    for (appearance, far, opens) in [
        (25_720, 0, true),
        (25_803, 0, true),
        (25_720, 2, false),
        (25_724, 0, false),
    ] {
        let mut view = crate::play::tests::view()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.world_context_initialize(true, true);
        outbox.daily_reward_initialize(true, false);
        let mut map = super::super::feature_local_world_view::live_snapshot(101);
        let mut shrine = map.tiles[0].clone();
        shrine.position.x += far;
        shrine.items[0].origin = MapOrigin::BaseOrdinal {
            ordinal: 2,
            object_revision: 7,
        };
        shrine.items[0].appearance_id = appearance;
        if far == 0 {
            map.tiles[0] = shrine;
        } else {
            map.tiles.push(shrine);
        }
        view.set_live_map(&map)?;
        let menu = view
            .world_context(TileCoord::new(101 + far, 200), &link)
            .ok_or("menu")?;
        assert!(matches!(menu.target, Target::Object(_)));
        assert!(view.world_context_choose(&link, &menu, Action::Use));
        let sent = commands.try_recv()?;
        assert_eq!(link.daily_reward_panel().open, opens, "{appearance} {far}");
        if opens {
            assert!(matches!(
                sent,
                PlayCommand::DailyReward(DailyRewardCommand::Query)
            ));
            assert!(link.world_context_feedback().is_none());
        } else {
            assert!(matches!(sent, PlayCommand::WorldContext(_)));
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
