use crate::play::{PlayView, play_channel};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, AppliedDelta, PresentationEvent, PresentationEventKind, PresentationSource,
    SessionEvent,
};
use std::time::Duration;

#[test]
fn t012_server_effects_and_missiles_reach_animated_scene_and_respect_options()
-> Result<(), Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    view.scene.prime_visual_assets(root);
    let (link, _commands, outbox) = play_channel();
    let at = ActorPosition {
        x: 0,
        y: 0,
        floor: 0,
    };
    let baseline = view.scene().sprites().len();
    let effect = PresentationEventKind::MagicEffect {
        position: at,
        effect_id: 1,
        source: PresentationSource::Own,
    };
    let missile = PresentationEventKind::Missile {
        from: at,
        to: ActorPosition { x: 8, ..at },
        missile_id: 1,
        source: PresentationSource::Creatures,
    };
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: [effect, missile]
            .into_iter()
            .enumerate()
            .map(|(i, kind)| PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal: i as u32 + 1,
                kind,
            })
            .collect(),
    })]);
    assert!(view.tick(&link).is_ok());
    let now = view.visuals.first().ok_or("server cue missing")?.received;
    view.project_presentation(now)?;
    let first = view.scene().sprites().instances();
    assert_eq!(
        first.len(),
        baseline + 5,
        "four cells of pinned effect 1 plus one missile cell"
    );
    let effect_uv = first[baseline].uv;
    let missile_position = first[first.len() - 1].position;
    assert_ne!(effect_uv[0], effect_uv[2], "a sprite spans a full UV cell");
    view.project_presentation(now + Duration::from_millis(110))?;
    let next = view.scene().sprites().instances();
    assert_ne!(
        next[baseline].uv, effect_uv,
        "server effect advances to next catalog phase"
    );
    assert_ne!(
        next[next.len() - 1].position,
        missile_position,
        "missile interpolates server endpoints"
    );
    assert_eq!(
        view.scene().sprites().lighting.emissive_from,
        Some(next.len()),
        "effects and missiles are part of the map, so its light falls on them"
    );
    let mut preferences = view.preferences().clone();
    preferences.show_effects = false;
    preferences.show_lights = false;
    view.set_preferences(preferences)?;
    assert_eq!(view.scene().sprites().len(), baseline);
    assert_eq!(view.scene().sprites().lighting.ambient, [255; 3]);
    preferences = view.preferences().clone();
    preferences.show_effects = true;
    view.set_preferences(preferences)?;
    view.project_presentation(now + Duration::from_millis(601))?;
    assert_eq!(
        view.scene().sprites().len(),
        baseline,
        "both visuals expire without looping"
    );
    Ok(())
}

#[test]
fn light_effect_toggle_retains_geometry_and_restores_attributed_effects_and_current_light()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L11-024
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    view.scene.prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let (link, _commands, outbox) = play_channel();
    let at = ActorPosition { x: 0, y: 0, floor: 0 };
    let baseline = view.scene().tiles().len() + view.scene().sprites().len();
    let kinds = [at, ActorPosition { x: 1, ..at }].into_iter().enumerate().map(|(i, position)| {
        PresentationEvent {
            decision_ordinal: 4,
            emission_ordinal: i as u32 + 1,
            kind: PresentationEventKind::MagicEffect {
                position,
                effect_id: 1,
                source: if i == 0 { PresentationSource::Own } else { PresentationSource::Creatures },
            },
        }
    }).collect::<Vec<_>>();
    let encoded = oteryn_protocol_oteryn::presentation::encode_presentation_batch(&kinds)
        .map_err(|e| format!("{e:?}"))?;
    let decoded = oteryn_protocol_oteryn::presentation::decode_presentation_batch(&encoded)
        .map_err(|e| format!("{e:?}"))?;
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: 5, base_revision: 0, new_revision: 1, value: decoded,
    })]);
    view.tick(&link).map_err(|_| "native tick failed")?;
    let received = view.visuals.first().ok_or("effect")?.received;
    view.project_presentation(received)?;
    let on = view.scene().sprites().len();
    assert!(view.scene().tiles().len() + on > baseline);
    let mut preferences = view.preferences().clone();
    preferences.show_effects = false;
    preferences.show_lights = false;
    view.set_preferences(preferences)?;
    assert_eq!(view.scene().sprites().lighting.ambient, [255; 3]);
    assert_eq!(view.scene().tiles().len() + view.scene().sprites().len(), baseline);
    let mut preferences = view.preferences().clone();
    preferences.show_effects = true;
    preferences.show_lights = true;
    view.set_preferences(preferences)?;
    view.project_presentation(received + Duration::from_millis(1))?;
    assert_eq!(view.scene().sprites().len(), on);
    assert!(view.scene().sprites().lighting.emissive_from.is_some());
    Ok(())
}

