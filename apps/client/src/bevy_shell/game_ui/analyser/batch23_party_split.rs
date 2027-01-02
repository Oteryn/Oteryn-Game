//! The party hunt of three characters: the docked totals and the transfers that share the balance.
use super::*;
use std::collections::BTreeMap;

/// Loot and supply cost of each member, in gold: the balances are 800, -250 and 101.
const MEMBERS: [(&str, u64, u64); 3] = [("Leader", 900, 100), ("Bob", 0, 250), ("Carol", 111, 10)];

/// Every text of the docked Party Hunt Analyser.
fn docked(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut texts = world.query::<(Entity, &Text)>();
    texts
        .iter(world)
        .filter(|(entity, _)| {
            let mut above = Some(*entity);
            while let Some(entity) = above {
                if world
                    .get::<Overlay>(entity)
                    .is_some_and(|overlay| overlay.0 == Tool::Party)
                {
                    return true;
                }
                above = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            false
        })
        .map(|(_, text)| text.0.clone())
        .collect()
}

/// What each member holds after the suggested transfers of the report.
fn settled(report: &str) -> Result<BTreeMap<String, i64>, Box<dyn std::error::Error>> {
    let mut held = BTreeMap::new();
    for (name, loot, cost) in MEMBERS {
        held.insert(name.to_owned(), i64::try_from(loot)? - i64::try_from(cost)?);
    }
    for line in report.lines() {
        let Some((from, rest)) = line.trim().split_once(" pays ") else {
            continue;
        };
        let (to, gold) = rest.split_once(": ").ok_or("a transfer without a sum")?;
        let gold: i64 = gold.trim_end_matches(" gold").parse()?;
        assert!(gold > 0, "{line}");
        *held.get_mut(from).ok_or("unknown payer")? -= gold;
        *held.get_mut(to).ok_or("unknown receiver")? += gold;
    }
    Ok(held)
}

#[test]
fn the_party_totals_are_sums_and_the_transfers_leave_equal_shares() -> TestResult {
    scenario(&[597], async |app, peer| {
        leader(app, peer).await?;
        select(app, Tool::Party)?;
        let (kind, id, bytes) = command(peer).await?;
        assert_eq!(
            (kind, bytes.as_slice()),
            (hunt::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL, &[][..])
        );
        // `gameplay_transport/analyser_party_shared.rs` of dispatch-social sends the interval with
        // one row for each member of the party.
        let members = (7..)
            .zip(MEMBERS)
            .map(|(handle, (name, loot_value, supply_cost))| hunt::Member {
                handle,
                name: name.into(),
                available: true,
                elapsed_seconds: 3720,
                loot_items: u64::from(loot_value > 0),
                loot_value,
                supplies: 1,
                supply_cost,
                ..Default::default()
            })
            .collect();
        let sent = hunt::HuntInterval {
            number: 4,
            elapsed_seconds: 3720,
            source: hunt::ValuationSource::Market,
            members,
        };
        reply(peer, 2, id, &sent.encode()?).await?;
        when_report(app, "Party interval 4 | 3720 s").await?;
        app.update();

        // Loot 900 + 111, supplies 100 + 250 + 10, balance loot - supplies.
        let shown = docked(app);
        for (label, value) in [
            ("Session", "01:02h"),
            ("Loot Type", "Market"),
            ("Loot", "1011 gp"),
            ("Supplies", "360 gp"),
            ("Balance", "651 gp"),
        ] {
            assert!(
                shown.iter().any(|text| text.trim_end_matches(':') == label)
                    && shown.iter().any(|text| text == value),
                "no {label} {value} in {shown:?}"
            );
        }

        // Each member with a green or an orange balance of its own.
        let world = app.world_mut();
        let shown: Vec<_> = world
            .query_filtered::<(&Text, &TextColor), With<member_rows::Balance>>()
            .iter(world)
            .map(|(text, colour)| (text.0.clone(), colour.0))
            .collect();
        let green = Color::srgb_u8(0x44, 0xad, 0x25);
        let orange = Color::srgb_u8(0xff, 0x98, 0x54);
        let balances = [("800", green), ("-250", orange), ("101", green)];
        assert_eq!(
            shown,
            balances.map(|(text, colour)| (text.to_owned(), colour))
        );

        let text = report(app)?;
        let held = settled(&text)?;
        assert!(
            held.len() == MEMBERS.len() && held.values().all(|gold| *gold == 651 / 3),
            "unequal shares {held:?} after {text:?}"
        );
        Ok(())
    })
}

#[test]
fn a_member_without_numbers_reads_dashes() -> TestResult {
    scenario(&[597], async |app, peer| {
        leader(app, peer).await?;
        select(app, Tool::Party)?;
        let (_, id, _) = command(peer).await?;
        let sent = hunt::HuntInterval {
            number: 4,
            elapsed_seconds: 60,
            source: hunt::ValuationSource::Market,
            members: vec![hunt::Member {
                handle: 7,
                name: "Leader".into(),
                available: false,
                ..Default::default()
            }],
        };
        reply(peer, 2, id, &sent.encode()?).await?;
        when_report(app, "Party interval 4 | 60 s").await?;
        app.update();
        let world = app.world_mut();
        let row = world
            .query_filtered::<Entity, With<member_rows::Row>>()
            .single(world)?;
        let mut shown = Vec::new();
        let mut open = vec![row];
        while let Some(entity) = open.pop() {
            shown.extend(app.world().get::<Text>(entity).map(|text| text.0.clone()));
            let children = app.world().get::<Children>(entity);
            open.extend(children.into_iter().flatten().copied());
        }
        let values: Vec<_> = shown.iter().filter(|text| *text == "-").collect();
        assert_eq!(values.len(), 3, "{shown:?}");
        assert!(!shown.iter().any(|text| text == "0"), "{shown:?}");
        Ok(())
    })
}
