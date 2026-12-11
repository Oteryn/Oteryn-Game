use super::*;

#[test]
fn native_refusal_trade_and_quote_refresh_reach_the_shop_status()
-> std::result::Result<(), crate::bevy_shell::game_ui::refusal_tests::Error> {
    use crate::bevy_shell::game_ui::refusal_tests::{Error, play, run, wait_for};
    use oteryn_session::{CommandStatus, NpcIntentDisposition as D};
    run(|| {
        oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
            for (disposition, refresh, expected) in [
                (
                    D::RateLimited,
                    None,
                    "NPC shop refused: rate limited\nTrade refused: Too many requests. Wait a moment and try again",
                ),
                (
                    D::Stale,
                    Some(D::NotInRange),
                    "NPC shop refused: stale catalogue or price\nThe shop quote changed. Check the new price before trading\nQuote refresh refused: Move closer to the NPC",
                ),
            ] {
                let (host, commands, outbox) = fixture().map_err(|error| error.to_string())?;
                let link = &host.play.as_ref().ok_or("play")?.link;
                let window = link.npc_shop_panel().live.window;
                let (npc_actor, catalogue_revision) = window.open.ok_or("open shop")?;
                let window = npc_service::encode_npc_trade_window(&window)
                    .map_err(|error| format!("{error:?}"))?;
                let conversation = npc_service::encode_npc_conversation(&Default::default())
                    .map_err(|error| format!("{error:?}"))?;
                let payload = npc_service::encode_npc_trade_intent(&npc_service::NpcTradeIntent {
                    npc_actor,
                    catalogue_revision,
                    offer_index: 0,
                    side: NpcTradeSide::Buy,
                    quantity: 1,
                    expected_unit_price: 12,
                })
                .map_err(|error| format!("{error:?}"))?;
                let status = if disposition == D::RateLimited {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                };
                let mut exchanges = vec![(
                    8,
                    payload,
                    status,
                    npc_service::encode_npc_intent_result(disposition),
                )];
                if let Some(reason) = refresh {
                    let request =
                        npc_service::encode_npc_talk_intent(&npc_service::NpcTalkIntent {
                            npc_actor,
                            text: "trade".into(),
                        })
                        .map_err(|error| format!("{error:?}"))?;
                    exchanges.push((
                        7,
                        request,
                        CommandStatus::Accepted,
                        npc_service::encode_npc_intent_result(reason),
                    ));
                }
                let peer = play(
                    commands,
                    outbox,
                    &[3],
                    None,
                    &[(7, 1, &conversation), (8, 1, &window)],
                    exchanges,
                )
                .await?;
                let mut app = App::new();
                app.add_plugins((
                    MinimalPlugins,
                    bevy::asset::AssetPlugin::default(),
                    source::GlobalUiPlugin,
                ))
                .init_asset::<Image>()
                .init_asset::<Font>()
                .init_resource::<InputFocus>()
                .insert_non_send(host)
                .add_systems(Startup, crate::bevy_shell::ui::setup);
                crate::bevy_shell::game_ui::modal::install(&mut app);
                install(&mut app);
                app.update();
                let select = app
                    .world_mut()
                    .query::<(Entity, &Action)>()
                    .iter(app.world())
                    .find_map(|(entity, action)| {
                        matches!(action.kind, Kind::Select(_)).then_some(entity)
                    })
                    .ok_or("offer row")?;
                app.world_mut().trigger(Activate { entity: select });
                app.update();
                let buy = app
                    .world_mut()
                    .query::<(Entity, &Action)>()
                    .iter(app.world())
                    .find_map(|(entity, action)| {
                        matches!(action.kind, Kind::Trade).then_some(entity)
                    })
                    .ok_or("trade button")?;
                app.world_mut().trigger(Activate { entity: buy });
                let _transport =
                    tokio::time::timeout(std::time::Duration::from_secs(5), peer).await???;
                let owner = app.world().non_send::<HostOwner>();
                let link = &owner.play.as_ref().ok_or("play")?.link;
                wait_for(|| {
                    let live = link.npc_shop_panel().live;
                    !live.pending
                        && (refresh.is_none() || live.feedback.lines().last().is_some_and(|line| line.starts_with("Quote refresh refused")))
                })
                .await?;
                app.update();
                let widgets = app
                    .world()
                    .resource::<State>()
                    .widgets
                    .ok_or("shop widgets")?;
                assert_eq!(
                    app.world()
                        .get::<Text>(widgets.status)
                        .ok_or("shop status")?
                        .0,
                    expected
                );
            }
            Ok::<(), Error>(())
        })?
    })
}