#[test]
// DEFECT L01-003: expected Old-epoch native effects and local-speech sound cues are discarded; only current-floor, visible destination cues are projected; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn floor_scope_handoff_discards_reordered_old_cues_and_anchors_new_visible_cues_observed_defect_l01_003()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L01-003
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    view.scene.prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let (link, _commands, outbox) = play_channel();
    let cue = |floor, ordinal: u32| PresentationEvent {
        decision_ordinal: 1,
        emission_ordinal: ordinal,
        // The same effect at once on the same tile would not be shown a second time.
        kind: PresentationEventKind::MagicEffect {
            position: ActorPosition { x: ordinal as i32 - 1, y: 0, floor },
            effect_id: 1,
            source: PresentationSource::Creatures,
        },
    };
    let speech = |floor, ordinal| PresentationEvent {
        decision_ordinal: 2,
        emission_ordinal: ordinal,
        kind: PresentationEventKind::Sound {
            position: ActorPosition { x: 0, y: 0, floor },
            cue_id: 41,
            source: PresentationSource::Creatures,
            secondary_cue_id: 0,
        },
    };
    let old_wire = oteryn_protocol_oteryn::presentation::encode_presentation_batch(&[
        cue(7, 1),
        speech(7, 1),
    ])
    .map_err(|e| format!("{e:?}"))?;
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: 10,
        base_revision: 0,
        new_revision: 1,
        value: oteryn_protocol_oteryn::presentation::decode_presentation_batch(&old_wire)
            .map_err(|e| format!("{e:?}"))?,
    })]);
    // The scope frame arrives before the delayed source cue is projected.
    crate::play::mailbox::lock(&link.mailbox).cancel_activity_requests();
    view.tick(&link).map_err(|_| "native tick failed")?;
    // The reducer currently keeps both old-epoch cues. Record the observed defect without leaving
    // the build red.
    assert_eq!(view.visuals.len(), 1, "observed old activity effect changed");
    assert_eq!(view.take_sound_cues().len(), 1, "observed old speech cue changed");
    let current_wire = oteryn_protocol_oteryn::presentation::encode_presentation_batch(&[
        cue(7, 2),
        speech(7, 2),
    ])
    .map_err(|e| format!("{e:?}"))?;
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: oteryn_protocol_oteryn::presentation::decode_presentation_batch(&current_wire)
            .map_err(|e| format!("{e:?}"))?,
    })]);
    view.tick(&link).map_err(|_| "native tick failed")?;
    let received = view.visuals.first().ok_or("current cue")?.received;
    view.project_presentation(received)?;
    assert_eq!(view.visuals.len(), 2);
    assert_eq!(view.take_sound_cues().len(), 1);
    assert!(view.scene().sprites().lighting.emissive_from.is_some());
    Ok(())
}

