//! Native play feature replay through the production Session and wire codecs.
use oteryn_client::play::{PlayEvent, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::item_view::{CharacterInventory, ItemEntry, STATE_DOMAIN_CHARACTER_INVENTORY};
use wire::party::{PartyDisposition, PartyEntry, PartyListEntity, PartyResult};
use wire::presentation::{self, PresentationEventKind};
use wire::world_map::{self, MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader};
use wire::world_object::{self, UseDisposition, UseIntent, UseTarget};
use wire::world_spatial::{ActorPosition, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection};
use wire::world_spatial_entities as entities;
use wire::world_spatial_entities::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 11, 15, 18, 22, 23, 30, 42, 461];
const DEADLINE: Duration = Duration::from_secs(10);
// Domain-19 payloads from the live companion rune PostgreSQL dispatch cases.
const CONVINCE_EFFECT: &[u8] = &[
    10, 20, 8, 1, 16, 1, 26, 14, 10, 8, 8, 200, 1, 16, 200, 1, 24, 14, 16, 13, 24, 1, 10, 20, 8, 2,
    16, 1, 58, 14, 10, 8, 8, 200, 1, 16, 200, 1, 24, 14, 16, 10, 24, 1,
];
const ANIMATE_EFFECT: &[u8] = &[
    10, 20, 8, 1, 16, 1, 26, 14, 10, 8, 8, 202, 1, 16, 200, 1, 24, 14, 16, 13, 24, 1, 10, 20, 8, 2,
    16, 1, 58, 14, 10, 8, 8, 200, 1, 16, 200, 1, 24, 14, 16, 10, 24, 1,
];
const RUNE: NonZeroU64 = NonZeroU64::MIN;
const CORPSE: NonZeroU64 = NonZeroU64::MIN.saturating_add(2);
const CASTER: ActorPosition = ActorPosition {
    x: 100,
    y: 100,
    floor: 7,
};
const TARGET: ActorPosition = ActorPosition { x: 101, ..CASTER };
const PLAYER: EntityRef = EntityRef {
    identity: identity(1),
    generation: 1,
};
const RAT: EntityRef = EntityRef {
    identity: identity(2),
    generation: 1,
};
const SKELETON: EntityRef = EntityRef {
    identity: identity(3),
    generation: 1,
};

const fn identity(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

#[test]
fn convince_projects_exact_target_as_a_summon_with_one_charge_and_effect() -> Result<(), Error> {
    play(false)
}

#[test]
fn animate_projects_one_skeleton_and_removes_the_corpse_with_one_charge_and_effect()
-> Result<(), Error> {
    play(true)
}

fn play(animate: bool) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async { tokio::time::timeout(DEADLINE, scenario(animate)).await? })
        })?
        .join()
        .map_err(|_| "native play replay panicked")?
}

