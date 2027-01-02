//! The connection that owns a server modal.
use super::rules::Selection;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::server_modal::Answer;
use oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_ANSWER;
use oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY;
use oteryn_protocol_oteryn::server_modal::Dialog;
use oteryn_protocol_oteryn::server_modal::Reply;
use oteryn_protocol_oteryn::server_modal::input::DialogInput;
use oteryn_protocol_oteryn::server_modal::input::InputAnswer;
use oteryn_protocol_oteryn::server_modal::input::InputValue;
use oteryn_protocol_oteryn::server_modal::input::encode_dialog_with_input;
use sha2::Digest;
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

pub type Root = (GameSessionId, u64);

// BED0-RL-01. An exact replay of an offer keeps the original deadline.
const BED_RESERVATION_WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Entry {
    pending: Option<Dialog>,
    seen: Option<[u8; 32]>,
    answered: Option<Answer>,
    answered_terminal: bool,
    terminal_replies: bool,
    selection: Option<super::rules::Selection>,
    /// The first phase owns the request even after the answer handler advances.
    initial_selection: Option<super::rules::Selection>,
    bed_deadline: Option<Instant>,
    notification: Option<Dialog>,
    login_notice: Option<Dialog>,
    submitted: Option<Answer>,
    /// Capability 490: dialog replies carry their input block on this connection.
    input_replies: bool,
    defaults: bool,
    /// The input the pending dialog asks for.
    input: Option<DialogInput>,
    /// The value and "don't show again" choice checked for the pending dialog.
    answer_input: Option<AnswerInput>,
    /// The checked input bound to the last acknowledged answer.
    answered_input: Option<AnswerInput>,
}

/// What a capability 490 answer adds to the button and choice, handed to the dialog's owner:
/// the checked value and the "don't show again" choice.
pub type AnswerInput = (Option<InputValue>, bool);

impl Entry {
    fn clear_rule(&mut self) {
        self.pending = None;
        self.selection = None;
        self.initial_selection = None;
        self.bed_deadline = None;
        self.submitted = None;
        self.input = None;
        self.answer_input = None;
    }

    /// The pending dialog as this connection receives it.
    fn dialog_reply(&self, dialog: &Dialog) -> Option<Vec<u8>> {
        let mut dialog = dialog.clone();
        if !self.defaults {
            dialog.default_button = None;
        }
        if self.input_replies {
            encode_dialog_with_input(&dialog, self.input.as_ref()).ok()
        } else {
            Reply::Dialog(dialog).encode().ok()
        }
    }

    fn record_answer(&mut self, answer: Answer, terminal: bool) {
        self.pending = None;
        self.selection = None;
        self.initial_selection = None;
        self.bed_deadline = None;
        self.submitted = None;
        self.input = None;
        self.answered = Some(answer);
        self.answered_terminal = terminal;
        self.answered_input = self.answer_input.take();
    }
}

#[derive(Default)]
pub struct State {
    next: u32,
    entries: HashMap<Root, Entry>,
}

impl State {
    fn expire_beds(&mut self, now: Instant) {
        for entry in self.entries.values_mut() {
            // An answer submitted before expiry holds the pair through its
            // fenced writer turn. Its completion, refusal or close settles it.
            if entry.submitted.is_none() && entry.bed_deadline.is_some_and(|end| now >= end) {
                entry.clear_rule();
            }
        }
    }

    fn bed_claimant(&self, key: (RuntimeScopeRefV1, TilePos)) -> Option<Root> {
        self.entries
            .iter()
            .find_map(|(root, entry)| match &entry.selection {
                Some(Selection::Bed(bed)) if bed.key() == Some(key) => Some(*root),
                _ => None,
            })
    }
}

#[derive(Default)]
pub struct ModalHub {
    state: Mutex<State>,
}

impl ModalHub {
    pub fn offer_rule(&self, root: Root, dialog: Dialog, selection: Selection) -> Option<Vec<u8>> {
        self.offer_rule_with_input(root, dialog, None, selection)
    }

