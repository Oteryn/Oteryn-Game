use super::{Trigger, load_for};

#[test]
fn gnomebase_portal_publishes_a_read_only_gate_on_the_existing_track() -> Result<(), String> {
    let loaded = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    for key in [
        "oteryn:quest-callback/batch3/bigfoot_burden/gnomebase-18",
        "oteryn:quest-callback/batch3/bigfoot_burden/gnomebase-19",
    ] {
        let portal = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or("missing Gnomebase portal")?;
        assert_eq!(portal.trigger, Trigger::StepIn);
        assert!(portal.is_read_only());
        assert!(!portal.has_state_writes());
        assert!(catalogue.transition(&portal.key).is_none());
        let [gate] = portal.storage.as_slice() else {
            return Err("expected one QuestLine guard".into());
        };
        let track = catalogue.track(&gate.track).ok_or("missing QuestLine")?;
        assert_eq!(track.quest, portal.quest);
        assert!(track.initial < gate.minimum);
        assert!(gate.minimum <= track.max && track.max <= gate.maximum);
        assert!(portal.return_on_failure);
        assert!(portal.failure_teleport.is_none());
        assert!(portal.failure_message.is_some());
        assert!(portal.teleport.is_some());
    }
    Ok(())
}
