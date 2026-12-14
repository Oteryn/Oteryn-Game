use super::*;
use crate::combat_input::PlayCommand;
use crate::play::mailbox::logout::{
    ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
    ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug)]
enum Stage {
    Read,
    Probe(FeatureCommand),
    Mutation,
    Lookup,
}

#[derive(Debug)]
struct ProficiencyExchange {
    stage: Stage,
    character: Option<Character>,
    outstanding: Option<Outstanding>,
    stamp: SubmissionStamp,
    command: FeatureCommand,
    prepared: Option<Box<WeaponProficiencyPanel>>,
    weapon: u32,
    revoked_probe: bool,
    leaving_scope: bool,
}

pub(in crate::play) fn register(
    mailbox: &mut Mailbox,
    commands: Option<&UnboundedSender<PlayCommand>>,
    command: FeatureCommand,
    prepared: WeaponProficiencyPanel,
    stamp: SubmissionStamp,
) -> bool {
    let mutation = is_mutation(&command);
    if mutation && stamp != submission_stamp() {
        mailbox.weapon_proficiency.feedback = Some(oteryn_client_ui::tr!(
            "The server refused the proficiency action"
        ));
        return false;
    }
    let character = character(mailbox);
    if mutation && let Some(character) = &character {
        let mut retained = pending();
        if let Some(outstanding) = retained.keys.get_mut(character) {
            outstanding.guidance = Some(stamp);
            mailbox.weapon_proficiency.recovery_guidance = Some(oteryn_client_ui::tr!(
                "A previous proficiency action is still unresolved. Log out and reconnect to check its outcome."
            ));
            mailbox.weapon_proficiency.clear_confirmation = None;
            mailbox.weapon_proficiency.result = None;
            return false;
        }
    }
    let weapon = if mutation {
        command
            .payload
            .get(..4)
            .and_then(|bytes| bytes.try_into().ok())
            .map_or(prepared.weapon, u32::from_be_bytes)
    } else {
        prepared.weapon
    };
    let (stage, wire) =
        if mutation && mailbox.connection.proficiency_receipts_selected && character.is_some() {
            (
                Stage::Probe(command.clone()),
                FeatureCommand {
                    capability: STATE_CAPABILITY,
                    kind: STATE,
                    payload: weapon.to_be_bytes().to_vec(),
                },
            )
        } else {
            (
                if mutation {
                    Stage::Mutation
                } else {
                    Stage::Read
                },
                command.clone(),
            )
        };
    let projection = ProficiencyExchange {
        stage,
        character,
        outstanding: None,
        stamp,
        command,
        prepared: Some(Box::new(prepared)),
        weapon,
        revoked_probe: false,
        leaving_scope: false,
    };
    let kind = if matches!(projection.stage, Stage::Probe(_)) {
        ExchangeKind::ActionContinuation
    } else if mutation {
        ExchangeKind::Mutation
    } else {
        ExchangeKind::Read
    };
    let request = projection.request(kind, wire);
    if let Some(commands) = commands {
        mailbox.register_fifo_exchange(commands, request).is_some()
    } else {
        mailbox.register_exchange_locked(true, request).is_some()
    }
}

impl Outbox {
    pub(in crate::play) fn register_raw_proficiency(
        &self,
        command: FeatureCommand,
        stamp: SubmissionStamp,
    ) {
        let mut mailbox = lock(&self.0);
        let prepared = mailbox.weapon_proficiency.clone();
        register(&mut mailbox, None, command, prepared, stamp);
    }
}

impl ProficiencyExchange {
    fn request(self, kind: ExchangeKind, command: FeatureCommand) -> ExchangeRequest {
        ExchangeRequest {
            kind,
            command,
            stamp: (!matches!(self.stage, Stage::Read)).then_some(self.stamp),
            recovery: matches!(self.stage, Stage::Mutation)
                .then_some(self.outstanding)
                .flatten()
                .map(lookup_command),
            projection: Box::new(self),
        }
    }

    fn promote(
        &self,
        mailbox: &Mailbox,
        reply: &GatedCommandResult,
        mutation: &FeatureCommand,
    ) -> Option<ExchangeRequest> {
        if self.revoked_probe
            || self.character != character(mailbox)
            || !mailbox.connection.proficiency_receipts_selected
        {
            return None;
        }
        let actor = if accepted(reply) {
            let (definition, actor) = reply.proficiency_state_placement()?;
            (definition == self.weapon).then_some(actor)?
        } else if mutation.kind == COMMAND_TYPE_PROFICIENCY_SELECT_PERK
            && reply.status == CommandStatus::Rejected
        {
            mailbox.own_actor_identity?
        } else {
            return None;
        };
        let key =
            reply.next_proficiency_receipt_key(actor, mailbox.scope_session?, mutation.kind)?;
        let next = Self {
            stage: Stage::Mutation,
            character: self.character.clone(),
            outstanding: Some(Outstanding {
                key,
                kind: mutation.kind,
                weapon: self.weapon,
                attempts: 0,
                guidance: None,
            }),
            stamp: self.stamp,
            command: mutation.clone(),
            prepared: None,
            weapon: self.weapon,
            revoked_probe: false,
            leaving_scope: false,
        };
        Some(next.request(ExchangeKind::Mutation, mutation.clone()))
    }