    /// [`Self::offer_rule`] for a dialog that asks for an amount or text (capability 490). The
    /// owner receives the checked value with the selection; a connection without 490 is never
    /// offered an input dialog.
    pub fn offer_rule_with_input(
        &self,
        root: Root,
        mut dialog: Dialog,
        input: Option<DialogInput>,
        selection: Selection,
    ) -> Option<Vec<u8>> {
        if root.1 == 0 || !dialog.valid() || input.as_ref().is_some_and(|input| !input.valid()) {
            return None;
        }
        let mut state = self.state.lock().ok()?;
        let now = Instant::now();
        state.expire_beds(now);
        if let Selection::Bed(bed) = &selection
            && (!state
                .entries
                .get(&root)
                .is_some_and(|entry| entry.terminal_replies)
                || state
                    .bed_claimant(bed.key()?)
                    .is_some_and(|claimant| claimant != root))
        {
            return None;
        }
        if let Some(entry) = state.entries.get(&root) {
            if let Some(pending) = &entry.pending {
                let original = entry
                    .initial_selection
                    .as_ref()
                    .or(entry.selection.as_ref());
                return original
                    .filter(|original| original.same_request(&selection))
                    .and_then(|_| entry.dialog_reply(pending));
            }
            if entry.notification.is_some() || (input.is_some() && !entry.input_replies) {
                return None;
            }
        } else if state.entries.len() >= 256 || input.is_some() {
            return None;
        }
        state.next = state.next.checked_add(1)?;
        dialog.id = state.next;
        let entry = state.entries.entry(root).or_default();
        let previous = std::mem::replace(&mut entry.input, input);
        let Some(bytes) = entry.dialog_reply(&dialog) else {
            entry.input = previous;
            return None;
        };
        entry.pending = Some(dialog);
        entry.bed_deadline =
            matches!(selection, Selection::Bed(_)).then(|| now + BED_RESERVATION_WINDOW);
        entry.selection = Some(selection);
        entry.answered = None;
        entry.answered_terminal = false;
        entry.submitted = None;
        entry.answer_input = None;
        entry.answered_input = None;
        Some(bytes)
    }

    /// Capability 490 was selected on this connection: dialog replies carry the input block.
    pub fn select_input(&self, root: Root) -> Option<()> {
        if root.1 == 0 {
            return None;
        }
        let mut state = self.state.lock().ok()?;
        if !state.entries.contains_key(&root) && state.entries.len() >= 256 {
            return None;
        }
        state.entries.entry(root).or_default().input_replies = true;
        Some(())
    }

    pub fn select_defaults(&self, root: Root) -> Option<()> {
        if root.1 == 0 {
            return None;
        }
        let mut state = self.state.lock().ok()?;
        if !state.entries.contains_key(&root) && state.entries.len() >= 256 {
            return None;
        }
        state.entries.entry(root).or_default().defaults = true;
        Some(())
    }

    /// Check a capability 490 answer against the pending dialog's input before the V1 answer
    /// reaches its owner: a cancel button carries no value, an input dialog needs an accepted
    /// value and any other dialog none. A retry of a checked answer must repeat it exactly.
    pub fn check_answer_input(&self, root: Root, answer: &InputAnswer) -> Option<()> {
        let mut state = self.state.lock().ok()?;
        let entry = state.entries.get_mut(&root)?;
        if !entry.input_replies {
            return None;
        }
        let recorded: AnswerInput = (answer.value.clone(), answer.dont_show_again);
        if entry.answered == Some(answer.answer) {
            return (entry.answered_input.as_ref() == Some(&recorded)).then_some(());
        }
        let pending = entry.pending.as_ref()?;
        if pending.id != answer.answer.dialog_id {
            return None;
        }
        let cancelled = pending.cancel_button == Some(answer.answer.button_id);
        let valid = match (&entry.input, &answer.value) {
            (_, None) => cancelled || entry.input.is_none(),
            (Some(input), Some(value)) => !cancelled && input.accepts(value),
            (None, Some(_)) => false,
        };
        if !valid
            || entry
                .answer_input
                .as_ref()
                .is_some_and(|sent| entry.submitted.is_some() && *sent != recorded)
        {
            return None;
        }
        entry.answer_input = Some(recorded);
        Some(())
    }

    /// The owner's selection with the checked capability 490 value and "don't show again"
    /// choice of this answer (no value and `false` for a connection without 490).
    pub fn rule_selection(
        &self,
        root: Root,
        answer: Answer,
    ) -> Option<(super::rules::Selection, Option<InputValue>, bool)> {
        let mut state = self.state.lock().ok()?;
        state.expire_beds(Instant::now());
        let entry = state.entries.get_mut(&root)?;
        if !entry.pending.as_ref()?.accepts(answer)
            || entry.submitted.is_some_and(|sent| sent != answer)
        {
            return None;
        }
        let (value, dont_show_again) = if entry.input_replies {
            entry.answer_input.clone()?
        } else {
            (None, false)
        };
        let selection = entry.selection.clone()?;
        if answer.button_id != 2 {
            entry.submitted = Some(answer);
        }
        Some((selection, value, dont_show_again))
    }