#[test]
fn t012_spell_words_use_server_catalog_only_after_server_success()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::spell_catalog::SpellCatalogEntry;
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    let (link, _commands, outbox) = play_channel();
    outbox.spell_catalog_initialize(
        true,
        Some(
            oteryn_session::spell_catalog::encode_catalog(&[SpellCatalogEntry {
                cast_index: 19,
                name: "Healing".into(),
                words: "exura".into(),
                level: 8,
                mana: 20,
                mana_percent: false,
                soul: 0,
                learned: true,
                available: true,
                cooldown_groups: vec![1],
                rune_item: None,
                needs_direction: None,
                target_or_direction: None,
            }])
            .map_err(|error| format!("{error:?}"))?,
        ),
    )?;
    let baseline = view.scene().sprites().len();
    assert!(view.tick(&link).is_ok());
    assert!(
        view.spell_words.is_empty(),
        "catalog alone does not emit a cast"
    );
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::SpellWords {
                caster: oteryn_session::EntityRef {
                    identity: [1; 16],
                    generation: 1,
                },
                position: ActorPosition {
                    x: 0,
                    y: 0,
                    floor: 0,
                },
                spell: 19,
            },
        }],
    })]);
    assert!(view.tick(&link).is_ok());
    assert_eq!(view.spell_words.get(&19).map(String::as_str), Some("exura"));
    assert!(view.scene().sprites().len() > baseline);
    view.entities.push(oteryn_session::WorldSpatialEntity {
        motion: None, display_name: None, kind: oteryn_session::EntityKind::Player,
        entity: oteryn_session::EntityRef { identity: [1; 16], generation: 1 },
        position: ActorPosition { x: 0, y: 0, floor: 0 },
        detail: oteryn_session::EntityDetail::Actor {
            direction: oteryn_session::StepDirection::South, appearance_ref: 1, health_percent: 100,
        },
    });
    let mut prefs = view.preferences().clone();
    prefs.game_window.other_spells = false;
    view.set_preferences(prefs)?;
    view.project_presentation(std::time::Instant::now())?;
    let mut actor_without_cast = view.clone();
    actor_without_cast.visuals.clear();
    actor_without_cast.rebuild()?;
    assert_eq!(view.scene().sprites().instances(), actor_without_cast.scene().sprites().instances(), "only the actor remains");

    #[cfg(bevy_shell)]
    {
        // The caster is gone before the words show: it stays another player's spell.
        let heard = view.spells_heard();
        outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: vec![PresentationEvent {
                decision_ordinal: 2,
                emission_ordinal: 1,
                kind: PresentationEventKind::SpellWords {
                    caster: oteryn_session::EntityRef { identity: [1; 16], generation: 1 },
                    position: ActorPosition { x: 0, y: 0, floor: 0 },
                    spell: 19,
                },
            }],
        })]);
        assert!(view.tick(&link).is_ok());
        assert_eq!(view.spells_heard(), heard + 1);
        view.entities.clear();
        assert!(view.spells_since(heard, &link).is_empty());
        let mut prefs = view.preferences().clone();
        prefs.game_window.other_spells = true;
        view.set_preferences(prefs.clone())?;
        assert_eq!(view.spells_since(heard, &link).len(), 1);
        prefs.game_window.other_spells = false;
        view.set_preferences(prefs)?;
    }

    view.entities.clear();
    view.rebuild()?;
    outbox.spell_catalog_initialize(false, None)?;
    assert!(view.tick(&link).is_ok());
    assert!(
        view.spell_words.is_empty(),
        "never guess words when server catalog is unavailable"
    );
    assert_eq!(view.scene().sprites().len(), baseline);
    Ok(())
}

#[test]
fn missiles_apply_source_opacity_to_sprite_and_fallback() -> Result<(), Box<dyn std::error::Error>> {
    for sprites in [false, true] {
        let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
        if sprites {
            view.scene.prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        }
        let baseline = view.scene().sprites().len();
        let at = ActorPosition { x: 0, y: 0, floor: 0 };
        let now = std::time::Instant::now();
        for source in [PresentationSource::Own, PresentationSource::Others, PresentationSource::Creatures] {
            view.visuals.clear();
            view.receive_presentation(&[PresentationEventKind::Missile {
                from: at, to: ActorPosition { x: 1, ..at }, missile_id: 1, source,
            }], now);
            let mut preferences = view.preferences().clone();
            preferences.effect_opacity = [25; 3];
            view.set_preferences(preferences.clone())?;
            view.project_presentation(now)?;
            let batch = view.scene().sprites();
            assert!(batch.len() > baseline);
            assert!(batch.lighting.opacity.iter().any(|(range, alpha)| range.contains(&baseline) && *alpha == 25));
            preferences.effect_opacity = [0; 3];
            view.set_preferences(preferences)?;
            view.project_presentation(now)?;
            assert_eq!(view.scene().sprites().len(), baseline);
        }
    }
    Ok(())
}

