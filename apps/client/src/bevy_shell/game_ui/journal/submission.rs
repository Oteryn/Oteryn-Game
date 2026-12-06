//! Retain the original journal action while Bevy completes its editor queue.
use super::*;
#[derive(Clone)]
pub(super) struct Pending {
    action: Action,
    source: Entity,
    fields: Vec<Entity>,
}
fn editing(text: &EditableText) -> bool {
    text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
}
pub(super) fn request(
    owner: &mut HostOwner,
    state: &mut State,
    action: Action,
    fields: &Query<(Entity, &Field, &EditableText)>,
    source: Entity,
) {
    state.pending = None;
    if matches!(
        action.kind,
        Kind::Search
            | Kind::Sort
            | Kind::Refresh
            | Kind::MyVocation
            | Kind::Vocation
            | Kind::Premium
            | Kind::Group
    ) && fields.iter().any(|(_, _, text)| editing(text))
    {
        state.pending = Some(Pending {
            action,
            source,
            fields: fields.iter().map(|(id, _, _)| id).collect(),
        });
    } else {
        actions::perform(owner, state, action, &actions::values(fields));
    }
}
pub(super) fn finish(
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    fields: Query<(Entity, &Field, &EditableText)>,
    guard: ModalGuard,
) {
    finish_pending_action(&mut owner, &mut state, &fields, &guard);
    if state
        .key
        .is_some_and(|key| key.tab == Tab::Spells && key.generation == owner.generation())
        && let Some(play) = &owner.play
    {
        if let Some(error) = play.link.take_own_vocation_error() {
            state.feedback = error.into();
        } else if state.feedback == actions::WAITING_FOR_VOCATION
            && !play.link.cyclopedia_character_panel().own_vocation_pending
        {
            state.feedback.clear();
        }
    }
}

fn finish_pending_action(
    owner: &mut HostOwner,
    state: &mut State,
    fields: &Query<(Entity, &Field, &EditableText)>,
    guard: &ModalGuard,
) {
    let Some(pending) = state.pending.take() else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    let visible = match pending.action.key.tab {
        Tab::Quests => {
            let quest = play.link.quest_panel();
            quest.open
        }
        Tab::Spells => {
            let book = play.link.spellbook_state();
            let catalogue = play.link.spell_catalog_panel();
            book.open || catalogue.open || catalogue.archive_open
        }
    };
    if !visible
        || state.key != Some(pending.action.key)
        || owner.generation() != pending.action.key.generation
        || owner.modal_active()
        || !guard.allows(pending.source)
        || fields.iter().count() != pending.fields.len()
        || pending
            .fields
            .iter()
            .any(|id| !guard.allows(*id) || fields.get(*id).is_err())
    {
        return;
    }
    if fields.iter().any(|(_, _, text)| editing(text)) {
        state.pending = Some(pending);
        return;
    }
    actions::perform(owner, state, pending.action, &actions::values(fields));
}