    pub fn finish_rule(&self, root: Root, answer: Answer) -> Option<Vec<u8>> {
        self.finish(root, answer, false)
    }

    pub fn finish_terminal_rule(&self, root: Root, answer: Answer) -> Option<Vec<u8>> {
        self.finish(root, answer, true)
    }

    /// Acknowledge the checked input and publish the next rule dialog on the same root.
    pub fn advance_input_rule(
        &self,
        root: Root,
        answer: Answer,
        mut dialog: Dialog,
        selection: super::rules::Selection,
    ) -> Option<Vec<u8>> {
        let mut state = self.state.lock().ok()?;
        let State { next, entries } = &mut *state;
        let entry = entries.get_mut(&root)?;
        if entry.input.is_none() || entry.submitted != Some(answer) || !dialog.valid() {
            return None;
        }
        dialog.id = next.checked_add(1)?;
        let acknowledgement = Reply::Answered(answer).encode().ok()?;
        *next = dialog.id;
        let original = entry
            .initial_selection
            .take()
            .or_else(|| entry.selection.take());
        entry.record_answer(answer, false);
        entry.initial_selection = original;
        entry.pending = Some(dialog);
        entry.selection = Some(selection);
        Some(acknowledgement)
    }

    fn finish(&self, root: Root, answer: Answer, terminal: bool) -> Option<Vec<u8>> {
        let mut state = self.state.lock().ok()?;
        let entry = state.entries.get_mut(&root)?;
        if entry.selection.is_none()
            || (terminal && !entry.terminal_replies)
            || (terminal && entry.pending.as_ref()?.cancel_button == Some(answer.button_id))
            || !entry.pending.as_ref()?.accepts(answer)
            || entry.submitted.is_some_and(|sent| sent != answer)
        {
            return None;
        }
        entry.record_answer(answer, terminal);
        accepted(answer, terminal).encode().ok()
    }

    pub fn accepts_terminal_reply(&self, root: Root) -> bool {
        self.state.lock().ok().is_some_and(|state| {
            state
                .entries
                .get(&root)
                .is_some_and(|entry| entry.terminal_replies)
        })
    }

    /// A proved refusal performed no mutation, so the player may correct or cancel it.
    pub fn refused_rule(&self, root: Root, answer: Answer) -> Option<()> {
        let mut state = self.state.lock().ok()?;
        let entry = state.entries.get_mut(&root)?;
        if entry.submitted != Some(answer) || entry.selection.is_none() {
            return None;
        }
        entry.submitted = None;
        entry.answer_input = None;
        state.expire_beds(Instant::now());
        Some(())
    }

    pub fn queue_login_notice(&self, root: Root, dialog: Dialog) {
        if !dialog.valid() {
            return;
        }
        if let Ok(mut state) = self.state.lock()
            && (state.entries.contains_key(&root) || state.entries.len() < 256)
        {
            state.entries.entry(root).or_default().login_notice = Some(dialog);
        }
    }

    pub fn release_store_submission(&self, root: Root, answer: Answer) {
        if let Ok(mut state) = self.state.lock()
            && let Some(entry) = state.entries.get_mut(&root)
            && entry.submitted == Some(answer)
        {
            // A parked checkout can redispatch its retained command directly, without
            // checking the input block again. A new answer can replace the checked input.
            entry.submitted = None;
        }
    }

    pub fn notify(&self, root: Root, dialog: Dialog) -> Option<()> {
        let mut state = self.state.lock().ok()?;
        state.entries.get_mut(&root)?.notification = Some(dialog);
        Some(())
    }
    pub fn release_unreachable_beds(&self, runtime: &ChannelRuntimeV1, scope: RuntimeScopeRefV1) {
        if let Ok(mut state) = self.state.lock() {
            for entry in state.entries.values_mut() {
                if let Some(Selection::Bed(bed)) = &entry.selection
                    && bed.key().is_some_and(|(reserved, _)| reserved == scope)
                    && entry.submitted.is_none()
                    && !bed.reachable(runtime)
                {
                    entry.clear_rule();
                }
            }
        }
    }

