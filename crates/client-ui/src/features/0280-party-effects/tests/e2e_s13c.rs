//! S13c client replay: the party spell's condition shows on both members' PARTY EFFECTS panel.
//! The raw `PARTY_EFFECTS_QUERY` result payloads the server sent to the caster and the member
//! (named in `s13c-expected.txt`) are fed to `PartyEffectsPanel::finish`
//! (`state.rs`), read through `panel_text` (`view.rs`); `s13c-expected.txt` names the spell slot.
//! Run explicitly with the capture directory from the current qualification attempt.
use super::*;

const LABELS: [&str; 5] = [
    "Train Party",
    "Protect Party",
    "Enchant Party",
    "Heal Party",
    "Enlighten Party",
];

fn payloads() -> Result<(usize, Vec<u8>, Vec<u8>), String> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("S13c replay requires a live capture directory")?;
    let root = std::path::Path::new(&root);
    let read = |name: &str| std::fs::read(root.join(name)).map_err(|e| format!("{name}: {e}"));
    let expected = std::fs::read_to_string(root.join("s13c-expected.txt"))
        .map_err(|e| format!("s13c-expected.txt: {e}"))?;
    let slot = expected
        .lines()
        .find_map(|line| line.strip_prefix("slot="))
        .ok_or("slot= missing")?
        .parse::<usize>()
        .map_err(|e| format!("slot: {e}"))?;
    if slot != 2 {
        return Err("S13c expected Enchant Party in slot 2".into());
    }
    let bound_payload = |role: &str| {
        let prefix = format!("{role}=");
        let name = expected
            .lines()
            .find_map(|line| line.strip_prefix(&prefix))
            .ok_or_else(|| format!("missing {role} capture"))?;
        if !name.starts_with(&format!("{role}-"))
            || !name.ends_with(".bin")
            || std::path::Path::new(name).file_name() != Some(std::ffi::OsStr::new(name))
        {
            return Err(format!("invalid {role} capture filename"));
        }
        read(name)
    };
    Ok((slot, bound_payload("caster")?, bound_payload("member")?))
}

#[test]
#[ignore = "requires live S13c captures"]
fn e2e_s13c_party_spell_condition_shows_on_both_members() -> Result<(), String> {
    let (slot, caster, member) = payloads()?;
    let label = *LABELS.get(slot).ok_or("slot out of range")?;
    for (who, payload) in [("caster", caster), ("member", member)] {
        let mut panel = PartyEffectsPanel {
            selected: true,
            ..PartyEffectsPanel::default()
        };
        assert_eq!(request(&mut panel), Some(Vec::new()), "{who}");
        assert!(panel.finish(true, &payload), "{who}");
        let value = panel.snapshot.ok_or("snapshot absent")?;
        assert!(value.in_party, "{who} is in the party");
        assert!(
            value.party_spell_remaining_ms[slot] > 0,
            "{who} carries the condition"
        );
        for (other, remaining) in value.party_spell_remaining_ms.iter().enumerate() {
            if other != slot {
                assert_eq!(*remaining, 0, "{who} slot {other}");
            }
        }
        let text = panel_text(&panel);
        let shown = text
            .split("\r\n")
            .filter(|line| line.contains(" Party: "))
            .collect::<Vec<_>>();
        let seconds = value.party_spell_remaining_ms[slot].div_ceil(1000);
        assert_eq!(shown, vec![format!("{label}: {seconds}s")], "{who}");

        let retained = panel.snapshot;
        assert!(!panel.finish(false, &[]));
        assert_eq!(panel.snapshot, retained);
        assert!(!panel.finish(true, &[0]));
        assert_eq!(panel.snapshot, retained);
        assert_eq!(
            panel_text(&panel),
            "Party effects could not be refreshed. Try Refresh."
        );
    }
    Ok(())
}