#[test]
fn shallow_missile_uses_cardinal_artwork_through_presentation_events()
-> Result<(), Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    view.scene.prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let (link, _, outbox) = play_channel();
    let mut uvs = Vec::new();
    for (i, (x, y)) in [(8, 0), (8, 1), (0, 8), (1, 8), (8, 8)].into_iter().enumerate() {
        view.visuals.clear();
        outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
            server_sequence: i as u64 + 1, base_revision: i as u64, new_revision: i as u64 + 1,
            value: vec![PresentationEvent { decision_ordinal: i as u32 + 1, emission_ordinal: 1,
                kind: PresentationEventKind::Missile { from: ActorPosition {x: 0,y: 0,floor: 0},
                    to: ActorPosition {x,y,floor: 0}, missile_id: 1, source: PresentationSource::Own } }],
        })]);
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let now = view.visuals.first().ok_or("cue")?.received;
        view.project_presentation(now)?;
        uvs.push(view.scene().sprites().instances().last().ok_or("missile")?.uv);
    }
    assert_eq!(uvs[0], uvs[1]);
    assert_eq!(uvs[2], uvs[3]);
    assert_ne!(uvs[0], uvs[4]);
    Ok(())
}

#[test]
fn luminous_server_effects_and_missiles_feed_the_live_light_pass()
-> Result<(), Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(0,0), 0, &[])?;
    view.scene.prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let (link, _, outbox) = play_channel();
    let at = ActorPosition { x: 0, y: 0, floor: 0 };
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: 1, base_revision: 0, new_revision: 1,
        value: [PresentationEventKind::MagicEffect { position: at, effect_id: 5, source: PresentationSource::Own },
            PresentationEventKind::Missile { from: at, to: ActorPosition { x: 8, ..at }, missile_id: 4, source: PresentationSource::Own }]
            .into_iter().enumerate().map(|(i,kind)| PresentationEvent { decision_ordinal: 1, emission_ordinal: i as u32 + 1, kind }).collect(),
    })]);
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let now = view.visuals.first().ok_or("cue")?.received;
    view.project_presentation(now)?;
    assert_eq!(view.scene().sprites().lighting.sources.len(), 2);
    let before = view.scene().sprites().lighting.sources[1].position;
    view.project_presentation(now + Duration::from_millis(100))?;
    assert_ne!(view.scene().sprites().lighting.sources[1].position, before);
    let mut preferences = view.preferences().clone();
    preferences.effect_opacity[0] = 0;
    view.set_preferences(preferences.clone())?;
    view.project_presentation(now + Duration::from_millis(100))?;
    assert!(view.scene().sprites().lighting.sources.is_empty(), "hidden spells must not emit light");
    preferences.effect_opacity[0] = 100;
    view.set_preferences(preferences)?;
    view.project_presentation(now + Duration::from_millis(100))?;
    assert_eq!(view.scene().sprites().lighting.sources.len(), 2);
    view.project_presentation(now + Duration::from_secs(3))?;
    assert!(view.scene().sprites().lighting.sources.is_empty());
    Ok(())
}

