//! Which callbacks settle Premium before the quest writer reads it.
use super::super::{Admission, load};
use crate::quest::make_believe;

#[test]
fn a_premium_quest_settles_premium_for_a_lever_without_its_own_guard() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    // The published lever is authored outside the loaded base file. It carries no guard of its own.
    let mut lever = load()?
        .into_iter()
        .find(|callback| callback.key.ends_with("/behemoth"))
        .ok_or("template")?;
    lever.quest = make_believe::QUEST.into();
    lever.key = make_believe::MAIOR_FIGHT.into();
    lever.requires_premium = false;
    lever.premium_required = false;
    lever.admission = None;
    assert!(!lever.requires_live_premium());
    assert!(!lever.writer_reads_premium(None));
    assert!(lever.writer_reads_premium(Some(loaded.catalogue())));
    lever.quest = "oteryn:quest.none".into();
    assert!(!lever.writer_reads_premium(Some(loaded.catalogue())));
    Ok(())
}

#[test]
fn m03_structured_premium_uses_the_same_live_gate_as_legacy_callbacks() -> Result<(), String> {
    let mut callback = load()?
        .into_iter()
        .find(|c| c.key.ends_with("/behemoth"))
        .ok_or("template")?;
    callback.requires_premium = false;
    callback.admission = Some(Admission {
        head_equipment: None,
        regular_blessings: false,
        promotion: false,
        premium: true,
    });
    assert!(
        callback.requires_live_premium(),
        "structured Premium must reach the live gate"
    );
    callback.admission = None;
    callback.requires_premium = true;
    assert!(callback.requires_live_premium());
    callback.requires_premium = false;
    assert!(!callback.requires_live_premium());
    Ok(())
}
