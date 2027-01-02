//! Voice rules transcribed from Crystal main@201189f871d23597b82caf88fd611454a2ddefb8,
//! data/scripts/creaturescripts/player/mount_sounds.lua:1-1185. Unlisted mounts are silent.

pub(super) fn voices(look: u32) -> &'static [&'static str] {
    usize::try_from(look)
        .ok()
        .and_then(|id| LINES.get(id))
        .copied()
        .unwrap_or_default()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiceGroup<'a> {
    looks: Vec<u16>,
    #[serde(borrow)]
    lines: Vec<&'a str>,
}

static LINES: std::sync::LazyLock<Vec<&[&str]>> = std::sync::LazyLock::new(|| {
    let mut lines: Vec<&[&str]> = Vec::new();
    for group in &VOICES.groups {
        assert!(!group.lines.is_empty() && !group.looks.is_empty());
        for &look in &group.looks {
            let index = usize::from(look);
            if index >= lines.len() {
                lines.resize(index + 1, &[]);
            }
            assert!(lines[index].is_empty());
            lines[index] = &group.lines;
        }
    }
    lines
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct VoicesContent {
    #[serde(borrow)]
    groups: Vec<VoiceGroup<'static>>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static VOICES: std::sync::LazyLock<VoicesContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/cosmetics/mount-voices.json"
    ))
    .expect("invalid cosmetics/mount-voices content")
});

#[test]
fn load_voices_content() {
    assert!(!VOICES.groups.is_empty());
    for group in &VOICES.groups {
        for &look in &group.looks {
            assert_eq!(voices(look.into()), group.lines.as_slice());
        }
    }
}
