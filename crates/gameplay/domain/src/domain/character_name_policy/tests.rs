use super::*;
use sha2::{Digest, Sha256};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Deserialize)]
struct Vectors {
    schema: String,
    naming_policy_revision: u16,
    vectors: Vec<Vector>,
}

#[derive(Deserialize)]
struct Vector {
    name: String,
    result: String,
}

fn new_name(name: &str) -> Result<Result<(), NameRefusal>, String> {
    CharacterName::parse(name)
        .map(|name| check_new_name(&name))
        .map_err(|_| format!("{name} is outside the grammar"))
}

#[test]
fn the_files_are_the_platform_copies() {
    for (bytes, digest) in [
        (
            include_bytes!("policy.json").as_slice(),
            "cf7171f34bf11c9bc655bc97319c62604f0ba710adddebff49d3ca687670ef22",
        ),
        (
            include_bytes!("vectors.json").as_slice(),
            "e78d7eb76b026093071e6001f10d30389c4f6b9ad4f6a65689542ad156aacad7",
        ),
    ] {
        let found: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(found, digest);
    }
}

#[test]
fn every_shared_vector_gives_its_result() -> TestResult {
    let file: Vectors = serde_json::from_str(include_str!("vectors.json"))?;
    assert_eq!(file.schema, "oteryn.character-name-policy-vectors.v1");
    assert_eq!(file.naming_policy_revision, 2);
    for wanted in ["allowed", "reserved", "blocked"] {
        assert!(
            file.vectors.iter().any(|vector| vector.result == wanted),
            "no {wanted} vector"
        );
    }
    for vector in file.vectors {
        let result = match new_name(&vector.name)? {
            Ok(()) => "allowed",
            Err(NameRefusal::Reserved) => "reserved",
            Err(NameRefusal::Blocked) => "blocked",
        };
        assert_eq!(result, vector.result, "{}", vector.name);
    }
    Ok(())
}

#[test]
fn every_entry_is_lower_case_and_refuses_itself() -> TestResult {
    let policy: Policy = serde_json::from_str(include_str!("policy.json"))?;
    assert_eq!(policy._schema, "oteryn.character-name-policy.v1");
    assert_eq!(policy._revision, 2);
    for entry in policy.blocked.anywhere.iter().chain(&policy.blocked.words) {
        assert!(entry.len() > 2 && entry.bytes().all(|b| b.is_ascii_lowercase()));
        assert_eq!(new_name(entry)?, Err(NameRefusal::Blocked), "{entry}");
        assert_eq!(
            new_name(&entry.to_ascii_uppercase())?,
            Err(NameRefusal::Blocked)
        );
    }
    for entry in policy
        .reserved
        .words
        .iter()
        .chain(&policy.reserved.prefixes)
    {
        assert!(entry.bytes().all(|b| b.is_ascii_lowercase()));
        assert_eq!(new_name(entry)?, Err(NameRefusal::Reserved), "{entry}");
    }
    Ok(())
}

#[test]
fn an_unreadable_policy_refuses_every_name() {
    assert_eq!(check(None, "Aldric"), Err(NameRefusal::Reserved));
}

/// Reading a name that a Character already holds never depends on this policy.
#[test]
fn a_refused_name_still_parses() -> TestResult {
    for name in ["Oteryn", "Gamemaster", "Gm Aldric"] {
        assert_eq!(new_name(name)?, Err(NameRefusal::Reserved), "{name}");
        assert!(CharacterName::parse(name).is_ok_and(|parsed| parsed.as_str() == name));
    }
    Ok(())
}
