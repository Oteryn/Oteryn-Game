use super::*;

pub(super) fn balances(commands: &mut Commands, skin: &Skins, parent: Entity, panel: &Panel) {
    let Some(reply) = &panel.reply else {
        return;
    };
    let view = &reply.charms;
    text(
        commands,
        skin,
        parent,
        format!(
            "{}: {} | {}: {} | {}: {}",
            localized("Charms — points", "Amulety — punkty"),
            view.charm_points_available,
            localized("minor echoes", "mniejsze echa"),
            view.minor_charm_echoes_available,
            localized("assignment slots", "miejsca"),
            view.assignment_slot_limit.map_or_else(
                || localized("unlimited", "bez limitu").into(),
                |limit| limit.to_string()
            )
        ),
    );
    if let Some(t) = &reply.totals {
        text(
            commands,
            skin,
            parent,
            format!(
                "{}: {} | {}: {} | {}: {}/{}",
                localized("Points earned incl. Wardens", "Punkty ze Stra\u{17c}nikami"),
                t.points_earned,
                localized("Bestiary maximum", "Maksimum bestiariusza"),
                t.bestiary_max,
                localized("Echoes earned", "Zdobyte echa"),
                t.echoes_earned,
                t.echoes_max
            ),
        );
    }
}
