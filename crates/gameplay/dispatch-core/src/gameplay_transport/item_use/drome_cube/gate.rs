//! Core part of `gameplay_transport::item_use::drome_cube::gate`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::*;

#[derive(Debug, Clone)]
pub struct PendingCubeUse {
    pub request: ItemUseRequest,
    pub concoction_wire: Option<Vec<u8>>,
    pub recovered_concoction: bool,
}

impl PendingCubeUse {
    pub fn binding(&self) -> Option<[u8; 32]> {
        match self.request.kind {
            ItemUseKind::DromeCube { wire_binding } => Some(wire_binding),
            _ => None,
        }
    }

    fn touched(&self) -> Option<Vec<[u8; 16]>> {
        let source = self.request.source_item_instance_id;
        match (&self.request.flask, self.request.kind) {
            (ItemUseFlaskPlan::None, ItemUseKind::Concoction) => Some(vec![source]),
            (
                ItemUseFlaskPlan::Stack {
                    item_instance_id, ..
                }
                | ItemUseFlaskPlan::New {
                    item_instance_id, ..
                },
                ItemUseKind::DromeCube { .. },
            ) if *item_instance_id != source => Some(vec![source, *item_instance_id]),
            _ => None,
        }
    }
}

impl super::super::ItemUseGate {
    pub fn prepare_cube(
        &mut self,
        request: ItemUseRequest,
        now_ms: u64,
    ) -> Result<(), UseDisposition> {
        self.prepare_drome(request, None, now_ms)
    }

    pub fn prepare_concoction(
        &mut self,
        request: ItemUseRequest,
        wire: Vec<u8>,
        now_ms: u64,
    ) -> Result<(), UseDisposition> {
        self.prepare_drome(request, Some(wire), now_ms)
    }

    fn prepare_drome(
        &mut self,
        request: ItemUseRequest,
        concoction_wire: Option<Vec<u8>>,
        now_ms: u64,
    ) -> Result<(), UseDisposition> {
        if self.cube_pending.is_some() {
            return Err(UseDisposition::Exhausted);
        }
        let pending = PendingCubeUse {
            request,
            concoction_wire,
            recovered_concoction: false,
        };
        let touched = pending.touched().ok_or(UseDisposition::Rejected)?;
        if pending.binding().is_none() && pending.concoction_wire.is_none() {
            return Err(UseDisposition::Rejected);
        }
        if touched.iter().any(|item| self.unspendable.contains(item)) {
            return Err(UseDisposition::StaleState);
        }
        // No Cube cooldown; concoction cooldowns are durable. Reserve before the await,
        // so cancellation cannot lose the exact plan or its source-only burn binding.
        self.start_drink(now_ms)?;
        self.unspendable.extend_from_slice(&touched);
        self.cube_pending = Some(Box::new(pending));
        Ok(())
    }

    pub fn recover_kooldown_aid(&mut self, command: u64, wire: &[u8]) {
        if let Some(pending) = self.cube_pending.as_mut()
            && pending.request.command_id == command
            && pending.request.kind == ItemUseKind::Concoction
            && pending.concoction_wire.as_deref() == Some(wire)
        {
            pending.recovered_concoction = true;
        }
    }

    pub fn mark_cube_unknown(&mut self, command: u64) {
        if self
            .cube_pending
            .as_ref()
            .is_some_and(|pending| pending.request.command_id == command)
            && self.last.is_none_or(|(last, _)| last <= command)
        {
            self.last = Some((command, UseDisposition::Rejected));
        }
    }

    pub fn finish_cube(&mut self, command: u64, result: UseDisposition) -> bool {
        let Some(pending) = self.cube_pending.as_ref() else {
            return false;
        };
        if pending.request.command_id != command {
            return false;
        }
        let Some(touched) = pending.touched() else {
            return false;
        };
        self.unspendable.retain(|item| !touched.contains(item));
        self.cube_pending = None;
        // An old receipt may settle its own reservation, never a later command's result.
        if self.last.is_none_or(|(last, _)| last <= command) {
            self.in_flight_since_ms = None;
            self.last = Some((command, result));
        }
        true
    }
}
