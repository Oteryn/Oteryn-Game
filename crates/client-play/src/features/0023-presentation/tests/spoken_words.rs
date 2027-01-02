//! Whose spell words reach the speech over the casters.
use crate::play::{PlayView, play_channel};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, PresentationEventKind, StepDirection,
    WorldSpatialEntity,
    spell_catalog::{SpellCatalogEntry, encode_catalog},
};

#[test]
fn hidden_words_of_a_player_stay_hidden_after_he_left_the_view()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    let catalog = encode_catalog(&[SpellCatalogEntry {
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
    .map_err(|error| format!("{error:?}"))?;
    outbox.spell_catalog_initialize(true, Some(catalog))?;
    let position = ActorPosition {
        x: 1,
        y: 0,
        floor: 0,
    };
    let caster = EntityRef {
        identity: [1; 16],
        generation: 1,
    };
    for (kind, heard) in [(EntityKind::Player, 0), (EntityKind::Creature, 1)] {
        let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
        view.use_shared_frontend();
        let mut preferences = view.preferences().clone();
        preferences.game_window.other_spells = false;
        view.set_preferences(preferences)?;
        view.entities.push(WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind,
            entity: caster,
            position,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        });
        view.receive_presentation(
            &[PresentationEventKind::SpellWords {
                caster,
                position,
                spell: 19,
            }],
            std::time::Instant::now(),
        );
        view.entities.clear();
        assert_eq!(view.spells_since(0, &link).len(), heard, "{kind:?}");
        view.sync_spell_words(&link);
        assert!(view.spell_words.is_empty(), "the speech has the words");
    }
    Ok(())
}