    fn settle_mutation(&self, mailbox: &mut Mailbox, reply: &GatedCommandResult, current: bool) {
        let mut historical = WeaponProficiencyPanel {
            command_kind: self.command.kind,
            ..Default::default()
        };
        let decoded = apply_result(&mut historical, reply);
        if let Some(outcome) = &historical.result {
            mailbox.connection.notices.confirm(ExchangeSlot::Proficiency, outcome);
        }
        if current {
            mailbox.apply_weapon_proficiency_result(reply);
        }
        if let (Some(character), Some(outstanding)) = (&self.character, self.outstanding)
            && (!accepted(reply) || decoded)
        {
            let mut retained = pending();
            if self.stamp.0 == device_generation(&retained)
                && let Entry::Occupied(entry) = retained.keys.entry(character.clone())
                && entry.get().key == outstanding.key
            {
                entry.remove();
                if (self.leaving_scope || !current)
                    && let Some(outcome) = historical.result
                {
                    retained.record_recovery(character, outstanding, Some(&reply.payload), outcome);
                }
            }
        }
    }
}

impl ExchangeProjection for ProficiencyExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Proficiency)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        let panel = &mut mailbox.weapon_proficiency;
        if panel.pending {
            return false;
        }
        if let (Stage::Mutation, Some(character), Some(outstanding)) =
            (&self.stage, &self.character, self.outstanding)
        {
            let mut retained = pending();
            if self.stamp.0 != device_generation(&retained) {
                panel.feedback = Some(oteryn_client_ui::tr!(
                    "The server refused the proficiency action"
                ));
                return false;
            }
            let Entry::Vacant(slot) = retained.keys.entry(character.clone()) else {
                return false;
            };
            slot.insert(outstanding);
        }
        if let Some(prepared) = self.prepared.take() {
            *panel = *prepared;
        }
        panel.pending = true;
        panel.command_kind = self.command.kind;
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        use oteryn_client_runtime::weapon_proficiency::{
            COMMAND_TYPE_PROFICIENCY_BROWSE, COMMAND_TYPE_PROFICIENCY_CATALOGUE,
        };

        let panel = &mailbox.weapon_proficiency;
        // Catalogue and progress pages belong to their reserved cursor. A HUD
        // selection may change while either page is on the wire.
        let selection_independent = matches!(
            self.command.kind,
            COMMAND_TYPE_PROFICIENCY_BROWSE | COMMAND_TYPE_PROFICIENCY_CATALOGUE
        );
        panel.pending
            && (matches!(self.stage, Stage::Lookup) || panel.command_kind == self.command.kind)
            && self.character == character(mailbox)
            && (matches!(
                self.stage,
                Stage::Lookup | Stage::Mutation | Stage::Probe(_)
            ) || selection_independent
                || panel.weapon == self.weapon)
    }

    fn fatal_decode_failed(&mut self, mailbox: &mut Mailbox) {
        if let (Stage::Lookup, Some(character), Some(outstanding)) =
            (&self.stage, &self.character, self.outstanding)
        {
            note_inconclusive_lookup(mailbox, character, outstanding, self.stamp.0);
        }
    }

    fn retry_after_refusal(&self, _: &Mailbox, sent: bool) -> bool {
        !matches!(self.stage, Stage::Lookup) || !sent
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {
        self.revoked_probe = matches!(self.stage, Stage::Probe(_));
    }

    fn start_recovery(&mut self) {
        self.stage = Stage::Lookup;
        if let Some(outstanding) = self.outstanding {
            self.command = lookup_command(outstanding);
        }
    }

    fn transfer_lookup(&self, sent: bool) -> bool {
        !matches!(self.stage, Stage::Lookup) || !sent
    }

    fn settling_retired_reply(&mut self, leaving_scope: bool) {
        self.leaving_scope = leaving_scope;
    }

    fn carry_reservation(
        &mut self,
        source: &mut Mailbox,
        destination: &mut Mailbox,
        _: ExchangeId,
    ) {
        destination.weapon_proficiency = std::mem::take(&mut source.weapon_proficiency);
        destination.weapon_proficiency.command_kind = self.command.kind;
    }

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        let ExchangeReply::Feature(mut reply) = reply else {
            return ExchangeReduction::Applied;
        };
        match &self.stage {
            Stage::Read => {
                if mailbox.connection.proficiency_receipts_selected
                    && self.command.capability == STATE_CAPABILITY
                    && self.command.kind == STATE
                    && accepted(&reply)
                {
                    if reply
                        .proficiency_state_placement()
                        .is_some_and(|(weapon, _)| weapon == self.weapon)
                    {
                        reply.payload.truncate(reply.payload.len() - 16);
                    } else {
                        reply.payload.clear();
                    }
                }
                mailbox.apply_weapon_proficiency_result(&reply);
            }
            Stage::Probe(mutation) => {
                if let Some(next) = self.promote(mailbox, &reply, mutation) {
                    return ExchangeReduction::Continue(next.into());
                }
                let panel = &mut mailbox.weapon_proficiency;
                panel.clear_confirmation = None;
                panel.feedback = Some(oteryn_client_ui::tr!(
                    "The server refused the proficiency action"
                ));
                panel.result = None;
            }
            Stage::Mutation => self.settle_mutation(mailbox, &reply, current),
            Stage::Lookup => {
                if let (Some(character), Some(outstanding)) = (&self.character, self.outstanding) {
                    settle_lookup(mailbox, character, outstanding, self.stamp.0, &reply);
                }
            }
        }
        ExchangeReduction::Applied
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        _: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    ) {
        if matches!(
            outcome,
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)
        ) {
            return;
        }
        let panel = &mut mailbox.weapon_proficiency;
        panel.pending = false;
        if let ExchangeOutcome::Released(reason) = outcome {
            if !sent
                && matches!(self.stage, Stage::Mutation)
                && let (Some(character), Some(outstanding)) = (&self.character, self.outstanding)
            {
                clear_outstanding(character, outstanding);
            }
            if !matches!(self.stage, Stage::Read | Stage::Lookup) {
                panel.clear_confirmation = None;
            }
            if matches!(reason, Release::QueueClosed) {
                panel.feedback = Some(oteryn_client_ui::tr!("The session has ended"));
            } else if reason == Release::Unavailable && matches!(self.stage, Stage::Lookup) {
                if let (Some(character), Some(outstanding)) = (&self.character, self.outstanding) {
                    clear_outstanding(character, outstanding);
                }
            } else if reason == Release::Uncertain && matches!(self.stage, Stage::Mutation) {
                panel.invalidate_observation();
                panel.mutation_uncertain = true;
            }
        }
    }
}

