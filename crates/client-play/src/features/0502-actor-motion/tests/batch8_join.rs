//! A join with what the shared one leaves out: any floor, the hour of the day and effects.
use super::*;
use oteryn_session::read_frame;
use wire::{
    entity_names,
    presentation::{self, PresentationEvent, PresentationEventKind, PresentationSource},
    world_clock::{self, WorldClock},
    world_object,
};

/// The night of the reference: World light 40 of 255, without a colour of its own.
pub(super) const NIGHT: WorldClock = WorldClock {
    tibian_minute: 0,
    light_level: 40,
    light_color: 215,
};
/// The full light of the day.
pub(super) const NOON: WorldClock = WorldClock {
    tibian_minute: 720,
    light_level: 255,
    light_color: 215,
};

/// What the server selects and sends when the player joins.
pub(super) struct Join {
    pub(super) caps: &'static [u32],
    pub(super) own: ActorPosition,
    /// Whether the creature and the NPC are there.
    pub(super) others: bool,
    pub(super) map: Option<WorldMapViewSnapshot>,
    pub(super) clock: WorldClock,
}

const fn domain(
    domain_id: u32,
    revision: u64,
    snapshot_type: u32,
    payload: &[u8],
) -> wire::DomainSnapshot<'_> {
    wire::DomainSnapshot {
        domain_id,
        revision,
        snapshot_type,
        payload,
    }
}

/// The player and the `others` around it. White leaves the artwork of the outfits as it is.
async fn send(peer: &mut DuplexStream, join: &Join, others: &[Remote]) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: join.caps,
        })?,
    )
    .await?;
    let own = EntityRef {
        identity: id(4),
        generation: 1,
    };
    let context = appearance::Context {
        content_generation: [1; 32],
        cosmetics_digest: [2; 32],
    };
    let binding = |entity, appearance_ref, look_type| appearance::Binding {
        context,
        appearance_ref,
        entity,
        root_revision: 1,
        condition_revision: 1,
        owner_time_us: 1,
        look: appearance::Look::Outfit {
            look_type,
            colours: [0; 4],
            addons: 0,
        },
        selection_revision: None,
        forge_stacks: None,
    };
    let mut bindings = vec![binding(own, 1, 128)];
    bindings.extend(
        (2..)
            .zip(others)
            .map(|(reference, other)| binding(other.entity.entity, reference, other.look_type)),
    );
    let mut snapshot = entities::WorldSpatialEntitiesSnapshot {
        content_generation: context.content_generation,
        actor_position: join.own,
        own_identity: own.identity,
        entities: vec![WorldSpatialEntity {
            entity: own,
            position: join.own,
            kind: EntityKind::Player,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
            display_name: join
                .caps
                .contains(&entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2)
                .then(|| EntityDisplayName::new("Player"))
                .transpose()
                .map_err(|error| format!("name: {error:?}"))?,
            motion: Some(ActorMotion::default()),
        }],
    };
    snapshot
        .entities
        .extend(others.iter().map(|other| other.entity));
    let visibility = entities::encode_world_spatial_entities_snapshot_with_fields(
        &snapshot,
        entities::EntityFields::selected(join.caps),
        &entities::EntityLights::new(),
    )
    .map_err(|error| format!("visibility: {error:?}"))?;
    let appearance = appearance::Snapshot {
        catalogue: appearance::Catalogue {
            context,
            root_revision: 1,
            selected: None,
            palette: vec![[255; 3]],
            outfits: vec![appearance::OutfitOption {
                key: "citizen".into(),
                look_type: 128,
                permitted_addons: 0,
            }],
            mounts: Vec::new(),
        },
        high_water: u32::try_from(bindings.len())?,
        bindings,
    }
    .encode()
    .map_err(|error| format!("appearance: {error:?}"))?;
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("overlay: {error:?}"))?;
    let map = join
        .map
        .as_ref()
        .map(world_map::encode_world_map_snapshot)
        .transpose()
        .map_err(|error| format!("map: {error:?}"))?;
    let inventory = item_view::encode_character_inventory_with_appearances(
        &item_view::CharacterInventory::default(),
        false,
        false,
    )
    .map_err(|error| format!("inventory: {error:?}"))?;
    let container = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("container: {error:?}"))?;
    let clock =
        world_clock::encode_world_clock(join.clock).map_err(|error| format!("clock: {error:?}"))?;
    let effects = presentation::encode_presentation_snapshot();
    let cooldowns = presentation::encode_actor_cooldowns(&presentation::ActorCooldowns {
        server_now_ms: 1,
        rtt_ms: None,
        entries: Vec::new(),
    })
    .map_err(|error| format!("cooldowns: {error:?}"))?;
    let mut domains = vec![
        domain(
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            1,
            entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &visibility,
        ),
        domain(
            appearance::STATE_DOMAIN_APPEARANCE,
            1,
            appearance::SNAPSHOT_TYPE_APPEARANCE,
            &appearance,
        ),
        map.as_deref().map_or_else(
            || {
                domain(
                    world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                    1,
                    world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    &overlay,
                )
            },
            |map| {
                domain(
                    world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                    1,
                    world_map::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                    map,
                )
            },
        ),
    ];
    if join.caps.contains(&item_view::CAPABILITY_ITEM_VIEW_MOVE_V1) {
        domains.push(domain(
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            0,
            item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
            &inventory,
        ));
        domains.push(domain(
            item_view::STATE_DOMAIN_OPEN_CONTAINER,
            0,
            item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
            &container,
        ));
    }
    if join.caps.contains(&world_clock::CAPABILITY_WORLD_LIGHT_V1) {
        domains.push(domain(
            world_clock::STATE_DOMAIN_WORLD_CLOCK,
            1,
            world_clock::SNAPSHOT_TYPE_WORLD_CLOCK_V1,
            &clock,
        ));
    }
    if join
        .caps
        .contains(&presentation::CAPABILITY_PRESENTATION_V1)
    {
        domains.push(domain(
            presentation::STATE_DOMAIN_WORLD_PRESENTATION,
            1,
            presentation::SNAPSHOT_TYPE_WORLD_PRESENTATION_V1,
            &effects,
        ));
        domains.push(domain(
            presentation::STATE_DOMAIN_ACTOR_COOLDOWNS,
            1,
            presentation::SNAPSHOT_TYPE_ACTOR_COOLDOWNS_V1,
            &cooldowns,
        ));
    }
    if join
        .caps
        .contains(&presentation::CAPABILITY_ITEM_EFFECTS_V1)
    {
        domains.push(domain(presentation::STATE_DOMAIN_ITEM_EFFECTS, 1, 1, &[]));
    }
    domains.sort_unstable_by_key(|domain| domain.domain_id);
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn admit(mut view: PlayView, others: &[Remote], join: &Join) -> Result<Client, Failure> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"grant",
                client_build_id: "remote-actor-test",
                supported_capabilities: join.caps,
                deadline: DEADLINE,
            },
        ),
        send(&mut peer, join, others),
    );
    joined?;
    let session = session?;
    view = view.with_join_scene(&session)?;
    let (link, commands, outbox) = play_channel();
    tokio::spawn(run_session(session, commands, outbox));
    while link.riding().is_none() {
        tokio::task::yield_now().await;
    }
    let mut client = Client {
        peer,
        link,
        view,
        caps: join.caps,
        sequence: 0,
        revisions: BTreeMap::new(),
    };
    client.poll()?;
    if join.caps.contains(&world_clock::CAPABILITY_WORLD_LIGHT_V1) {
        let clock = Some(join.clock);
        client.until(|view| view.world_clock == clock).await?;
    }
    Ok(client)
}

