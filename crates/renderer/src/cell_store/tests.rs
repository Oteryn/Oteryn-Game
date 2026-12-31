use super::*;
use crate::BatchError;
use crate::world::{BUILTIN_CELLS, atlas_from_cells, builtin_rgba};

type Error = Box<dyn std::error::Error>;

fn store(limit: usize) -> Result<CellStore, BatchError> {
    let base = atlas_from_cells(builtin_rgba(), BUILTIN_CELLS)?;
    Ok(CellStore::with_limit(&base, limit))
}

fn sprite(sprite_id: u32) -> DrawCell {
    DrawCell {
        sprite_id,
        cell_x: 0,
        cell_y: 0,
        offset_x: 0,
        offset_y: 0,
    }
}

/// A picture that differs from sprite to sprite.
fn picture(id: u32) -> Vec<u8> {
    let [low, high, ..] = id.to_le_bytes();
    [low, high, 7, 255].repeat(CELL * CELL)
}

fn show(store: &mut CellStore, id: u32) -> Result<u16, Error> {
    let cells = store
        .place(&[sprite(id)], |(id, ..)| Some(picture(id)))
        .map_err(|error| format!("{id}: {error:?}"))?;
    cells.first().copied().ok_or_else(|| Error::from("no cell"))
}

fn walk(store: &mut CellStore, ids: std::ops::Range<u32>) -> Result<Vec<u16>, Error> {
    let cells: Vec<_> = ids.map(sprite).collect();
    let slots = store.place_world(&cells, |id, _, _| Ok(picture(id)))?;
    Ok(slots.into_values().collect())
}

fn passes(store: &mut CellStore) {
    for _ in 0..=GRACE {
        store.begin_pass();
    }
}

#[test]
fn known_ground_and_known_sprites_change_nothing() -> Result<(), Error> {
    let mut store = store(MAX_CELLS)?;
    let first = walk(&mut store, 1..40)?;
    let icon = show(&mut store, 500)?;
    let revision = store.revision();
    assert_eq!(walk(&mut store, 1..40)?, first);
    assert_eq!(walk(&mut store, 5..30)?, first[4..29]);
    assert_eq!(show(&mut store, 500)?, icon);
    assert_eq!(store.revision(), revision);
    assert_eq!(store.changed_since(revision).count(), 0);
    // One step further only the new sprites are written.
    let next = walk(&mut store, 5..42)?;
    assert_eq!(
        store.changed_since(revision).collect::<Vec<_>>(),
        next[35..]
    );
    Ok(())
}

#[test]
fn a_full_store_gives_up_what_was_not_shown_longest() -> Result<(), Error> {
    const LIMIT: u32 = 64;
    let mut store = store(LIMIT as usize)?;
    let world = walk(&mut store, 1..11)?;
    let letter = store.append(&picture(900)).ok_or("letter")?;
    let icon = store.append(&picture(901)).ok_or("icon")?;
    store.keep(icon);
    let mut old = Vec::new();
    for id in 100..100 + LIMIT - 4 - 12 {
        old.push(show(&mut store, id)?);
    }
    assert_eq!(store.cells(), LIMIT as usize);
    assert_eq!(
        store.place(&[sprite(200)], |_| Some(picture(200))),
        Err(PlaceError::Full),
        "everything was shown just now"
    );
    passes(&mut store);
    store.touch(letter);
    let shown = show(&mut store, 110)?;
    let new = show(&mut store, 200)?;
    let evicted = store.take_evicted();
    assert!(
        evicted.contains(&new) && old.contains(&new),
        "a reused cell"
    );
    for (cell, id) in world.iter().zip(1..).chain([(&letter, 900), (&icon, 901)]) {
        assert!(!evicted.contains(cell));
        assert!(store.pixels(*cell) == picture(id));
    }
    assert!(!evicted.contains(&shown));
    assert!(store.pixels(shown) == picture(110));
    assert!(store.pixels(new) == picture(200));
    // The sprite that made way comes back when it is shown again.
    let back = show(&mut store, 100)?;
    assert!(store.pixels(back) == picture(100));
    Ok(())
}

/// A failed map window leaves the one before it on the screen.
#[test]
fn an_undone_window_keeps_the_last_one() -> Result<(), Error> {
    let mut store = store(24)?;
    let shown = walk(&mut store, 1..11)?;
    passes(&mut store);
    store.settle_world();
    walk(&mut store, 11..15)?;
    store.undo_world();
    passes(&mut store);
    for id in 100..110 {
        show(&mut store, id)?;
    }
    for (cell, id) in shown.into_iter().zip(1..) {
        assert!(store.pixels(cell) == picture(id));
    }
    Ok(())
}

#[test]
fn growth_doubles_the_rows_and_keeps_every_cell() -> Result<(), Error> {
    let mut store = store(MAX_CELLS)?;
    let builtin: Vec<_> = (0..4).map(|cell| store.pixels(cell)).collect();
    assert_eq!((store.atlas().width(), store.atlas().height()), (128, 32));
    let first = show(&mut store, 1)?;
    assert_eq!((store.atlas().width(), store.atlas().height()), (4096, 512));
    let revision = store.revision();
    let uv = store.atlas().uv_rect(first)?;
    // More than 16 rows of 128 cells.
    let world = walk(&mut store, 2..2100)?;
    assert_eq!(
        (store.atlas().width(), store.atlas().height()),
        (4096, 1024)
    );
    assert_eq!(store.layouts(), 2);
    assert_eq!(
        store.changed_since(revision).count(),
        store.cells(),
        "a new texture needs all cells"
    );
    assert!(store.atlas().uv_rect(first)? != uv);
    assert!((0..4).all(|cell| store.pixels(cell) == builtin[usize::from(cell)]));
    assert!(store.pixels(first) == picture(1));
    for (cell, id) in world.into_iter().zip(2..) {
        assert!(store.pixels(cell) == picture(id));
    }
    Ok(())
}

#[test]
fn new_cells_get_the_weather_and_dry_up_with_it() -> Result<(), Error> {
    let mut store = store(MAX_CELLS)?;
    show(&mut store, 1)?;
    store.set_weather(Some(([65, 105, 155], 72)));
    let revision = store.revision();
    store.set_weather(Some(([65, 105, 155], 72)));
    assert_eq!(
        store.revision(),
        revision,
        "the same weather changes nothing"
    );
    let cell = show(&mut store, 2)?;
    assert_eq!(store.changed_since(revision).collect::<Vec<_>>(), [cell]);
    assert!(*store.atlas() == weather_atlas(&store.plain, [65, 105, 155], 72));
    assert!(*store.atlas() != store.plain);
    store.set_weather(None);
    assert!(store.revision() > revision);
    assert!(*store.atlas() == store.plain);
    Ok(())
}