fn lookup_command(outstanding: Outstanding) -> FeatureCommand {
    FeatureCommand {
        capability: GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY,
        kind: GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_COMMAND,
        payload: outstanding.key.to_vec(),
    }
}

pub(in crate::play) struct RecoveryAdmission {
    character: Option<Character>,
    original: Option<[u8; 41]>,
    attempted: bool,
}

impl RecoveryAdmission {
    pub(in crate::play) fn new(outbox: &Outbox) -> Self {
        let character = character(&lock(&outbox.0));
        let original = character.as_ref().and_then(|character| {
            pending()
                .keys
                .get(character)
                .map(|outstanding| outstanding.key)
        });
        Self {
            character,
            original,
            attempted: false,
        }
    }

    pub(in crate::play) fn register(&mut self, outbox: &Outbox) -> Option<ExchangeId> {
        let character = self.character.as_ref()?;
        let mut mailbox = lock(&outbox.0);
        let mut retained = pending();
        let outstanding = retained.keys.get(character).copied()?;
        if mailbox.owns_exchange_slot(ExchangeSlot::Proficiency)
            || self.attempted
            || self.original != Some(outstanding.key)
        {
            return None;
        }
        if !mailbox.connection.proficiency_receipts_selected {
            retained.keys.remove(character);
            return None;
        }
        let stamp = SubmissionStamp(device_generation(&retained));
        drop(retained);
        let wire = lookup_command(outstanding);
        let request = ProficiencyExchange {
            stage: Stage::Lookup,
            character: Some(character.clone()),
            outstanding: Some(outstanding),
            stamp,
            command: wire.clone(),
            prepared: None,
            weapon: outstanding.weapon,
            revoked_probe: false,
            leaving_scope: false,
        }
        .request(ExchangeKind::ReceiptLookup, wire);
        let id = mailbox.register_exchange_locked(true, request)?;
        self.attempted = true;
        Some(id)
    }
}

fn settle_lookup(
    mailbox: &mut Mailbox,
    character: &Character,
    outstanding: Outstanding,
    generation: u64,
    reply: &GatedCommandResult,
) {
    if !complete(mailbox, character, outstanding, generation, reply) {
        note_inconclusive_lookup(mailbox, character, outstanding, generation);
    }
}

fn note_inconclusive_lookup(
    mailbox: &mut Mailbox,
    character: &Character,
    outstanding: Outstanding,
    generation: u64,
) {
    let mut retained = pending();
    if generation == device_generation(&retained)
        && let Entry::Occupied(mut entry) = retained.keys.entry(character.clone())
        && entry.get().key == outstanding.key
    {
        entry.get_mut().attempts += 1;
        if entry.get().attempts == MAX_NON_DEFINITIVE_REPLIES {
            entry.remove();
            retained.record_recovery(character, outstanding, None, unknown_outcome());
            finish_recovery(mailbox, outstanding, true);
        }
    }
}