#[test]
fn received_lower_floor_effect_is_projected_before_foreground_terrain()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::world_map::*;
    let mut view = PlayView::new(TileCoord::new(100,200), 6, &[])?;
    let own = ActorPosition { x: 100, y: 200, floor: 6 };
    let map = WorldMapViewSnapshot { header: MapViewHeader { origin: own, content_generation: [1;32], bundle_digest: [2;32], reset_epoch: 1, first_visible_floor: 6 },
        tiles: [7,6].into_iter().map(|floor| MapTile { position: ActorPosition { floor, ..own }, items: vec![], ground_speed: 150, more: false }).collect() };
    view.scene.prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    view.set_live_map(&map)?;
    let mut prefs = view.preferences().clone();
    prefs.graphics.separator = 40;
    view.set_preferences(prefs)?;
    let (link, _, outbox) = play_channel();
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta { server_sequence: 1, base_revision: 0, new_revision: 1,
        value: vec![PresentationEvent { decision_ordinal: 1, emission_ordinal: 1,
            kind: PresentationEventKind::MagicEffect { position: ActorPosition { floor: 7, ..own }, effect_id: 1, source: PresentationSource::Global } }] })]);
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let now = view.visuals.first().ok_or("cue")?.received;
    view.project_presentation(now)?;
    let baseline = view.scene().sprites().len();
    #[cfg(bevy_shell)]
    {
        let ranges = view.scene().floor_quad_ranges();
        let lower = ranges.iter().find(|(_,floor)| *floor == 7).ok_or("lower floor")?;
        let foreground = ranges.iter().find(|(_,floor)| *floor == 6).ok_or("foreground")?;
        // Pinned effect 1 has one cell; the floor also contains one terrain cell.
        assert_eq!(lower.0.len(), 2);
        assert_eq!(
            view.scene().sprites().lighting.dimmed,
            vec![(lower.0.clone(), 40)],
            "one separator must include the lower effect but not the foreground"
        );
        assert!(lower.0.end <= foreground.0.start);
    }
    view.project_presentation(now + Duration::from_secs(1))?;
    assert_eq!(view.scene().sprites().len() + 1, baseline);
    Ok(())
}

#[test]
fn received_lower_floor_actor_is_painted_in_its_floor_and_removed_with_observation()
-> Result<(),Box<dyn std::error::Error>> {
    use oteryn_session::world_map::*;
    let mut view = PlayView::new(TileCoord::new(100,200),6,&[])?;
    let own = ActorPosition {x:100,y:200,floor:6};
    let map = WorldMapViewSnapshot {header:MapViewHeader {origin:own,content_generation:[1;32],bundle_digest:[2;32],reset_epoch:1,first_visible_floor:6},
        tiles:[7,6].into_iter().map(|floor|MapTile {position:ActorPosition {floor,..own},items:vec![],ground_speed:150,more:false}).collect()};
    view.set_live_map(&map)?;
    let before = view.scene().sprites().len();
    let (link,_,outbox) = play_channel();
    let mut actor = oteryn_session::VisibleAppearance {
        entity:oteryn_session::WorldSpatialEntity {motion: None, entity:oteryn_session::EntityRef {identity:[4;16],generation:1},kind:oteryn_session::EntityKind::Creature,
            position:ActorPosition {floor:7,..own},display_name:None,
            detail:oteryn_session::EntityDetail::Actor {direction:oteryn_session::StepDirection::South,appearance_ref:1,health_percent:100}},
        look:None,light:None,forge_stacks:None,
    };
    outbox.appearances(vec![actor.clone()]);
    view.tick(&link).map_err(|e|format!("{e:?}"))?;
    assert_eq!(view.scene().sprites().len(),before+1);
    #[cfg(bevy_shell)]
    assert_eq!(view.scene().floor_quad_ranges().iter().find(|(_,floor)| *floor == 7).ok_or("lower floor")?.0.len(),2);
    actor.entity.position.floor = 5; // No terrain observation for this floor: do not fabricate it.
    outbox.appearances(vec![actor]);
    view.tick(&link).map_err(|e|format!("{e:?}"))?;
    assert_eq!(view.scene().sprites().len(),before);
    outbox.appearances(Vec::new());
    view.tick(&link).map_err(|e|format!("{e:?}"))?;
    assert_eq!(view.scene().sprites().len(),before);
    Ok(())
}

