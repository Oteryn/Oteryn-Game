use super::*;

#[test]
fn an_aim_button_during_a_draft_aims_the_drafted_spell() -> TestResult {
    use crate::play::{BarAction, SpellAim};
    let (mut app, _) = super::super::super::tests::fixture()?;
    let mut draft = Some(vec![BarAction::Spell {
        name: "Mending".into(),
        words: "exura".into(),
        aim: SpellAim::Target,
    }]);
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    super::super::assign::apply(&mut owner, 0, Edit::AimSelfOrigin, &[], &mut draft);
    assert!(matches!(
        draft.as_deref(),
        Some([BarAction::Spell {
            aim: SpellAim::SelfOrigin,
            ..
        }])
    ));
    Ok(())
}

#[test]
fn a_multi_action_draft_takes_a_text_from_the_window() -> TestResult {
    use crate::play::BarAction;
    let (mut app, _commands) = super::super::super::tests::fixture()?;
    let generation = app.world().non_send::<HostOwner>().generation();
    app.world_mut()
        .resource_mut::<EditorState>()
        .open(0, generation);
    app.update();
    let multi = control(&mut app, |edit| matches!(edit, Edit::Multi))?;
    app.world_mut().trigger(Activate { entity: multi });
    set(&mut app, 2, "utani hur");
    for caption in ["Send text", "Insert text into chat"] {
        let button = captioned(&mut app, caption)?;
        app.world_mut().trigger(Activate { entity: button });
    }
    app.world_mut().trigger(Activate { entity: multi });
    let text = |send_automatically| BarAction::Text {
        text: "utani hur".into(),
        send_automatically,
    };
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert_eq!(
        link.slot_snapshot(0).and_then(|slot| slot.action),
        Some(BarAction::Multi {
            actions: vec![text(true), text(false)],
        })
    );
    Ok(())
}
