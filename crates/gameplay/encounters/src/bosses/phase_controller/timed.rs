//! Encounter-local rule state. Callers supply monotonic milliseconds and exact admitted actors.
use oteryn_gameplay_entities::ExactActorRef;

#[derive(Debug)]
pub struct TileWindow {
    ready_at: Vec<u64>,
    presses: usize,
    required: usize,
    cooldown_ms: u64,
    window_ms: u64,
    open_until: u64,
}

impl TileWindow {
    pub fn new(tiles: usize, required: usize, cooldown_ms: u64, window_ms: u64) -> Self {
        Self {
            ready_at: vec![0; tiles],
            presses: 0,
            required,
            cooldown_ms,
            window_ms,
            open_until: 0,
        }
    }

    pub fn close(&mut self) {
        self.presses = 0;
        self.open_until = 0;
    }

    /// Each selector has its own cooldown. Presses during an open window cannot extend it.
    pub fn press(&mut self, tile: usize, now_ms: u64) -> Option<u64> {
        if now_ms < self.open_until {
            return None;
        }
        let ready = self.ready_at.get_mut(tile)?;
        if now_ms < *ready {
            return None;
        }
        *ready = now_ms.saturating_add(self.cooldown_ms);
        self.presses += 1;
        if self.presses < self.required {
            return None;
        }
        self.presses = 0;
        self.open_until = now_ms.saturating_add(self.window_ms);
        Some(self.open_until)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurseStage {
    First,
    Second,
    Eject,
}

#[derive(Debug)]
pub struct TransferableCurse {
    holder: Option<(ExactActorRef, u64)>,
    visited: Vec<ExactActorRef>,
    first_ms: u64,
    second_ms: u64,
}

impl TransferableCurse {
    pub fn new(first_ms: u64, second_ms: u64) -> Self {
        Self {
            holder: None,
            visited: Vec::new(),
            first_ms,
            second_ms,
        }
    }

    pub fn start(&mut self, actor: ExactActorRef, now_ms: u64) -> bool {
        if self.holder.is_some() {
            return false;
        }
        self.visited.clear();
        self.assign(actor, now_ms);
        true
    }

    fn assign(&mut self, actor: ExactActorRef, now_ms: u64) {
        self.holder = Some((actor, now_ms));
        self.visited.push(actor);
    }

    pub fn status(&self, now_ms: u64) -> Option<(ExactActorRef, CurseStage)> {
        let (holder, started) = self.holder?;
        let elapsed = now_ms.saturating_sub(started);
        let stage = if elapsed < self.first_ms {
            CurseStage::First
        } else if elapsed < self.first_ms.saturating_add(self.second_ms) {
            CurseStage::Second
        } else {
            CurseStage::Eject
        };
        Some((holder, stage))
    }

    pub fn transfer(&mut self, from: ExactActorRef, to: ExactActorRef, now_ms: u64) -> bool {
        if self.visited.contains(&to)
            || !self
                .status(now_ms)
                .is_some_and(|(holder, stage)| holder == from && stage != CurseStage::Eject)
        {
            return false;
        }
        self.assign(to, now_ms);
        true
    }

    pub fn clear(&mut self) {
        self.holder = None;
        self.visited.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q115_timed_tiles_cool_independently_and_cannot_extend_open_window() {
        let mut window = TileWindow::new(3, 3, 10, 60);
        assert_eq!(window.press(0, 0), None);
        assert_eq!(window.press(0, 1), None);
        assert_eq!(window.press(1, 1), None);
        assert_eq!(window.press(2, 1), Some(61));
        assert_eq!(window.press(0, 60), None);
        assert_eq!(window.press(0, 61), None);
        assert_eq!(window.press(1, 61), None);
        assert_eq!(window.press(2, 61), Some(121));
    }
}
//! Owner-clock rules for repeatable shield phases and simultaneous objectives.
use oteryn_gameplay_entities::{CarrierError, ChannelRuntimeV1, ExactActorRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    opens_ms: u64,
    closes_ms: u64,
}

impl Window {
    pub fn new(now_ms: u64, duration_ms: u32) -> Result<Self, CarrierError> {
        if duration_ms == 0 {
            return Err(CarrierError::PlanConflict);
        }
        Ok(Self {
            opens_ms: now_ms,
            closes_ms: now_ms
                .checked_add(u64::from(duration_ms))
                .ok_or(CarrierError::CapacityArithmeticOverflow)?,
        })
    }

    pub fn contains(self, now_ms: u64) -> bool {
        (self.opens_ms..self.closes_ms).contains(&now_ms)
    }

    pub fn elapsed(self, now_ms: u64) -> bool {
        now_ms >= self.closes_ms
    }
}

/// Mirror the rule's state to the shared native HP owner. Damage authorization
/// checks the original deadline even when no encounter tick has run yet.
pub fn publish_window(
    runtime: &mut ChannelRuntimeV1,
    boss: ExactActorRef,
    window: Option<Window>,
) -> Result<(), CarrierError> {
    runtime.set_encounter_vulnerability(
        boss,
        window.map_or(0..0, |window| window.opens_ms..window.closes_ms),
    )
}

/// A full set of charge quotas either opens a window immediately or powers a
/// bounded set of distinct stations. Each station opens exactly one window.
#[derive(Debug)]
pub struct ChargeCycle<const N: usize> {
    quotas: [u16; N],
    charges: [u16; N],
    stations: u8,
    used: u64,
    duration_ms: u32,
    open: Option<Window>,
}

impl<const N: usize> ChargeCycle<N> {
    pub fn new(quotas: [u16; N], stations: u8, duration_ms: u32) -> Result<Self, CarrierError> {
        if N == 0 || N > 64 || quotas.contains(&0) || stations > 64 || duration_ms == 0 {
            return Err(CarrierError::PlanConflict);
        }
        Ok(Self {
            quotas,
            charges: [0; N],
            stations,
            used: 0,
            duration_ms,
            open: None,
        })
    }

    fn ready(&self) -> bool {
        self.charges == self.quotas
    }

    pub fn window(&self) -> Option<Window> {
        self.open
    }

    pub fn advance(&mut self, now_ms: u64) {
        if self.open.is_some_and(|window| window.elapsed(now_ms)) {
            self.open = None;
            if self.stations == 0 || self.used.count_ones() == u32::from(self.stations) {
                self.charges = [0; N];
                self.used = 0;
            }
        }
    }

    /// Credit a server-observed event. Temporary resources use their original
    /// creation window so later pickup or movement cannot refresh them.
    pub fn charge(
        &mut self,
        now_ms: u64,
        bucket: usize,
        amount: u16,
        validity: Option<Window>,
    ) -> Result<bool, CarrierError> {
        self.advance(now_ms);
        if bucket >= N
            || amount == 0
            || validity.is_some_and(|window| !window.contains(now_ms))
            || self.open.is_some()
            || self.charges[bucket] == self.quotas[bucket]
        {
            return Ok(false);
        }
        let next = self.charges[bucket]
            .saturating_add(amount)
            .min(self.quotas[bucket]);
        if self.stations == 0
            && next == self.quotas[bucket]
            && self
                .charges
                .iter()
                .zip(self.quotas)
                .enumerate()
                .all(|(i, (charge, quota))| i == bucket || *charge == quota)
        {
            self.open = Some(Window::new(now_ms, self.duration_ms)?);
        }
        self.charges[bucket] = next;
        Ok(true)
    }

    pub fn activate(&mut self, now_ms: u64, station: u8) -> Result<bool, CarrierError> {
        self.advance(now_ms);
        if station >= self.stations || self.open.is_some() || !self.ready() {
            return Ok(false);
        }
        let bit = 1_u64 << station;
        if self.used & bit != 0 {
            return Ok(false);
        }
        self.open = Some(Window::new(now_ms, self.duration_ms)?);
        self.used |= bit;
        Ok(true)
    }
}

/// Ordered objectives use the same automatic shield cycle. Incorrect
/// objectives consume no credit and the next cycle starts at the first role.
#[derive(Debug)]
pub struct OrderedCycle<Role, const N: usize> {
    order: [Role; N],
    next: usize,
    cycle: ChargeCycle<1>,
}

impl<Role: PartialEq, const N: usize> OrderedCycle<Role, N> {
    pub fn new(order: [Role; N], duration_ms: u32) -> Result<Self, CarrierError> {
        let count = u16::try_from(N).map_err(|_| CarrierError::PlanConflict)?;
        Ok(Self {
            order,
            next: 0,
            cycle: ChargeCycle::new([count], 0, duration_ms)?,
        })
    }

    pub fn advance(&mut self, now_ms: u64) {
        let was_open = self.cycle.window().is_some();
        self.cycle.advance(now_ms);
        if was_open && self.cycle.window().is_none() {
            self.next = 0;
        }
    }

    pub fn record(&mut self, now_ms: u64, role: &Role) -> Result<bool, CarrierError> {
        self.advance(now_ms);
        if self.order.get(self.next) != Some(role) || !self.cycle.charge(now_ms, 0, 1, None)? {
            return Ok(false);
        }
        self.next += 1;
        Ok(true)
    }

    pub fn window(&self) -> Option<Window> {
        self.cycle.window()
    }
}

/// A live observation of each exact role on its designated cell. Losing a
/// position clears the observation but preserves the original recovery time.
#[derive(Debug)]
pub struct Simultaneous<const N: usize> {
    roles: [Option<(Window, bool)>; N],
}

impl<const N: usize> Default for Simultaneous<N> {
    fn default() -> Self {
        Self { roles: [None; N] }
    }
}

impl<const N: usize> Simultaneous<N> {
    pub fn observe(&mut self, role: usize, recovery: Option<Window>, on_cell: bool) -> bool {
        let Some(slot) = self.roles.get_mut(role) else {
            return false;
        };
        *slot = recovery.map(|window| (window, on_cell));
        true
    }

    pub fn satisfied(&self, now_ms: u64) -> bool {
        N != 0
            && self.roles.iter().all(|role| {
                role.is_some_and(|(recovery, on_cell)| on_cell && recovery.contains(now_ms))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bosses::summer_2026;

    #[test]
    fn timed_crystals_expire_and_filled_cannons_open_one_window() -> Result<(), CarrierError> {
        let mut cycle = summer_2026::mimar_cannons()?;
        let crystal = summer_2026::mimar_crystal(1)?;
        assert!(!cycle.charge(30_001, 0, 10, Some(crystal))?);
        for _ in 0..10 {
            assert!(cycle.charge(10, 0, summer_2026::CANNON_CHARGE_PER_CRYSTAL, Some(crystal))?);
        }
        assert!(cycle.window().is_none());
        assert!(!cycle.charge(10, 0, 10, Some(crystal))?);
        for _ in 0..10 {
            assert!(cycle.charge(20, 1, summer_2026::CANNON_CHARGE_PER_CRYSTAL, Some(crystal))?);
        }
        assert!(cycle.window().is_some_and(|window| window.contains(45_019)));
        cycle.advance(45_020);
        assert!(cycle.window().is_none());
        assert!(cycle.charge(45_020, 0, 10, None)?);
        Ok(())
    }

    #[test]
    fn timed_vocation_charges_power_three_distinct_windows() -> Result<(), CarrierError> {
        let mut cycle = summer_2026::maior_plates()?;
        use oteryn_gameplay_content::content::spell_data::Vocation;
        for _ in 0..20 {
            assert!(summer_2026::credit_maior_guardian(
                &mut cycle,
                1,
                Vocation::ExaltedMonk
            )?);
        }
        for _ in 0..29 {
            assert!(summer_2026::credit_maior_guardian(
                &mut cycle,
                1,
                Vocation::ElderDruid
            )?);
        }
        assert!(!summer_2026::credit_maior_guardian(
            &mut cycle,
            1,
            Vocation::None
        )?);
        assert!(!cycle.activate(1, 0)?);
        assert!(summer_2026::credit_maior_guardian(
            &mut cycle,
            1,
            Vocation::RoyalPaladin
        )?);
        assert!(cycle.activate(1, 2)?);
        assert!(!cycle.activate(2, 1)?);
        assert!(!cycle.activate(20_001, 2)?);
        assert!(cycle.activate(20_001, 1)?);
        assert!(cycle.activate(40_001, 0)?);
        assert!(!cycle.activate(60_001, 0)?);
        assert!(!cycle.activate(60_001, 1)?);
        assert!(cycle.charge(60_001, 0, 1, None)?);
        Ok(())
    }

    #[test]
    fn timed_petrification_requires_all_eight_live_overlaps() -> Result<(), CarrierError> {
        let mut group = summer_2026::fanatic_formation();
        let first = Window::new(1, 100)?;
        for role in 0..7 {
            assert!(group.observe(role, Some(first), true));
        }
        let final_role = Window::new(100, 100)?;
        assert!(group.observe(7, Some(final_role), false));
        assert!(!group.satisfied(100));
        assert!(group.observe(7, Some(final_role), true));
        assert!(group.satisfied(100));
        assert!(!group.satisfied(101));
        Ok(())
    }

    #[test]
    fn timed_phosphorus_windows_and_hazard_effects() -> Result<(), CarrierError> {
        let mut rivals = summer_2026::phosphorus_rivals()?;
        use summer_2026::Rival;
        assert!(!rivals.record(42, &Rival::Paladin)?);
        for role in [Rival::Knight, Rival::Paladin, Rival::Sorcerer, Rival::Druid] {
            assert!(rivals.record(42, &role)?);
            assert!(rivals.window().is_none());
        }
        assert!(rivals.record(42, &Rival::Monk)?);
        assert!(!rivals.record(43, &Rival::Knight)?);
        assert!(
            rivals
                .window()
                .is_some_and(|window| window.contains(40_041))
        );
        assert!(rivals.record(40_042, &Rival::Knight)?);
        assert!(rivals.window().is_none());

        let energy = summer_2026::phosphorus_disruptive_energy(85)?;
        assert!(!energy.elapsed(4_084));
        assert!(energy.elapsed(4_085));
        assert_eq!(summer_2026::phosphorus_rift_damage(101), 40);
        assert_eq!(
            summer_2026::phosphorus_rift_damage(u64::MAX),
            u64::MAX / 5 * 2
        );
        Ok(())
    }
}