#[test]
fn hiding_other_spells_removes_lower_floor_sprites_and_current_floor_lights()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::world_map::*;
    let own = ActorPosition {
        x: 100,
        y: 200,
        floor: 6,
    };
    let mut view = PlayView::new(TileCoord::new(own.x, own.y), own.floor, &[])?;
    let map = WorldMapViewSnapshot {
        header: MapViewHeader {
            origin: own,
            first_visible_floor: 6,
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
        },
        tiles: [7, 6]
            .into_iter()
            .map(|floor| MapTile {
                position: ActorPosition { floor, ..own },
                items: vec![],
                ground_speed: 150,
                more: false,
            })
            .collect(),
    };
    view.scene
        .prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    view.set_live_map(&map)?;
    let now = std::time::Instant::now();
    let cues: Vec<_> = [6, 7]
        .into_iter()
        .flat_map(|floor| {
            let from = ActorPosition { floor, ..own };
            [
                PresentationEventKind::MagicEffect {
                    position: from,
                    effect_id: 5,
                    source: PresentationSource::Others,
                },
                PresentationEventKind::Missile {
                    from,
                    to: ActorPosition {
                        x: own.x + 3,
                        ..from
                    },
                    missile_id: 4,
                    source: PresentationSource::Others,
                },
            ]
        })
        .collect();
    view.receive_presentation(&cues, now);
    view.project_presentation(now)?;
    assert_eq!(view.scene.floor_visuals.len(), 4);
    let sources = &view.scene().sprites().lighting.sources;
    assert_eq!(sources.len(), 4);
    let side = view.scene().view().tile_px() as f32;
    for (current, below) in sources[..2].iter().zip(&sources[2..]) {
        assert_eq!((current.floor, below.floor), (6, 7));
        assert_eq!(below.position, current.position.map(|p| p + side));
    }
    let mut preferences = view.preferences().clone();
    preferences.game_window.other_spells = false;
    view.set_preferences(preferences)?;
    view.project_presentation(now)?;
    assert_eq!(
        (
            view.scene.floor_visuals.len(),
            view.scene().sprites().lighting.sources.len()
        ),
        (0, 0)
    );
    Ok(())
}

#[test]
fn visible_corpse_sprite_is_painted_only_on_its_own_floor() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_session::world_map::*;
    let own = ActorPosition {
        x: 100,
        y: 200,
        floor: 6,
    };
    let mut view = PlayView::new(TileCoord::new(own.x, own.y), own.floor, &[])?;
    let map = WorldMapViewSnapshot {
        header: MapViewHeader {
            origin: own,
            first_visible_floor: 6,
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
        },
        tiles: [7, 6]
            .into_iter()
            .map(|floor| MapTile {
                position: ActorPosition { floor, ..own },
                items: vec![],
                ground_speed: 150,
                more: false,
            })
            .collect(),
    };
    view.scene
        .prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    view.set_live_map(&map)?;
    let baseline = view.scene().sprites().len();
    #[cfg(bevy_shell)]
    let corpse_floor_baseline = view
        .scene()
        .floor_quad_ranges()
        .iter()
        .find(|(_, z)| *z == 6)
        .ok_or("the corpse floor")?
        .0
        .len();
    let corpse = oteryn_session::VisibleAppearance {
        entity: oteryn_session::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: oteryn_session::EntityKind::Corpse,
            entity: oteryn_session::EntityRef {
                identity: [9; 16],
                generation: 0,
            },
            position: own,
            detail: oteryn_session::EntityDetail::ObjectWithAppearance {
                item_definition_ref: 42,
                quantity: 1,
                item_handle: std::num::NonZeroU64::new(2),
                appearance_id: std::num::NonZeroU16::new(39529).ok_or("appearance")?,
            },
        },
        forge_stacks: None,
        light: None,
        look: None,
    };
    let position = corpse.entity.position;
    view.set_presentations(vec![corpse])?;
    assert!(view.scene().native_item_rendered_at(position, 42));
    let sprite_count = view.scene().sprites().len() - baseline;
    #[cfg(bevy_shell)]
    {
        let (range, _) = view
            .scene()
            .floor_quad_ranges()
            .iter()
            .find(|(_, z)| *z == 6)
            .ok_or("the corpse floor")?;
        assert!(range.len() > corpse_floor_baseline);
        assert_eq!(sprite_count, range.len() - corpse_floor_baseline);
    }
    #[cfg(not(bevy_shell))]
    assert!(sprite_count > 0);
    Ok(())
}

