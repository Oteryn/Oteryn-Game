//! The Tibiadrome practice arena refuses every spell that costs soul points.
use super::*;

#[test]
fn drome_practice_refuses_every_soul_spell_before_payment() {
    let mut book = book();
    let outside = druid();
    let mut practising = outside.clone();
    practising.drome_practice = true;
    let mut checked = 0;
    for spell in book.spells.iter().filter(|spell| spell.soul > 0) {
        assert_eq!(
            admit_condition_gates(&practising, spell, at(1)),
            Err(SpellCastDisposition::NotAvailable),
            "{}",
            spell.name
        );
        assert_eq!(
            admit_condition_gates(&outside, spell, at(1)),
            Ok(()),
            "{}",
            spell.name
        );
        checked += 1;
    }
    assert!(checked > 0, "the spell book has no soul spell");

    // The same cast is paid in practice, and refused there once it costs soul.
    let cast = |book: &SpellBook, state: &PlayerSpellState| {
        ordinary(book, state, "Terra Wave", &operational(false)).map(|_| ())
    };
    assert_eq!(cast(&book, &practising), Ok(()));
    book.spells
        .iter_mut()
        .find(|spell| spell.name == "Terra Wave")
        .expect("Terra Wave")
        .soul = 1;
    assert_eq!(cast(&book, &outside), Ok(()));
    assert_eq!(
        cast(&book, &practising),
        Err(SpellCastDisposition::NotAvailable)
    );
}