/// Runs `scenario` in the joined client. The creature and the NPC are given to it even when the
/// server does not show them.
pub(super) fn joined<T>(
    join: Join,
    scenario: impl FnOnce(Client, [Remote; 2]) -> T + Send + 'static,
) -> TestResult
where
    T: Future<Output = TestResult> + 'static,
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> TestResult {
            let remotes = remotes()?;
            // Load the artwork before the connection, whose silence deadline runs in real time.
            let own = TileCoord::new(join.own.x, join.own.y);
            let mut view = PlayView::new(own, join.own.floor, &[])?;
            if join.map.is_none() {
                view.set_world(anomalies::ground()?)?;
            }
            view.scene.prime_visual_assets(asset_root());
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(60), async {
                    let others = if join.others { &remotes[..] } else { &[] };
                    let client = admit(view, others, &join).await?;
                    scenario(client, remotes).await
                })
                .await?
            })
        })?
        .join()
        .map_err(|_| "client test panicked")?
}

impl Client {
    /// The light on the ground of `tile` on the player's floor, as the shader gets it for the
    /// quad drawn there. The floors below are drawn first and dimmed.
    pub(super) fn batch8_light(&self, tile: TileCoord) -> Result<[u8; 3], Failure> {
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let at = scene.view().tile_to_screen(tile);
        let own: Vec<_> = scene
            .floor_quad_ranges()
            .iter()
            .filter(|(_, floor)| *floor == self.view.floor)
            .map(|(range, _)| range)
            .collect();
        let batch = scene.sprites();
        let (index, quad) = batch
            .instances()
            .iter()
            .enumerate()
            .find(|(index, quad)| {
                own.iter().any(|range| range.contains(index))
                    && quad.size == [side; 2]
                    && near(quad.position, at)
            })
            .ok_or("nothing is drawn on the tile")?;
        let layer = oteryn_renderer::lighting::QuadLayer::Overlay;
        let [red, green, blue, _] = batch.lighting.quad_tint(quad, index, layer);
        // The shader gets linear light.
        Ok([red, green, blue].map(|linear| {
            let encoded = if linear <= 0.003_130_8 {
                linear * 12.92
            } else {
                1.055 * linear.powf(1. / 2.4) - 0.055
            };
            (encoded * 255.).round() as u8
        }))
    }

    /// One colour level either way is rounding.
    pub(super) fn batch8_assert_light(
        &self,
        (x, y): (i32, i32),
        expected: [u8; 3],
        when: &str,
    ) -> TestResult {
        let light = self.batch8_light(TileCoord::new(x, y))?;
        let same = light
            .iter()
            .zip(expected)
            .all(|(light, expected)| light.abs_diff(expected) <= 1);
        assert!(same, "{when}: {light:?} at {x},{y}, not {expected:?}");
        Ok(())
    }

    /// The server plays `effects` on `position` in this order; returns when they started.
    pub(super) async fn batch8_send_effects(
        &mut self,
        position: ActorPosition,
        effects: &[u32],
    ) -> Result<Instant, Failure> {
        let events: Vec<_> = (1..)
            .zip(effects)
            .map(|(emission_ordinal, effect_id)| PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal,
                kind: PresentationEventKind::MagicEffect {
                    position,
                    effect_id: *effect_id,
                    source: PresentationSource::Others,
                },
            })
            .collect();
        let payload = presentation::encode_presentation_batch(&events)
            .map_err(|error| format!("effects: {error:?}"))?;
        self.send_delta(
            presentation::STATE_DOMAIN_WORLD_PRESENTATION,
            presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
            &payload,
        )
        .await?;
        let count = effects.len();
        self.until(|view| view.visuals.len() == count).await?;
        let started = self.view.visuals.iter().map(|cue| cue.received).max();
        started.ok_or_else(|| "no effect".into())
    }
}