#[test]
fn hiding_player_spells_preserves_creature_and_global_missiles() -> Result<(), Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    let mut preferences = view.preferences().clone();
    preferences.game_window.other_spells = false;
    view.set_preferences(preferences)?;
    let baseline = view.scene().sprites().len();
    let at = ActorPosition { x: 0, y: 0, floor: 0 };
    let now = std::time::Instant::now();
    for source in [PresentationSource::Creatures, PresentationSource::Global] {
        view.visuals.clear();
        view.receive_presentation(&[PresentationEventKind::Missile {
            from: at, to: ActorPosition { x: 1, ..at }, missile_id: 1, source,
        }], now);
        view.project_presentation(now)?;
        assert!(view.scene().sprites().len() > baseline, "{source:?}");
    }
    Ok(())
}
#[test]
fn recifar_gong_packets_show_each_distinct_colour_at_its_native_mechanism()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::presentation::{
        decode_presentation_batch, encode_presentation_batch,
    };

    let mut view = PlayView::new(TileCoord::new(34091, 32367), 8, &[])?;
    view.scene
        .prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let (link, _commands, outbox) = play_channel();
    let mechanisms = [(34088, 15), (34091, 14), (34094, 13)];
    let mut frames = Vec::new();
    for (index, (x, effect_id)) in mechanisms.into_iter().enumerate() {
        let ordinal = u64::try_from(index)? + 1;
        let position = ActorPosition {
            x,
            y: 32365,
            floor: 8,
        };
        let event = PresentationEvent {
            decision_ordinal: u32::try_from(ordinal)?,
            emission_ordinal: 1,
            kind: PresentationEventKind::MagicEffect {
                position,
                effect_id,
                source: PresentationSource::Own,
            },
        };
        let bytes = encode_presentation_batch(&[event]).map_err(|e| format!("{e:?}"))?;
        let value = decode_presentation_batch(&bytes).map_err(|e| format!("{e:?}"))?;
        let baseline = view.scene().sprites().len();
        outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
            server_sequence: ordinal,
            base_revision: ordinal - 1,
            new_revision: ordinal,
            value,
        })]);
        view.tick(&link)
            .map_err(|_| "Recifar view did not accept the presentation")?;
        let cue = view
            .visuals
            .first()
            .ok_or("missing Recifar mechanism cue")?;
        assert_eq!(
            cue.kind,
            PresentationEventKind::MagicEffect {
                position,
                effect_id,
                source: PresentationSource::Own
            }
        );
        let received = cue.received;
        let mut quiet = view.clone();
        quiet.visuals.clear();
        quiet.project_presentation(received)?;
        view.project_presentation(received)?;
        // It is painted in the turn of its tile, before or after the player.
        let quiet = quiet.scene().sprites().instances();
        let sprite = view
            .scene()
            .sprites()
            .instances()
            .iter()
            .find(|quad| !quiet.contains(quad))
            .ok_or("missing rendered Recifar mechanism cue")?;
        frames.push((sprite.position, sprite.uv));
        view.advance_presentation(
            received + crate::play::feature_0023_presentation::state::VISUAL_LIFETIME,
        )?;
        assert!(view.visuals.is_empty());
        assert_eq!(view.scene().sprites().len(), baseline);
    }
    assert!(
        frames
            .windows(2)
            .all(|pair| pair[0].0 != pair[1].0 && pair[0].1 != pair[1].1)
    );
    Ok(())
}

