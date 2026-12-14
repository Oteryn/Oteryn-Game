//! Player native icons must not turn a valid appearance carrier into a rejected actor.
use super::*;
#[test]
fn srx3_native_creature_icons_real_session_retains_player_outfit_bindings() -> Result<(), BoxError>
{
    assert_native_icons_appearance(false)
}

#[test]
fn forge_stacks_survive_native_creature_icons_through_session_admission() -> Result<(), BoxError> {
    assert_native_icons_appearance(true)
}

fn assert_native_icons_appearance(with_forge: bool) -> Result<(), BoxError> {
    block_on(async {
        use oteryn_protocol_oteryn::world_spatial_entities as wire;
        let (mut appearance, mut entity, _) = appearance_fixture::snapshot()?;
        let EntityDetail::Actor {
            direction,
            appearance_ref,
            health_percent,
        } = entity.detail
        else {
            return Err("fixture actor".into());
        };
        entity.detail = EntityDetail::ActorWithIcons {
            direction,
            appearance_ref,
            health_percent,
            icons: wire::NativeCreatureIcons::new(&[
                wire::NativeCreatureIcon {
                    category: 0,
                    id: 2,
                    count: 0,
                },
                wire::NativeCreatureIcon {
                    category: 0,
                    id: 22,
                    count: 4,
                },
            ])
            .map_err(|error| format!("{error:?}"))?,
        };
        let fields = wire::EntityFields::selected(&[6, wire::CAPABILITY_NATIVE_CREATURE_ICONS_V1]);
        let mut entities = vec![entity];
        let mut selected = vec![6, 25, wire::CAPABILITY_NATIVE_CREATURE_ICONS_V1];
        if with_forge {
            selected.push(appearance::CAPABILITY_FORGE_CREATURE_V1);
            selected.sort_unstable();
            let mut creature = entity;
            creature.kind = EntityKind::Creature;
            creature.entity.identity = [0xb0; 16];
            let EntityDetail::ActorWithIcons {
                appearance_ref,
                icons,
                ..
            } = &mut creature.detail
            else {
                return Err("fixture actor with icons".into());
            };
            *appearance_ref = 2;
            *icons = wire::NativeCreatureIcons::new(&[wire::NativeCreatureIcon {
                category: 1,
                id: 7,
                count: 0,
            }])
            .map_err(|error| format!("{error:?}"))?;
            let mut binding = appearance.bindings[0].clone();
            binding.entity = creature.entity;
            binding.appearance_ref = *appearance_ref;
            binding.forge_stacks = Some(5);
            appearance.high_water = *appearance_ref;
            appearance.bindings.push(binding);
            entities.push(creature);
        }
        let snapshot = wire::WorldSpatialEntitiesSnapshot {
            content_generation: CONTENT_GENERATION,
            actor_position: at(0, 0),
            own_identity: OWN,
            entities,
        };
        let bytes = wire::encode_world_spatial_entities_snapshot_with_fields(
            &snapshot,
            fields,
            &wire::EntityLights::new(),
        )
        .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            wire::decode_world_spatial_entities_snapshot_with_fields(&bytes, fields)
                .map_err(|error| format!("{error:?}"))?
                .0,
            snapshot
        );
        let domain = (
            21,
            1,
            1,
            appearance.encode().map_err(|error| format!("{error:?}"))?,
        );
        let (client, mut server) = tokio::io::duplex(256 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                CLIENT_SUPPORTED_CAPABILITIES,
                &selected,
                &[],
                (SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2, bytes),
                &[domain],
            )
            .await?;
            let mut rest = Vec::new();
            server.read_to_end(&mut rest).await?;
            Ok::<_, BoxError>(())
        });
        let session = Session::admit(client, entity_admission()?)
            .await
            .map_err(|error| format!("native icon player admission: {error:?}"))?;
        let visible = session.visible_appearances();
        assert_eq!(visible[0].entity.detail, entity.detail);
        assert!(
            visible[0].look.is_some(),
            "native icons must preserve exact entity appearance binding"
        );
        if with_forge {
            let creature = visible
                .iter()
                .find(|entry| entry.entity.kind == EntityKind::Creature)
                .ok_or("missing visible creature")?;
            assert_eq!(creature.entity.detail, snapshot.entities[1].detail);
            assert_eq!(creature.forge_stacks, Some(5));
        }
        drop(session);
        peer.await??;
        Ok(())
    })?
}
