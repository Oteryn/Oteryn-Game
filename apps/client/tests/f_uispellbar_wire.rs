use oteryn_client::combat_input::PlayCommand;
use oteryn_client::play::{BarAction, ItemUseMode, PlayView, SpellAim, play_channel, run_session};
use oteryn_protocol_oteryn::{
    self as wire, actor_spell as spell, actor_spell_catalog as catalog, item_view,
    presentation as cooldown, world_spatial_entities as world,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};
use tokio::io::{AsyncReadExt, DuplexStream};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 15, 23, 287, 618];
const WAIT: Duration = Duration::from_secs(5);
const HEAL: NonZeroU32 = NonZeroU32::MIN;
const PRIOR_CAST: NonZeroU32 = NonZeroU32::MIN.saturating_add(2);
/// Item definition ref of the Sudden Death rune in the active item catalogue.
const RUNE: NonZeroU32 = NonZeroU32::MIN.saturating_add(18938);
/// Its Tibia source id, which the spell catalogue names as `rune_item`.
const RUNE_SOURCE: u32 = 3155;
const UNKNOWN: NonZeroU32 = NonZeroU32::MIN.saturating_add(98);

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn vitals(mana: u32) -> spell::ActorVitals {
    spell::ActorVitals {
        health: 100,
        max_health: 100,
        mana,
        max_mana: 100,
        soul: 5,
        ..Default::default()
    }
}

