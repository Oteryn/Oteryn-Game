//! The server refused only the logout: what it confirmed earlier stays on screen.
use super::*;
use crate::play::mailbox::Mailbox;

struct Fact {
    name: &'static str,
    confirm: fn(&mut Mailbox),
    kept: fn(&Mailbox) -> bool,
}

macro_rules! fact {
    ($name:literal, |$m:ident| $confirm:expr, $kept:expr) => {
        Fact {
            name: $name,
            confirm: |$m| {
                $confirm;
            },
            kept: |$m| $kept,
        }
    };
}

fn facts() -> Vec<Fact> {
    vec![
        fact!(
            "daily reward reset",
            |m| m.reward_reset = Some((7, Instant::now())),
            m.reward_reset.is_some()
        ),
        fact!(
            "charm summary",
            |m| m.properties.charm_progression.summary = "3 charms".into(),
            m.properties.charm_progression.summary == "3 charms"
        ),
        fact!(
            "item catalogue",
            |m| m.discovery.inspection.catalogue_loaded = true,
            m.discovery.inspection.catalogue_loaded
        ),
        fact!(
            "gem window",
            |m| m.wheel.gems.open = true,
            m.wheel.gems.open
        ),
        fact!(
            "wheel diagram",
            |m| m.wheel.diagram.open = true,
            m.wheel.diagram.open
        ),
        fact!(
            "soulseal page",
            |m| m.task_board.soulseals_open = true,
            m.task_board.soulseals_open
        ),
        fact!(
            "boss names",
            |m| drop(m.boss_encounter.boss_names.insert("a".into(), "A".into())),
            m.boss_encounter.boss_names.len() == 1
        ),
        fact!(
            "own vocation",
            |m| m.cyclopedia_character.own_vocation_id = Some(3),
            m.cyclopedia_character.own_vocation_id == Some(3)
        ),
        fact!(
            "mechanics clock",
            |m| m.mechanics_status.received_at = Some(Instant::now()),
            m.mechanics_status.received_at.is_some()
        ),
        fact!(
            "item weights",
            |m| m.npc_shop.live.weights.extend([(3031, Some(10))]),
            m.npc_shop.live.weights.len() == 1
        ),
        fact!(
            "applied mount",
            |m| m.properties.appearance.committed_riding = Some(true),
            m.properties.appearance.committed_riding == Some(true)
        ),
        fact!(
            "market hands",
            |m| m.market.hand_positions.extend([(3031, Some(1))]),
            m.market.hand_positions.len() == 1
        ),
        fact!(
            "market funds",
            |m| m.market.funds = Some((5, 6)),
            m.market.funds == Some((5, 6))
        ),
        fact!(
            "market forge tier filter",
            |m| m.market.details.filter.forge_tier = Some(2),
            m.market.details.filter.forge_tier == Some(2)
        ),
        fact!(
            "map summary",
            |m| m.properties.cyclopedia_map.summary = "Mainland".into(),
            m.properties.cyclopedia_map.summary == "Mainland"
        ),
        fact!(
            "imbue feedback",
            |m| m.imbue.feedback = Some("Imbued"),
            m.imbue.feedback == Some("Imbued")
        ),
    ]
}

#[test]
fn a_refused_logout_keeps_confirmed_data() -> Result<(), String> {
    with_driver(|| {
        let mut lost = Vec::new();
        for fact in facts() {
            let fixture = Fixture::new();
            (fact.confirm)(&mut lock(&fixture.link.mailbox));
            if !(fact.kept)(&lock(&fixture.link.mailbox)) {
                return Err(format!("{}: the fixture confirms nothing", fact.name));
            }
            fixture.refuse_around(Window::Queued, |_| {})?;
            if !(fact.kept)(&lock(&fixture.link.mailbox)) {
                lost.push(fact.name);
            }
        }
        assert!(lost.is_empty(), "wiped by the refusal: {lost:?}");
        Ok(())
    })
}
