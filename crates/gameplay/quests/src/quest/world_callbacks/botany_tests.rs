use crate::quest::{authored_bindings::Bindings, loader, world_callbacks};

#[test]
fn botany_web_accepts_destroy_weapons_but_not_arbitrary_tools() -> Result<(), String> {
    let bindings = Bindings::parse(include_bytes!(
        "../../../../../../content/quests/authored-bindings/an_interest_in_botany_journey.json"
    ))?;
    let loaded = loader::load_embedded_quest_state_with_bindings("content-1", &bindings)
        .map_err(|e| format!("{e:?}"))?;
    let callbacks = world_callbacks::load_for(loaded.catalogue())?;
    let tool = callbacks
        .iter()
        .find(|c| c.key.ends_with("/an-interest-in-botany/s3-web"))
        .and_then(|c| c.item_on_target.as_ref())
        .ok_or("web")?;
    assert!(tool.reusable && tool.selected_instance);
    assert!(
        tool.alternatives
            .iter()
            .any(|key| key == "oteryn:item.tibia.i3264")
    );
    assert!(
        !tool
            .alternatives
            .iter()
            .any(|key| key == "oteryn:item.tibia.i5908")
    );
    Ok(())
}
