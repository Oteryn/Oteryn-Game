//! Pity of the selected boss.
use super::*;

#[test]
fn bosstiary_selection_requests_and_renders_pity()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(check_selected_boss_pity())
        })?
        .join()
        .map_err(|_| "Bosstiary pity test thread panicked")?
}

async fn check_selected_boss_pity() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use oteryn_protocol_oteryn::{self as wire, boss_difficulty as difficulty};
    use oteryn_session::{Admission, CommandStatus, Session, read_frame, write_frame};
    use std::time::Duration;

    let mut page = two_boss_page();
    page.entries[1].key = "oteryn:creature.mimar_haffar".into();
    page.entries[1].name = "Mimar Haffar".into();
    page.entries[1].category = 2;
    let creature = page.entries[1].key.clone();
    let boss = "oteryn:boss.mimar_haffar";
    let pity = difficulty::PityTracker {
        tracker_active: true,
        kills_without_drop: 4,
        bonus_permille: 400,
    };
    let reply = difficulty::Reply::Window {
        context: HANDOFF,
        boss_key: boss.into(),
        boss_creature_key: creature,
        content_revision: "r1".into(),
        selected_difficulty: 1,
        personal_highest: 4,
        unlocked_max: 5,
        maximum_difficulty: difficulty::boss_maximum(boss).ok_or("boss difficulty maximum")?,
    };
    let expected_selection = [117, 225, 492];
    let mut advertised =
        crate::play::feature_0179_hotkey_equip::view::supported_capabilities(HANDOFF, None);
    advertised.sort_unstable();
    let deadline = Duration::from_secs(5);
    let (client, mut peer) = tokio::io::duplex(4096);
    let server = async {
        let bootstrap = read_frame(&mut peer).await?;
        let bootstrap = wire::decode_wire_envelope(&bootstrap)?;
        let offered = bootstrap.client_bootstrap()?.supported_capabilities;
        let mut selected = Vec::new();
        for &(id, requires) in wire::capability_tables::BUNDLE_WORLD_OFFERS_V1 {
            if expected_selection.contains(&id)
                && offered.contains(&id)
                && requires.iter().all(|required| selected.contains(required))
            {
                selected.push(id);
            }
        }
        assert_eq!(
            selected, expected_selection,
            "fresh admission must select 225 and 492 together"
        );
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&HANDOFF)?,
            world_id: wire::WorldId::decode(&HANDOFF)?,
            channel_id: wire::ChannelId::decode(&HANDOFF)?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &selected,
        })?;
        write_frame(&mut peer, &accepted).await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [17; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            },
        );
        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|e| format!("snapshot overlay: {e:?}"))?;
        let domains = [
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ];
        for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
            write_frame(&mut peer, &frame).await?;
        }
        let catalogue = read_frame(&mut peer).await?;
        let catalogue = wire::decode_wire_envelope(&catalogue)?.client_command(1)?;
        assert_eq!(
            catalogue.command_type,
            wire::boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS
        );
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                2,
                catalogue.command_id,
                CommandStatus::Accepted,
                &page.encode().ok_or("catalogue")?,
            )?,
        )
        .await?;

        let open = tokio::time::timeout(deadline, read_frame(&mut peer))
            .await
            .map_err(|_| "selecting Mimar Haffar sent no pity request")??;
        let open = wire::decode_wire_envelope(&open)?.client_command(1)?;
        assert_eq!(open.command_type, difficulty::COMMAND_TYPE_BOSS_DIFFICULTY);
        assert_eq!(
            difficulty::decode_request(open.payload),
            Ok(difficulty::Request::OpenWithProgress {
                boss_key: boss.into()
            }),
        );
        let payload = difficulty::encode_reply_with_pity(&reply, Some(&pity))
            .map_err(|e| format!("pity reply: {e:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 3, open.command_id, CommandStatus::Accepted, &payload)?,
        )
        .await?;
        let first = read_frame(&mut peer).await?;
        let first = wire::decode_wire_envelope(&first)?.client_command(1)?;
        assert_eq!(
            difficulty::decode_request(first.payload),
            Ok(difficulty::Request::Preview {
                context: HANDOFF,
                difficulty: 3
            }),
        );
        let mut prepared = reply.clone();
        if let difficulty::Reply::Window {
            selected_difficulty,
            ..
        } = &mut prepared
        {
            *selected_difficulty = 3;
        }
        let payload = difficulty::encode_reply_with_pity(&prepared, Some(&pity))
            .map_err(|e| format!("prepared reply: {e:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                4,
                first.command_id,
                CommandStatus::Accepted,
                &payload,
            )?,
        )
        .await?;
        let next = read_frame(&mut peer).await?;
        let next = wire::decode_wire_envelope(&next)?.client_command(1)?;
        assert_eq!(
            difficulty::decode_request(next.payload),
            Ok(difficulty::Request::Preview {
                context: HANDOFF,
                difficulty: 3
            }),
            "reopening Mimar must preserve its prepared context",
        );
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 5, next.command_id, CommandStatus::Accepted, &payload)?,
        )
        .await?;
        let next = read_frame(&mut peer).await?;
        let next = wire::decode_wire_envelope(&next)?.client_command(1)?;
        assert_eq!(next.command_type, difficulty::COMMAND_TYPE_BOSS_DIFFICULTY);
        assert_eq!(
            difficulty::decode_request(next.payload),
            Ok(difficulty::Request::OpenWithProgress {
                boss_key: "oteryn:boss.ferumbras".into(),
            }),
        );
        Ok(())
    };
    let ui = async {
        let session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&HANDOFF)?,
                admission_material: b"bosstiary-pity-test",
                client_build_id: "bosstiary-pity-test",
                supported_capabilities: &advertised,
                deadline,
            },
        )
        .await?;
        assert!(session.is_selected(225) && session.is_selected(492));
        let mut owner = HostOwner::new(None).map_err(|e| e.to_string())?;
        let (link, commands, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        let mut session = Box::pin(crate::play::run_session(session, commands, outbox));
        let advance = |session: std::pin::Pin<&mut _>| {
            assert!(
                std::future::Future::poll(
                    session,
                    &mut std::task::Context::from_waker(std::task::Waker::noop())
                )
                .is_pending()
            );
        };
        advance(session.as_mut());
        let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
        owner.phase = Phase::Playing;
        crate::bevy_shell::ui::toolbar::open_toolbar(
            &mut owner,
            crate::bevy_shell::ui::Control::Panel("bosstiary"),
        );
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            oteryn_client_ui_bevy::GlobalUiPlugin,
        ))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        tab(&mut app, BossTab::Encounter).map_err(|e| e.to_string())?;
        tokio::time::timeout(deadline, async {
            while !window_text(&mut app).contains("Selected boss: Ferumbras") {
                advance(session.as_mut());
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "catalogue did not reach the Bosstiary")?;
        pick(&mut app, SLOT_LISTS, "Mimar Haffar").map_err(|e| e.to_string())?;
        assert!(window_text(&mut app).contains("Selected boss: Mimar Haffar"));
        tokio::time::timeout(deadline + deadline, async {
            loop {
                let text = window_text(&mut app);
                if text.contains("Bad luck bonus: +40.0%") && text.contains("Kills without drop: 4")
                {
                    break;
                }
                advance(session.as_mut());
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "the pity reply did not reach the Bosstiary")?;
        fn active_link(app: &App) -> Option<&crate::play::PlayLink> {
            Some(&app.world().non_send::<HostOwner>().play.as_ref()?.link)
        }
        let form = crate::play::FeatureForm::all()
            .iter()
            .copied()
            .find(|form| {
                active_link(&app).is_some_and(|link| form.title(link) == "Boss difficulty")
            })
            .ok_or("boss difficulty form")?;
        let preview = |link: &crate::play::PlayLink| {
            let mut fields = link.feature_form_view(form).fields;
            fields[2] = "3".into();
            link.feature_form_submit(form, 1, fields);
        };
        click(&mut app, Kind::Difficulty).map_err(|e| e.to_string())?;
        assert!(
            active_link(&app)
                .ok_or("play link")?
                .feature_form_view(form)
                .open
        );
        preview(active_link(&app).ok_or("play link")?);
        tokio::time::timeout(deadline, async {
            loop {
                if active_link(&app).is_some_and(|link| {
                    let panel = link.boss_difficulty_panel();
                    panel.difficulty == 3 && !panel.pending
                }) {
                    break;
                }
                advance(session.as_mut());
                tokio::task::yield_now().await;
            }
        })
        .await?;
        active_link(&app)
            .ok_or("play link")?
            .feature_form_close(form);
        app.update();
        assert!(window_text(&mut app).contains("Selected boss: Mimar Haffar"));
        let link = active_link(&app).ok_or("play link")?;
        let panel = link.boss_difficulty_panel();
        assert_eq!(panel.context, Some(HANDOFF));
        assert_eq!(panel.difficulty, 3);
        assert!(!panel.open && !panel.pending);
        click(&mut app, Kind::Difficulty).map_err(|e| e.to_string())?;
        preview(active_link(&app).ok_or("play link")?);
        tokio::time::timeout(deadline, async {
            while active_link(&app).is_some_and(|link| link.boss_difficulty_panel().pending) {
                advance(session.as_mut());
                tokio::task::yield_now().await;
            }
        })
        .await?;
        active_link(&app)
            .ok_or("play link")?
            .feature_form_close(form);
        app.update();
        pick(&mut app, SLOT_LISTS, "Ferumbras").map_err(|e| e.to_string())?;
        let text = window_text(&mut app);
        assert!(text.contains("Selected boss: Ferumbras"));
        assert!(!text.contains("Bad luck"));
        click(&mut app, Kind::Difficulty).map_err(|e| e.to_string())?;
        let link = active_link(&app).ok_or("play link")?;
        for action in [1, 2, 3] {
            let mut fields = link.feature_form_view(form).fields;
            fields[2] = "3".into();
            link.feature_form_submit(form, action, fields);
            assert!(
                !link.boss_difficulty_panel().pending,
                "action {action} reused Mimar's context for Ferumbras",
            );
        }
        let view = link.feature_form_view(form);
        assert!(view.open);
        assert_eq!(view.fields[0], "oteryn:boss.ferumbras");
        assert!(view.fields[1].is_empty());
        link.feature_form_submit(form, 0, view.fields);
        loop {
            advance(session.as_mut());
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(deadline + deadline + deadline, async {
        tokio::select! {
            result = ui => result,
            result = server => result,
        }
    })
    .await?
}
