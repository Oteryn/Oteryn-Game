//! The ordinary talk documents: the embedded ones load, an invalid one names its file.

use super::ordinary::{self, Role};
use super::{dark_trails, isle_of_evil};

const ROW: &str = r#"{"npc":"oteryn:npc.a","roles":["regional"]}"#;

fn document(rows: &str) -> String {
    format!(r#"{{"schema":1,"npcs":[{rows}]}}"#)
}

#[test]
fn the_embedded_documents_are_valid() -> Result<(), &'static str> {
    let talk = ordinary::document()?;
    assert!(talk.with_role(Role::LiteralShopFocus).next().is_some());
    assert!(!talk.shared_world_material().is_empty());
    assert!(!talk.trader_material().is_empty());
    Ok(())
}

#[test]
fn every_quest_line_row_resolves_its_lines() -> Result<(), &'static str> {
    let talk = ordinary::document()?;
    let mute = talk
        .dark_trails_npcs()
        .filter(|npc| dark_trails::messages(npc).is_none())
        .chain(
            talk.with_role(Role::IsleOfEvil)
                .filter(|npc| isle_of_evil::messages(npc).is_none()),
        )
        .collect::<Vec<_>>();
    assert!(mute.is_empty(), "rows without lines: {mute:?}");
    assert!(talk.dark_trails_npcs().next().is_some());
    assert!(talk.with_role(Role::IsleOfEvil).next().is_some());
    Ok(())
}

#[test]
fn a_new_document_adds_npcs() -> Result<(), String> {
    let (first, second) = (
        document(ROW),
        document(r#"{"npc":"oteryn:npc.b","roles":["regional"]}"#),
    );
    let talk = ordinary::load(&[("r4_a.json", &first), ("r4_b.json", &second)])?;
    assert_eq!(
        talk.with_role(Role::Regional).collect::<Vec<_>>(),
        ["oteryn:npc.a", "oteryn:npc.b"]
    );
    Ok(())
}

#[test]
fn an_invalid_document_is_refused_with_its_name() {
    let good = document(ROW);
    for bad in [
        document(r#"{"npc":"oteryn:npc.b","roles":["unknown"]}"#),
        document(r#"{"npc":"oteryn:npc.b","unknown":1}"#),
        document(r#"{"npc":"oteryn:item.b"}"#),
        document(ROW),
        r#"{"schema":2,"npcs":[]}"#.to_owned(),
        r#"{"schema":1,"npcs":[],"revision":{"trader":[{"npc":"oteryn:npc.a","field":"source"}]}}"#
            .to_owned(),
    ] {
        let result = ordinary::load(&[("r4_good.json", &good), ("r4_bad.json", &bad)]);
        assert!(
            result.is_err_and(|error| error.starts_with("r4_bad.json: ")),
            "{bad}"
        );
    }
}