async fn scenario(animate: bool) -> Result<(), Error> {
    let (stream, peer) = tokio::io::duplex(64 * 1024);
    let (release, released) = tokio::sync::oneshot::channel();
    let client = async {
        let session = Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&identity(41))?,
                admission_material: b"c16c-wire-replay",
                client_build_id: "c16c-wire-replay",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            },
        )
        .await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, commands, outbox));
        let mut view = PlayView::new(TileCoord::new(CASTER.x, CASTER.y), CASTER.floor, &[])?;
        let mut map_ready = false;
        let mut actors_ready = false;
        while !map_ready || !actors_ready || link.inventory_panel().inventory.is_none() {
            if let Some(pushed) = next_push(&link)? {
                if let Some(actors) = &pushed.entities {
                    assert_eq!(
                        actors
                            .iter()
                            .find(|actor| actor.position == TARGET)
                            .map(|actor| actor.entity),
                        (!animate).then_some(RAT)
                    );
                    actors_ready = true;
                }
                if let Some(map) = &pushed.map {
                    let target = map
                        .tiles
                        .iter()
                        .find(|tile| tile.position.x == TARGET.x && tile.position.y == TARGET.y)
                        .ok_or("initial target tile")?;
                    assert_eq!(target.items, tile(animate).items);
                    map_ready = true;
                }
                view.apply_pushed(&pushed)?;
            }
            tokio::task::yield_now().await;
        }
        let initial = link
            .inventory_panel()
            .inventory
            .ok_or("initial inventory")?;
        assert_eq!(
            initial.entries,
            [rune(NonZeroU32::new(3).ok_or("charge count")?)]
        );
        assert_eq!(view.own(), TileCoord::new(CASTER.x, CASTER.y));
        assert!(link.inventory_select(RUNE));
        assert!(link.inventory_use_rune());
        view.primary_click(TileCoord::new(TARGET.x, TARGET.y), &link)?;

        let mut effects = Vec::new();
        let mut map = None;
        let mut visible = None;
        let mut queried = false;
        loop {
            if let Some(pushed) = next_push(&link)? {
                effects.extend(pushed.visuals.iter().filter_map(|event| match event {
                    PresentationEventKind::MagicEffect {
                        position,
                        effect_id: 13,
                        ..
                    } => Some(*position),
                    _ => None,
                }));
                if let Some(window) = &pushed.map {
                    map = window
                        .tiles
                        .iter()
                        .find(|tile| tile.position.x == TARGET.x && tile.position.y == TARGET.y)
                        .map(|tile| tile.items.clone());
                }
                if let Some(actors) = &pushed.entities {
                    visible = Some(
                        actors
                            .iter()
                            .filter(|actor| actor.kind == EntityKind::Creature)
                            .map(|actor| actor.entity)
                            .collect::<Vec<_>>(),
                    );
                }
                view.apply_pushed(&pushed)?;
            }
            if !queried && !effects.is_empty() {
                link.party_request(oteryn_client_ui::party::Intent::Refresh);
                queried = true;
            }
            if let Some(state) = link.party_panel().state {
                let member = state.members.first().ok_or("party owner")?;
                let expected = if animate { SKELETON } else { RAT };
                assert_eq!(
                    member
                        .list
                        .iter()
                        .map(|entry| (entry.entity, entry.summon))
                        .collect::<Vec<_>>(),
                    [(PLAYER, false), (expected, true)]
                );
                assert_eq!(state.members.len(), 1);
                assert_eq!(effects, [if animate { TARGET } else { CASTER }]);
                if animate {
                    assert_eq!(map.ok_or("reduced corpse tile")?, tile(false).items);
                    assert_eq!(visible.ok_or("reduced Skeleton appearance")?, [SKELETON]);
                }
                let inventory = link
                    .inventory_panel()
                    .inventory
                    .ok_or("updated inventory")?;
                assert_eq!(
                    inventory.entries,
                    [rune(NonZeroU32::new(2).ok_or("charge count")?)]
                );
                assert!(!link.use_with_armed());
                break;
            }
            tokio::task::yield_now().await;
        }

        drop(link);
        release.send(()).map_err(|_| "wire replay closed early")?;
        task.await?;
        Ok::<(), Error>(())
    };
    let server = async {
        let peer = replay(peer, animate).await?;
        released.await?;
        drop(peer);
        Ok::<(), Error>(())
    };
    tokio::try_join!(client, server)?;
    Ok(())
}

fn next_push(
    link: &oteryn_client::play::PlayLink,
) -> Result<Option<Box<oteryn_client::play::Pushed>>, Error> {
    match link.poll() {
        Some(PlayEvent::Pushed(pushed)) => Ok(Some(pushed)),
        Some(PlayEvent::Ended(error)) => Err(format!("play session ended: {error:?}").into()),
        _ => Ok(None),
    }
}

fn rune(count: NonZeroU32) -> ItemEntry {
    ItemEntry {
        handle: RUNE,
        item_definition_ref: NonZeroU32::MIN,
        appearance_id: 0,
        count,
        sub_type: 0,
    }
}

fn inventory(count: u32) -> Result<Vec<u8>, Error> {
    let item = rune(NonZeroU32::new(count).ok_or("positive rune count")?);
    let backpack = ItemEntry {
        handle: NonZeroU64::new(2).ok_or("backpack handle")?,
        count: NonZeroU32::MIN,
        ..item
    };
    wire::item_view::encode_character_inventory(&CharacterInventory {
        main_backpack: Some(backpack),
        entries: vec![item],
        ..Default::default()
    })
    .map_err(|error| format!("{error:?}").into())
}

fn actor(
    reference: EntityRef,
    kind: EntityKind,
    position: ActorPosition,
    appearance_ref: u32,
) -> WorldSpatialEntity {
    WorldSpatialEntity {
        entity: reference,
        kind,
        position,
        motion: None,
        display_name: None,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref,
            health_percent: 100,
        },
    }
}

fn tile(corpse: bool) -> MapTile {
    let mut items = vec![MapItem {
        definition: MapDefinition::Item(NonZeroU32::MIN),
        count: 1,
        sub_type: 0,
        origin: MapOrigin::BaseOrdinal {
            ordinal: 0,
            object_revision: 0,
        },
        appearance_id: 0,
    }];
    if corpse {
        items.push(MapItem {
            origin: MapOrigin::Handle(CORPSE),
            appearance_id: 3994,
            ..items[0]
        });
    }
    MapTile {
        position: TARGET,
        items,
        more: false,
        ground_speed: 150,
    }
}

