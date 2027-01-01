//! The file in its sections.
use super::*;
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn the_checked_in_file_has_every_section_and_each_is_valid() -> TestResult {
    let places = split(FILE)?;
    for section in SECTIONS {
        let place = places
            .get(section as usize)
            .cloned()
            .flatten()
            .ok_or(section.name())?;
        assert_eq!(FILE.get(place), Some(section.compiled()));
        section
            .check(section.compiled())
            .map_err(|error| format!("{}: {error}", section.name()))?;
    }
    // Every other reader of JSON sees the same four parts.
    let whole: BTreeMap<String, serde_json::Value> = serde_json::from_str(FILE)?;
    for section in SECTIONS {
        let part: serde_json::Value = serde_json::from_str(section.compiled())?;
        assert_eq!(whole.get(section.name()), Some(&part));
    }
    Ok(())
}

#[test]
fn strings_escapes_and_nesting_do_not_mislead_the_cut() -> TestResult {
    let raw = "\n{ \"a\\\"}\" :{\"x\":\"}\\\\\",\"y\":[1,{\"z\":\"\\\"]\"}]} ,\"b\":-1.5e3,\r\n\
               \"c\" : \"a,\\\"b\" , \"d\":[ ],\"e\":null}\n";
    let found: Vec<_> = entries(raw)?
        .into_iter()
        .map(|(name, place)| (name, raw.get(place).unwrap_or_default()))
        .collect();
    let wanted = [
        ("a\"}", "{\"x\":\"}\\\\\",\"y\":[1,{\"z\":\"\\\"]\"}]}"),
        ("b", "-1.5e3"),
        ("c", "\"a,\\\"b\""),
        ("d", "[ ]"),
        ("e", "null"),
    ]
    .map(|(name, text)| (name.to_owned(), text));
    assert_eq!(found, wanted);
    assert!(entries(" {} ")?.is_empty());
    for raw in ["", "[]", "{", "{\"a\":1,}", "{\"a\":1} x"] {
        assert!(entries(raw).is_err(), "{raw}");
    }
    Ok(())
}

#[test]
fn an_unknown_or_repeated_section_is_refused_and_a_missing_one_is_not() {
    for raw in [r#"{"size":{}}"#, r#"{"look":{},"icons":{},"look":{}}"#] {
        assert!(split(raw).is_err(), "{raw}");
    }
    assert_eq!(Section::Look.place(r#"{"icons":{}}"#), Ok(None));
}

#[test]
fn one_section_is_replaced_or_added_and_the_rest_keeps_its_bytes() {
    let raw = "{ \"sizes\" : {},\n\t\"look\": {\"a\": {}}, \"icons\":{}  }";
    assert_eq!(
        Section::Look.replaced(raw, "{}").as_deref(),
        Ok("{ \"sizes\" : {},\n\t\"look\": {}, \"icons\":{}  }")
    );
    assert_eq!(
        Section::Windows
            .replaced("{\"look\": {} }", "{}")
            .as_deref(),
        Ok("{\"look\": {},\n\"windows\": {} }")
    );
    assert_eq!(
        Section::Windows.replaced("{}", "{}").as_deref(),
        Ok("{\n\"windows\": {}\n}")
    );
}

#[test]
fn valid_old_files_are_taken_over_and_stay_untouched() -> TestResult {
    let folder = tempfile::tempdir()?;
    let look = "{\n  \"exit.panel\": {\"width\": 99}\n}\n";
    std::fs::write(folder.path().join("widget_defaults.json"), look)?;
    std::fs::write(folder.path().join("windows.json"), "{broken")?;
    let file = compose(folder.path());
    let text = |section: Section| -> Result<String, Box<dyn std::error::Error>> {
        let place = section.place(&file)?.ok_or(section.name())?;
        Ok(file.get(place).ok_or("no text")?.to_owned())
    };
    assert_eq!(text(Section::Look)?, look.trim());
    for section in [Section::Sizes, Section::Windows, Section::Icons] {
        assert_eq!(text(section)?, section.compiled());
    }
    assert_eq!(
        std::fs::read_to_string(folder.path().join("widget_defaults.json"))?,
        look
    );
    assert_eq!(std::fs::read_dir(folder.path())?.count(), 2);
    Ok(())
}
