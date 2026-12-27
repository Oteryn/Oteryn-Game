//! Source metadata only; native admission remains with its existing owners.
//! The table is `rulesets/encounters/soulpit/source-bestiary.json`, written by
//! capture_soulpit_bestiary.py from exact Crystal 201189f and decoded at compile time.
use super::SourceMonsterFacts;
use crate::domain::const_json::ConstJson;

const MONSTER_COUNT: usize = 1875;
const CANDIDATE_COUNT: usize = 819;

struct Table {
    roster_sha256: &'static str,
    monsters: [SourceMonsterFacts; MONSTER_COUNT],
    bestiary_indices: [usize; CANDIDATE_COUNT],
}

// Constants below borrow from it, which a static would not allow in a const.
#[allow(clippy::large_const_arrays)]
const TABLE: Table = read(include_str!(
    "../../../../../../rulesets/encounters/soulpit/source-bestiary.json"
));

pub const SOURCE_BESTIARY_ROSTER_SHA256: &str = TABLE.roster_sha256;
pub(super) const MONSTERS: &[SourceMonsterFacts] = &TABLE.monsters;
/// Positions in [`MONSTERS`] in ascending, unique race-ID order.
pub(super) const BESTIARY_INDICES: &[usize] = &TABLE.bestiary_indices;

const fn read(document: &'static str) -> Table {
    let mut json = ConstJson::new(document);
    json.token(b'{');
    json.field("schema");
    json.literal("OTERYN_SOULPIT_SOURCE_BESTIARY_TABLE/v1");
    json.next_field("source_revision");
    json.text();
    json.next_field("roster_sha256");
    let roster_sha256 = json.text();
    json.next_field("monsters");
    json.token(b'[');
    let mut monsters = [SourceMonsterFacts {
        registration_name: "",
        name: "",
        race_id: None,
        class: "",
        race: 0,
        stars: 0,
    }; MONSTER_COUNT];
    let mut index = 0;
    while index < MONSTER_COUNT {
        json.element(index);
        json.token(b'{');
        json.field("registration_name");
        monsters[index].registration_name = json.text();
        json.next_field("name");
        monsters[index].name = json.text();
        json.next_field("race_id");
        monsters[index].race_id = json.optional_u16();
        json.next_field("class");
        monsters[index].class = json.text();
        json.next_field("race");
        monsters[index].race = json.u8();
        json.next_field("stars");
        monsters[index].stars = json.u8();
        json.token(b'}');
        index += 1;
    }
    json.token(b']');
    json.next_field("bestiary_indices");
    json.token(b'[');
    let mut bestiary_indices = [0; CANDIDATE_COUNT];
    let mut previous = None;
    index = 0;
    while index < CANDIDATE_COUNT {
        json.element(index);
        let position = json.u16() as usize;
        let Some(race) = monsters[position].race_id else {
            unreachable!()
        };
        if let Some(previous) = previous {
            assert!(race > previous, "Bestiary race IDs must ascend");
        }
        previous = Some(race);
        bestiary_indices[index] = position;
        index += 1;
    }
    json.token(b']');
    json.token(b'}');
    json.finish();
    Table {
        roster_sha256,
        monsters,
        bestiary_indices,
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    #[test]
    fn the_embedded_document_is_the_reviewed_capture() {
        let document =
            include_bytes!("../../../../../../rulesets/encounters/soulpit/source-bestiary.json");
        assert_eq!(
            Sha256::digest(document)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "f47d03fe0c7ee4aa98a8c59b14ef859d472a284b3e9ff1668edc6b02f4c55dd2"
        );
        assert_eq!(super::MONSTERS.len(), 1875);
        assert_eq!(super::BESTIARY_INDICES.len(), 819);
    }
}