async fn replay(mut peer: DuplexStream, animate: bool) -> Result<DuplexStream, Error> {
    use wire::CommandStatus::{Accepted, DuplicateReplay};
    use wire::DomainSnapshot;
    let header = MapViewHeader {
        content_generation: [1; 32],
        bundle_digest: [2; 32],
        reset_epoch: 0,
        origin: CASTER,
        first_visible_floor: 7,
    };
    read_frame(&mut peer).await?;
    let hello = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&identity(50))?,
        world_id: wire::WorldId::decode(&identity(42))?,
        channel_id: wire::ChannelId::decode(&identity(43))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: CAPS,
    })?;
    write_frame(&mut peer, &hello).await?;
    let mut visible = vec![actor(PLAYER, EntityKind::Player, CASTER, 128)];
    if !animate {
        visible.push(actor(RAT, EntityKind::Creature, TARGET, 21));
    }
    let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &entities::WorldSpatialEntitiesSnapshot {
            content_generation: header.content_generation,
            actor_position: CASTER,
            own_identity: PLAYER.identity,
            entities: visible,
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let map = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
        header,
        tiles: vec![
            MapTile {
                position: CASTER,
                ..tile(false)
            },
            tile(animate),
        ],
    })
    .map_err(|error| format!("{error:?}"))?;
    let cooldowns = presentation::encode_actor_cooldowns(&presentation::ActorCooldowns {
        server_now_ms: 0,
        rtt_ms: None,
        entries: Vec::new(),
    })
    .map_err(|error| format!("{error:?}"))?;
    let snapshot = |domain_id, payload| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    };
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            snapshot(STATE_DOMAIN_CHARACTER_INVENTORY, &inventory(3)?),
            snapshot(world_map::STATE_DOMAIN_WORLD_MAP_VIEW, &map),
            snapshot(presentation::STATE_DOMAIN_WORLD_PRESENTATION, &[]),
            snapshot(presentation::STATE_DOMAIN_ACTOR_COOLDOWNS, &cooldowns),
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }

    let command = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&command)?.client_command(1)?;
    assert_eq!(command.command_id, 1);
    assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
    let expected_use = UseIntent {
        target: UseTarget::Item(RUNE),
        use_with: (!animate).then_some(RAT),
        use_with_map_item: None,
        use_with_position: animate.then_some(wire::actor_spell::SpellTargetPosition {
            x: TARGET.x,
            y: TARGET.y,
            floor: TARGET.floor,
        }),
    };
    assert_eq!(
        command.payload,
        world_object::encode_item_use_intent(&expected_use)
            .map_err(|error| format!("{error:?}"))?
    );

    let result = world_object::encode_use_result(UseDisposition::Committed)
        .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, 2, 1, Accepted, &result)?,
    )
    .await?;
    let mut sequence = 2;
    let mut updates = vec![(STATE_DOMAIN_CHARACTER_INVENTORY, 1, inventory(2)?)];
    if animate {
        updates.push((
            world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
            1,
            world_map::encode_world_map_delta(
                &header,
                &world_map::WorldMapViewDelta {
                    header,
                    tiles: vec![tile(false)],
                    cleared: Vec::new(),
                },
            )
            .map_err(|error| format!("{error:?}"))?,
        ));
        updates.push((
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            entities::encode_world_spatial_entities_delta_with_item_handles(
                &entities::WorldSpatialEntitiesDelta {
                    content_generation: header.content_generation,
                    actor_position: CASTER,
                    update: Vec::new(),
                    enter: vec![actor(SKELETON, EntityKind::Creature, TARGET, 33)],
                    leave: Vec::new(),
                },
            )
            .map_err(|error| format!("{error:?}"))?,
        ));
    }
    updates.push((
        presentation::STATE_DOMAIN_WORLD_PRESENTATION,
        1,
        if animate {
            ANIMATE_EFFECT
        } else {
            CONVINCE_EFFECT
        }
        .to_vec(),
    ));
    for (domain, delta_type, payload) in updates {
        sequence += 1;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, sequence, domain, 1, 2, delta_type, &payload)?,
        )
        .await?;
    }

    let query = read_frame(&mut peer).await?;
    let query = wire::decode_wire_envelope(&query)?.client_command(1)?;
    assert_eq!(
        (query.command_id, query.command_type),
        (2, wire::party::COMMAND_TYPE_PARTY_QUERY)
    );
    sequence += 1;
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, sequence, 1, DuplicateReplay, &result)?,
    )
    .await?;
    let member = |entity, name: &str, summon| PartyListEntity {
        entity,
        name: name.into(),
        vocation: 0,
        summon,
        distance: 0,
        health_percent: None,
        mana_percent: None,
        skull: None,
        portrait: None,
        portrait_colours: Default::default(),
    };
    let party = wire::party::encode_party_result(&PartyResult {
        disposition: PartyDisposition::Ok,
        shared_xp_enabled: false,
        invitations: Vec::new(),
        members: vec![PartyEntry {
            handle: 1,
            name: "Druid".into(),
            leader: true,
            expires_at: 0,
            party_spell_remaining_ms: None,
            channel: None,
            list: vec![
                member(PLAYER, "Druid", false),
                if animate {
                    member(SKELETON, "Skeleton", true)
                } else {
                    member(RAT, "Rat", true)
                },
            ],
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, sequence + 1, 2, Accepted, &party)?,
    )
    .await?;
    Ok(peer)
}