async fn snapshot(peer: &mut DuplexStream, generation: u64, sequence: u64) -> Result<(), Error> {
    let own_identity = id(4);
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 0,
    };
    let spatial = world::encode_world_spatial_entities_snapshot_with_item_handles(
        &world::WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity,
            entities: vec![world::WorldSpatialEntity {
                entity: world::EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                position,
                kind: world::EntityKind::Player,
                motion: None,
                display_name: None,
                detail: world::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|e| format!("{e:?}"))?;
    let actor = spell::encode_actor_vitals(&vitals(if generation == 1 { 70 } else { 50 }))
        .map_err(|e| format!("{e:?}"))?;
    let inventory = item_view::encode_character_inventory(&item_view::CharacterInventory {
        main_backpack: Some(item_view::ItemEntry {
            appearance_id: 0,
            handle: NonZeroU64::MIN.saturating_add(1),
            item_definition_ref: NonZeroU32::MIN.saturating_add(1),
            count: NonZeroU32::MIN,
            sub_type: 0,
        }),
        entries: vec![item_view::ItemEntry {
            appearance_id: 0,
            handle: NonZeroU64::MIN,
            item_definition_ref: RUNE,
            count: NonZeroU32::MIN,
            sub_type: 0,
        }],
        ..Default::default()
    })
    .map_err(|e| format!("{e:?}"))?;
    let container = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|e| format!("{e:?}"))?;
    let entry = catalog::SpellCatalogEntry {
        cast_index: HEAL.get(),
        name: "Light Healing".into(),
        words: "exura".into(),
        level: 8,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![2],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    let spells = catalog::encode_catalog(&[
        entry.clone(),
        catalog::SpellCatalogEntry {
            cast_index: 2,
            name: "Test rune".into(),
            words: String::new(),
            mana: 0,
            rune_item: Some(RUNE_SOURCE),
            cooldown_groups: vec![1],
            ..entry
        },
    ])
    .map_err(|e| format!("{e:?}"))?;
    let timers = cooldown::encode_actor_cooldowns(&cooldown::ActorCooldowns {
        server_now_ms: 1000,
        rtt_ms: None,
        entries: (generation == 2)
            .then_some(cooldown::ActorCooldown {
                kind: cooldown::ActorCooldownKind::Spell,
                id: PRIOR_CAST.get(),
                expires_at_ms: 61_000,
            })
            .into_iter()
            .collect(),
    })
    .map_err(|e| format!("{e:?}"))?;
    let presentation = cooldown::encode_presentation_snapshot();
    let domains = [
        (
            1,
            world::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            spatial.as_slice(),
        ),
        (2, 1, &overlay),
        (3, 1, &actor),
        (9, 1, &inventory),
        (11, 1, &container),
        (19, 1, &presentation),
        (20, 1, &timers),
        (100, 1, &spells),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        snapshot_type,
        revision: 1,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(generation, 1, sequence, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn cast_command(
    peer: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    spell_id: NonZeroU32,
) -> Result<(), Error> {
    let payload = spell::encode_spell_cast_intent(&spell::SpellCastIntent {
        spell: spell_id,
        target: spell::SpellTarget::None,
        aim_at_target: false,
    });
    assert_eq!(
        read_frame(peer).await?,
        // Both the original join and the resume accept GameSession `id(1)`.
        wire::encode_client_command_for_session(
            generation,
            &wire::ClientCommandValue {
                command_id,
                command_type: spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload: &payload,
            },
            &id(1),
        )?
    );
    Ok(())
}

async fn wait_feedback(
    view: &mut PlayView,
    link: &oteryn_client::play::PlayLink,
    feedback: &str,
) -> Result<(), Error> {
    tokio::time::timeout(WAIT, async {
        loop {
            view.tick(link).map_err(|end| format!("{end:?}"))?;
            if view.combat_status().ends_with(feedback) {
                return Ok::<_, Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}

#[test]
fn resumed_mixed_slot_shows_cast_and_refusals_without_applying_old_generation_vitals()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(20), scenario()).await?
                })
        })?
        .join()
        .map_err(|_| "spell bar client thread panicked")?
}

async fn scenario() -> Result<(), Error> {
    let game_session_id = wire::GameSessionId::decode(&id(1))?;
    let (transport, mut peer) = tokio::io::duplex(64 * 1024);
    let old_join = async {
        assert_eq!(
            wire::decode_wire_envelope(&read_frame(&mut peer).await?)?.message_type(),
            wire::MessageType::ClientBootstrap
        );
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 1, 1).await
    };
    let (_, mut original) = tokio::try_join!(old_join, async {
        Ok::<_, Error>(
            Session::admit(
                transport,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&id(4))?,
                    admission_material: b"bar fixture",
                    client_build_id: "spell-bar-test",
                    supported_capabilities: CAPS,
                    deadline: WAIT,
                },
            )
            .await?,
        )
    })?;
    {
        let (link, mut commands, _) = play_channel();
        assert!(link.spell_bar_bind(&[
            PRIOR_CAST.to_string(),
            String::new(),
            String::new(),
            String::new()
        ]));
        link.cast_spell_slot(HEAL);
        let PlayCommand::Combat(command) = commands.try_recv()? else {
            return Err("native slot did not enqueue the original cast".into());
        };
        let mut feedback = oteryn_client_runtime::spell::SpellFeedback::default();
        tokio::select! {
            reply = oteryn_client_runtime::combat::run_combat(&mut original, &mut feedback, command) => {
                return Err(format!("cast returned before its acknowledgement: {reply:?}").into())
            }
            observed = cast_command(&mut peer, 1, 1, PRIOR_CAST) => observed?,
        }
    }
    // The preceding cast was sent, but its result never reached this client.
    let previous = original.disconnect();
    assert_eq!(peer.read(&mut [0]).await?, 0);
    let (transport, mut peer) = tokio::io::duplex(64 * 1024);
    let new_join = async {
        assert_eq!(
            wire::decode_wire_envelope(&read_frame(&mut peer).await?)?.message_type(),
            wire::MessageType::ClientResume
        );
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id,
                connection_generation: 2,
                current_server_sequence: 8,
                next_command_id: 2,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 2, 8).await
    };
    let (_, resumed) = tokio::try_join!(new_join, async {
        Ok::<_, Error>(
            Session::resume(
                transport,
                previous,
                Recovery {
                    reconnect_material: b"bar resume",
                    schema_revision: 1,
                    client_build_id: "spell-bar-test",
                    deadline: WAIT,
                    appearance_items: None,
                },
            )
            .await?,
        )
    })?;
    let now = resumed
        .actor_cooldown_snapshot()
        .ok_or("resumed cooldowns")?
        .received_at;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(resumed, commands, outbox));
    let mut view = PlayView::new(TileCoord::new(100, 100), 0, &[])?;
    tokio::time::timeout(WAIT, async {
        while link.actor_vitals().is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    let spell_icons = || {
        link.cooldown_bar_icons_at(now)
            .into_iter()
            .filter(|icon| !icon.group)
            .map(|icon| (icon.id, icon.remaining_ms, icon.overlay_per_mille))
            .collect::<Vec<_>>()
    };
    assert_eq!(spell_icons(), [(PRIOR_CAST.get(), 60_000, 1000)]);
    assert_eq!(link.actor_vitals(), Some(vitals(50)));
    assert!(link.assign_bar_action(
        0,
        BarAction::Multi {
            actions: vec![
                BarAction::Spell {
                    name: "Light Healing".into(),
                    words: "exura".into(),
                    aim: SpellAim::Facing
                },
                BarAction::Use {
                    definition: RUNE,
                    sub_type: None,
                    mode: ItemUseMode::Use
                },
            ]
        }
    ));
    link.cast_spell_slot(HEAL);
    // Frozen production codec frames for the mixed slot, including the sequence of
    // sparse cooldown delta, successful result and paid vitals delta. The command ends with
    // field 16, the resumed GameSession `id(1)`.
    assert_eq!(
        read_frame(&mut peer).await?,
        [
            8, 7, 16, 2, 34, 29, 8, 2, 16, 3, 34, 4, 8, 1, 16, 1, 130, 1, 16, 1, 1, 1, 1, 1, 1,
            112, 1, 128, 1, 1, 1, 1, 1, 1, 1
        ]
    );
    let cast_frames: [&[u8]; 3] = [
        &[
            8, 9, 16, 2, 24, 9, 34, 28, 8, 20, 16, 1, 24, 2, 32, 2, 42, 18, 34, 7, 8, 1, 16, 1, 24,
            232, 7, 34, 7, 8, 2, 16, 2, 24, 232, 7,
        ],
        &[8, 8, 16, 2, 24, 10, 34, 8, 8, 2, 16, 1, 42, 2, 8, 1],
        &[
            8, 9, 16, 2, 24, 11, 34, 20, 8, 3, 16, 1, 24, 2, 32, 1, 42, 10, 8, 100, 16, 100, 24,
            30, 32, 100, 40, 5,
        ],
    ];
    for frame in cast_frames {
        write_frame(&mut peer, frame).await?;
    }
    wait_feedback(&mut view, &link, "Spell cast").await?;
    tokio::time::timeout(WAIT, async {
        while link.actor_vitals() != Some(vitals(30)) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(link.actor_vitals(), Some(vitals(30)));
    // Sample at the resume instant so neither the prior timer nor the new
    // sparse update can age while the live session processes the cast.
    assert_eq!(
        spell_icons(),
        [(HEAL.get(), 1000, 1000), (PRIOR_CAST.get(), 60_000, 1000)]
    );

    assert!(link.spell_bar_bind(&[
        String::new(),
        UNKNOWN.to_string(),
        String::new(),
        String::new()
    ]));
    let slot = NonZeroU32::new(2).ok_or("second slot")?;
    let refusal_frames: [(&[u8], &str); 6] = [
        (
            &[8, 8, 16, 2, 24, 12, 34, 8, 8, 3, 16, 1, 42, 2, 8, 5],
            "Not enough mana",
        ),
        (
            &[8, 8, 16, 2, 24, 13, 34, 8, 8, 4, 16, 1, 42, 2, 8, 6],
            "Not enough soul",
        ),
        (
            &[8, 8, 16, 2, 24, 14, 34, 8, 8, 5, 16, 1, 42, 2, 8, 7],
            "Spell not available",
        ),
        (
            &[8, 8, 16, 2, 24, 15, 34, 8, 8, 6, 16, 1, 42, 2, 8, 8],
            "Select a target first",
        ),
        (
            &[8, 8, 16, 2, 24, 16, 34, 8, 8, 7, 16, 1, 42, 2, 8, 9],
            "Illegal target",
        ),
        (
            &[8, 8, 16, 2, 24, 17, 34, 8, 8, 8, 16, 2, 42, 2, 8, 10],
            "Spells unavailable",
        ),
    ];
    for (index, (frame, feedback)) in refusal_frames.into_iter().enumerate() {
        link.cast_spell_slot(slot);
        cast_command(&mut peer, 2, 3 + u64::try_from(index)?, UNKNOWN).await?;
        write_frame(&mut peer, frame).await?;
        wait_feedback(&mut view, &link, feedback).await?;
        assert_eq!(link.actor_vitals(), Some(vitals(30)));
    }

    // The mixed slot skips a spell on a known cooldown, so wait until the heal is ready again.
    tokio::time::timeout(WAIT, async {
        while link
            .cooldown_bar_icons_at(std::time::Instant::now())
            .iter()
            .any(|icon| icon.remaining_ms > 0 && (icon.group || icon.id == HEAL.get()))
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await?;
    link.cast_spell_slot(HEAL);
    cast_command(&mut peer, 2, 9, HEAL).await?;
    // Generation 1 vitals with zero mana, arriving while generation 2 awaits its result.
    write_frame(
        &mut peer,
        &[
            8, 9, 16, 1, 24, 18, 34, 18, 8, 3, 16, 2, 24, 3, 32, 1, 42, 8, 8, 100, 16, 100, 32,
            100, 40, 5,
        ],
    )
    .await?;
    tokio::time::timeout(WAIT, task).await??;
    assert_eq!(link.actor_vitals(), Some(vitals(30)));
    assert_eq!(
        peer.read(&mut [0]).await?,
        0,
        "stale frame must terminate the exchange without a rune fallback"
    );
    Ok(())
}
