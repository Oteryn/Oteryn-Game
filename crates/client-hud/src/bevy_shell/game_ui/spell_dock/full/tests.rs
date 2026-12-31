use super::*;
use crate::bevy_shell::game_ui::spell_dock_state::Filters;
fn spell() -> SpellCatalogEntry {
    SpellCatalogEntry {
        cast_index: 72,
        name: "Light".into(),
        words: "utevo lux".into(),
        level: 8,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![3, 4],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    }
}

#[test]
fn affordable_checks_catalog_mana_and_soul() {
    let mut e = spell();
    let v = oteryn_session::ActorVitals {
        mana: 20,
        max_mana: 200,
        soul: 1,
        ..default()
    };
    assert!(!affordable(&e, None));
    assert!(affordable(&e, Some(&v)));
    e.mana_percent = true;
    assert!(!affordable(&e, Some(&v)));
    e.mana = 10;
    e.soul = 2;
    assert!(!affordable(&e, Some(&v)));
    e.soul = 1;
    assert!(affordable(&e, Some(&v)));
    e.available = false;
    assert!(!affordable(&e, Some(&v)));
    e.available = true;
    e.learned = false;
    assert!(!affordable(&e, Some(&v)));
}

#[test]
fn arrows_follow_filtered_order_and_scroll() {
    let mut b = Browser {
        selection: Some(12),
        drawn: Some(Snapshot {
            entries: (1..=12)
                .rev()
                .map(|id| (id, String::new(), String::new(), None))
                .collect(),
            ..default()
        }),
        ..default()
    };
    step(&mut b, false);
    assert_eq!(b.selection, Some(12));
    for _ in 0..15 {
        step(&mut b, true);
    }
    assert_eq!(b.selection, Some(1));
    assert_eq!(b.scroll, 144.);
    for _ in 0..15 {
        step(&mut b, false);
    }
    assert_eq!(b.scroll, 0.);
    assert_eq!(b.selection, Some(12));
}

#[test]
fn spell_filters_use_the_exact_actor_and_promoted_vocation_family() {
    let f = Filters {
        family: 6,
        mine: true,
        available: false,
        level: true,
        premium: Some(false),
        group: 3,
        search: "lux".into(),
    };
    let e = spell();
    let elite = 1 << 6;
    assert!(f.accepts(&e, elite, Some(false), Some(8), Some(7)));
    assert!(!f.accepts(&e, elite, Some(false), Some(8), Some(6)));
    assert!(!f.accepts(&e, elite, Some(false), Some(7), Some(7)));
    assert!(!f.accepts(&e, elite, Some(true), Some(8), Some(7)));
    assert!(!f.accepts(&e, elite, None, Some(8), Some(7)));
    assert!(!f.accepts(&e, 1 << 10, Some(false), Some(8), Some(11)));
    let f = Filters {
        family: 10,
        group: 4,
        ..f
    };
    assert!(f.accepts(&e, 1 << 10, Some(false), Some(8), Some(11)));
}

#[test]
fn spell_filters_are_independent_of_compact_state() {
    let mut dock = Dock {
        level_only: true,
        index: 4,
        search: "Light".into(),
        expanded: Some(Browser::new(true, "Light", 4)),
        ..default()
    };
    choose(&mut dock, Choice::Select(72));
    assert_eq!(dock.expanded.as_ref().and_then(|b| b.selection), Some(72));
    choose(&mut dock, Choice::Family(2));
    choose(&mut dock, Choice::Group(1));
    choose(&mut dock, Choice::Premium(Some(true)));
    assert!(dock.expanded.as_ref().is_some_and(|b| b.selection.is_none()
        && b.filters.family == 2
        && b.filters.group == 1
        && b.filters.premium == Some(true)));
    choose(&mut dock, Choice::Clear);
    assert!(
        dock.expanded
            .as_ref()
            .is_some_and(|b| b.filters == Filters::default())
    );
    choose(&mut dock, Choice::Back);
    assert!(dock.expanded.is_none() && dock.level_only);
    assert_eq!((dock.index, dock.search.as_str()), (4, "Light"));
}

#[test]
fn a_held_arrow_goes_on_until_its_release() {
    let mut keys = ButtonInput::<KeyCode>::default();
    let mut next = None;
    let start = Instant::now();
    keys.press(KeyCode::ArrowDown);
    assert_eq!(arrow(&keys, &mut next, start), Some(true));
    keys.clear();
    assert_eq!(arrow(&keys, &mut next, start + FIRST_REPEAT / 2), None);
    let mut now = start + FIRST_REPEAT;
    for _ in 0..3 {
        assert_eq!(arrow(&keys, &mut next, now), Some(true));
        assert_eq!(arrow(&keys, &mut next, now), None);
        now += NEXT_REPEAT;
    }
    keys.release(KeyCode::ArrowDown);
    assert_eq!(arrow(&keys, &mut next, now + FIRST_REPEAT), None);
}

#[test]
fn a_promoted_vocation_is_named_only_without_its_base() {
    // Druid, Elder Druid and Elite Knight.
    assert_eq!(vocations(0b100_0110), "Druid, Elite Knight");
    assert_eq!(vocations(1), "Untrained");
}