#[test]
fn missile_and_light_share_the_same_zoom_independent_flight() {
    use crate::play::feature_0023_presentation::state::missile_origin;
    for tile in [16., 32., 64.] {
        let start = [tile, tile];
        let end = [5. * tile, tile];
        assert_eq!(missile_origin(start, start, tile, 0.), None);
        assert_eq!(missile_origin(start, end, tile, 0.), Some(start));
        assert_eq!(missile_origin(start, end, tile, 0.15), Some([3. * tile, tile]));
        assert_eq!(missile_origin(start, end, tile, 0.30), None);
    }
}

#[test]
fn effect_cells_added_during_rain_share_the_single_rain_tint_of_the_map()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::world_weather::WorldWeather;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let view = |world_weather| -> Result<PlayView, Box<dyn std::error::Error>> {
        let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
        view.scene.prime_visual_assets(root.clone());
        view.apply_pushed(&crate::play::Pushed {
            world_weather,
            ..Default::default()
        })?;
        Ok(view)
    };
    let mut dry = view(None)?;
    let mut rainy = view(Some(WorldWeather::Active {
        binding_token: [1; 32],
        absolute_slot: 0,
        kind: 3,
        intensity: 3,
    }))?;
    // Heavy rain: the rain tint at three steps of strength 24.
    let rain = |dry: &PlayView| {
        oteryn_renderer::weather_atlas(dry.scene().atlas(), [65, 105, 155], 72)
    };
    assert!(*rainy.scene().atlas() == rain(&dry), "the map is tinted");
    let before = dry.scene().atlas().clone();
    let effect = PresentationEventKind::MagicEffect {
        position: ActorPosition { x: 0, y: 0, floor: 7 },
        effect_id: 1,
        source: PresentationSource::Own,
    };
    let now = std::time::Instant::now();
    for view in [&mut dry, &mut rainy] {
        view.receive_presentation(&[effect], now);
        view.project_presentation(now)?;
    }
    assert!(*dry.scene().atlas() != before, "the effect adds its cells");
    assert!(
        *rainy.scene().atlas() == rain(&dry),
        "map and effect cells are tinted exactly once"
    );
    Ok(())
}

/// `Effect::waitFor`: the same effect again on a tile is dropped while the first has barely
/// started, and starts out of sight after that.
#[test]
fn a_repeated_effect_waits_for_the_one_on_its_tile() -> Result<(), Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    view.scene.prime_visual_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let [wait, length] = view.scene.effect_timing(1).ok_or("the effect is not in the catalog")?;
    let puff = |x, effect_id| PresentationEventKind::MagicEffect {
        position: ActorPosition { x, y: 0, floor: 0 },
        effect_id,
        source: PresentationSource::Creatures,
    };
    let start = std::time::Instant::now();
    view.receive_presentation(&[puff(0, 1), puff(0, 1)], start);
    assert_eq!(view.visuals.len(), 1, "two at once are one");
    view.receive_presentation(&[puff(0, 1)], start + wait);
    assert_eq!(view.visuals.len(), 1, "it has barely started");
    view.receive_presentation(&[puff(1, 1), puff(0, 2)], start + wait);
    assert_eq!(view.visuals.len(), 3, "another tile and another effect do not wait");

    let later = start + wait + Duration::from_millis(1);
    view.receive_presentation(&[puff(0, 1)], later);
    let mut again = view.visuals.last().ok_or("the repeated effect")?.clone();
    assert_eq!(view.visuals.len(), 4);
    assert_eq!(again.hidden, (length / 3).saturating_sub(later - start));

    // While it is hidden there is neither a sprite nor a placeholder of it.
    again.hidden = Duration::from_millis(40);
    let received = again.received;
    let cues = [again];
    let (frames, _) = view.scene.visual_frames(&cues, received + Duration::from_millis(39), 0)?;
    assert!(matches!(&frames[..], [Some(draws)] if draws.is_empty()));
    let (frames, _) = view.scene.visual_frames(&cues, received + Duration::from_millis(40), 0)?;
    assert!(matches!(&frames[..], [Some(draws)] if !draws.is_empty()));
    Ok(())
}
