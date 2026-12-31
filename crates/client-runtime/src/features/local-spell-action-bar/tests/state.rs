use super::*;

#[test]
fn rejected_reads_spells_unavailable_and_others_are_distinct() {
    let mut feedback = SpellFeedback::default();
    assert_eq!(feedback.text(), None);
    feedback.record(SpellCastDisposition::Rejected);
    assert_eq!(feedback.text(), Some("Spells unavailable"));
    feedback.record(SpellCastDisposition::NotEnoughMana);
    assert_eq!(feedback.text(), Some("Not enough mana"));
}

#[test]
fn a_named_refusal_reason_replaces_the_generic_line() {
    use oteryn_session::SpellCastRefusalDetail as Detail;
    for (disposition, detail, text) in [
        (
            SpellCastDisposition::NotAvailable,
            Detail::NotLearned,
            "You need to learn this spell first.",
        ),
        (
            SpellCastDisposition::NotAvailable,
            Detail::Vocation,
            "Your vocation cannot use this spell.",
        ),
        (
            SpellCastDisposition::NotAvailable,
            Detail::Premium,
            "You need a premium account.",
        ),
        (
            SpellCastDisposition::Rejected,
            Detail::NeedsWeapon,
            "You need to equip a weapon to use this spell.",
        ),
        (
            SpellCastDisposition::Rejected,
            Detail::NeedsShield,
            "You need to equip a shield to use this spell.",
        ),
    ] {
        assert_eq!(
            super::super::protocol::indexed_feedback_text(disposition, Some(detail)),
            text
        );
    }
}