    pub fn release_bed(&self, root: Root) {
        if let Ok(mut state) = self.state.lock()
            && let Some(entry) = state.entries.get_mut(&root)
            && matches!(entry.selection, Some(Selection::Bed(_)))
        {
            entry.clear_rule();
        }
    }

    /// The existing direct skill ingress may not bypass a pending modal claim.
    pub fn bed_reserved(&self, scope: RuntimeScopeRefV1, head: TilePos) -> bool {
        self.state.lock().map_or(true, |mut state| {
            state.expire_beds(Instant::now());
            state.bed_claimant((scope, head)).is_some()
        })
    }

    pub fn pending_dialog(&self, root: Root, dialog_id: u32) -> bool {
        self.state.lock().is_ok_and(|state| {
            state
                .entries
                .get(&root)
                .and_then(|entry| entry.pending.as_ref())
                .is_some_and(|dialog| dialog.id == dialog_id)
        })
    }

    pub fn offer_reading(&self, root: Root, dialog: Dialog) -> Option<()> {
        if !dialog.valid() {
            return None;
        }
        let mut state = self.state.lock().ok()?;
        if !state.entries.contains_key(&root) && state.entries.len() >= 256 {
            return None;
        }
        let entry = state.entries.entry(root).or_default();
        if entry.pending.is_some() || entry.notification.is_some() {
            return None;
        }
        entry.notification = Some(dialog);
        Some(())
    }
    pub fn leave(&self, root: Root) {
        if let Ok(mut state) = self.state.lock() {
            state.entries.remove(&root);
        }
    }
    pub fn execute(
        &self,
        root: Root,
        kind: u32,
        payload: &[u8],
        mut offer: Option<Dialog>,
    ) -> Option<Vec<u8>> {
        if root.1 == 0 {
            return None;
        }
        let mut state = self.state.lock().ok()?;
        state.expire_beds(Instant::now());
        let reply = match kind {
            COMMAND_TYPE_SERVER_MODAL_QUERY => {
                if oteryn_protocol_oteryn::server_modal::decode_query(payload).ok()? {
                    if !state.entries.contains_key(&root) && state.entries.len() >= 256 {
                        return None;
                    }
                    state.entries.entry(root).or_default().terminal_replies = true;
                }
                if let Some(entry) = state.entries.get(&root)
                    && let Some(dialog) = entry.pending.as_ref()
                {
                    return entry.dialog_reply(dialog);
                }
                let notification = state
                    .entries
                    .get_mut(&root)
                    .and_then(|entry| entry.notification.take());
                let notice = notification.is_none();
                let Some(mut dialog) = notification
                    .or_else(|| state.entries.get_mut(&root)?.login_notice.take())
                    .or_else(|| offer.take())
                else {
                    return Reply::None.encode().ok();
                };
                dialog.id = 1;
                let bytes = Reply::Dialog(dialog.clone()).encode().ok()?;
                let digest: [u8; 32] = Sha256::digest(&bytes).into();
                if notice
                    && state
                        .entries
                        .get(&root)
                        .is_some_and(|entry| entry.seen == Some(digest))
                {
                    return Reply::None.encode().ok();
                }
                if !state.entries.contains_key(&root) && state.entries.len() >= 256 {
                    return None;
                }
                state.next = state.next.checked_add(1)?;
                dialog.id = state.next;
                let entry = state.entries.entry(root).or_default();
                if notice {
                    entry.seen = Some(digest);
                }
                entry.input = None;
                entry.answer_input = None;
                entry.answered_input = None;
                entry.pending = Some(dialog.clone());
                return entry.dialog_reply(&dialog);
            }
            COMMAND_TYPE_SERVER_MODAL_ANSWER => {
                let answer = Answer::decode(payload).ok()?;
                let entry = state.entries.get_mut(&root)?;
                if entry.answered == Some(answer) {
                    return accepted(answer, entry.answered_terminal).encode().ok();
                }
                // Gameplay answers must finish through their rule callback, including
                // retries after an uncertain debit; they cannot fall back to an info ack.
                if entry.selection.is_some() {
                    return None;
                }
                if !entry.pending.as_ref()?.accepts(answer) {
                    return None;
                }
                entry.record_answer(answer, false);
                Reply::Answered(answer)
            }
            _ => return None,
        };
        reply.encode().ok()
    }
}

fn accepted(answer: Answer, terminal: bool) -> Reply {
    if terminal {
        Reply::AnsweredAndLoggedOut(answer)
    } else {
        Reply::Answered(answer)
    }
}
