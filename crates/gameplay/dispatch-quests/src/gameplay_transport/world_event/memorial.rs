use super::EVENT_SOURCES;
use oteryn_protocol_oteryn::chat::MAX_CHAT_TEXT_BYTES;
use std::borrow::Cow;

pub(super) fn lines(names: &[String]) -> Vec<Cow<'static, str>> {
    if names.is_empty() {
        return vec![Cow::Borrowed(EVENT_SOURCES.empty)];
    }
    let prefix = EVENT_SOURCES.heading;
    let mut result = Vec::new();
    let mut line = prefix.to_owned();
    for name in names {
        if line.len() > prefix.len() {
            if line.len() + name.len() + 3 > MAX_CHAT_TEXT_BYTES {
                line.push('.');
                result.push(Cow::Owned(line));
                line = prefix.to_owned();
            } else {
                line.push_str(", ");
            }
        }
        line.push_str(name);
    }
    line.push('.');
    result.push(Cow::Owned(line));
    result
}

#[test]
fn every_commissioner_fits_on_a_complete_chat_line() {
    let names: Vec<_> = (1..=100).map(|n| format!("Commissioner {n}")).collect();
    let pages = lines(&names);
    assert!(pages.len() > 1);
    assert!(pages.iter().all(|page| page.len() <= MAX_CHAT_TEXT_BYTES));
    let actual = pages
        .iter()
        .flat_map(|page| page[EVENT_SOURCES.heading.len()..page.len() - 1].split(", "))
        .collect::<Vec<_>>();
    assert_eq!(actual, names);
}
