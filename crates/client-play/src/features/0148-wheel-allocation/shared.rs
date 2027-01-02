//! Snapshot-bound shared desktop controls over the retained Wheel owner.
use super::wheel_presentation;
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::wheel_allocation::{WheelPanel, diagram};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WheelControl {
    Close,
    #[allow(
        dead_code,
        reason = "No window names another character by its id; the served command is tested"
    )]
    InspectCharacter(String),
    GiftStatus,
    PresetVessel(u8),
    Refresh,
    Reset,
    Retry,
    Save,
}

/// Whether the draft may change. A running preview of the server does not stop the player: its
/// answer for older points is followed by a new preview.
pub fn editable(panel: &WheelPanel) -> bool {
    panel.ready()
        && panel.diagram.selected
        && panel.gems.pending.is_none()
        && panel.gems.review.is_none()
        && diagram::metadata(panel).is_some_and(|reply| reply.eligible && reply.nodes.len() == 36)
}

/// How the player changes the points of one slice. An amount stops at the slice's limit and at
/// the points that are left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Add(u16),
    Remove(u16),
    Fill,
    Empty,
}

/// Preserve graph connectivity while allowing reductions in level-locked rings.
pub(super) fn adjust(panel: &mut WheelPanel, index: usize, change: Change) -> bool {
    let remove = matches!(change, Change::Remove(_) | Change::Empty);
    if !editable(panel) || index >= 36 {
        return false;
    }
    let Some(reply) = diagram::metadata(panel) else {
        return false;
    };
    if remove && !reply.removal_permitted {
        return false;
    }
    let mut points = panel.points;
    let spent: u32 = points.iter().copied().map(u32::from).sum();
    let remaining = u16::try_from(reply.available.saturating_sub(spent)).unwrap_or(u16::MAX);
    let next = match change {
        Change::Empty => 0,
        Change::Remove(amount) => points[index].saturating_sub(amount),
        Change::Fill | Change::Add(_) => {
            let amount = match change {
                Change::Add(amount) => amount.min(remaining),
                _ => remaining,
            };
            points[index]
                .saturating_add(amount)
                .min(reply.nodes[index].capacity)
        }
    };
    if next == points[index] {
        return false;
    }
    points[index] = next;
    if !remove && points.iter().map(|n| u32::from(*n)).sum::<u32>() > reply.available {
        return false;
    }
    let open = diagram::open(reply, &points);
    if reply.nodes.iter().enumerate().any(|(i, node)| {
        points[i] > 0 && (!open[i] || (!remove && reply.unlock_points < node.minimum_points))
    }) {
        return false;
    }
    let nonce = reply.request.nonce;
    diagram::slot(panel, nonce, index) && diagram::points(panel, next)
}

impl PlayLink {
    pub fn wheel_poll_preview(&self) {
        let mut m = lock(&self.mailbox);
        if m.shared_frontend
            && m.wheel.open
            && !m.wheel_shutdown
            && !m.world_input_blocked()
            && !m.server_modal.is_active()
            && !self.commands.is_closed()
        {
            if let Some(command) = super::due_gift_status(&mut m.wheel, std::time::Instant::now()) {
                send_presentation(&mut m.wheel, &self.commands, Some(command));
            } else if diagram::needs_query(&m.wheel) {
                wheel_presentation::query(&mut m, &self.commands);
            }
        }
    }

    pub fn wheel_preset_bound(
        &self,
        expected: &WheelPanel,
        action: usize,
        fields: [String; 2],
    ) -> bool {
        let mut m = lock(&self.mailbox);
        if !m.shared_frontend
            || m.wheel_shutdown
            || self.commands.is_closed()
            || !m.wheel.open
            || m.wheel != *expected
            || m.world_input_blocked()
            || m.server_modal.is_active()
            || !editable(&m.wheel)
        {
            return false;
        }
        let selected = m.wheel.preset_fields[0].clone();
        m.wheel.preset_fields = fields;
        super::super::view::presets::submit_named(&self.mailbox, m, action, selected, None);
        true
    }

    pub fn wheel_control_bound(&self, expected: &WheelPanel, action: WheelControl) -> bool {
        let mut m = lock(&self.mailbox);
        if !m.shared_frontend
            || m.wheel_shutdown
            || self.commands.is_closed()
            || !m.wheel.open
            || m.wheel != *expected
        {
            return false;
        }
        if action == WheelControl::Close {
            // OTClient's Cancel: the unsaved points and vessels are gone.
            if let Some(points) = m.wheel.confirmed_wheel.as_ref().map(|wheel| wheel.points) {
                m.wheel.points = points;
            }
            if let Some(vessels) = m.wheel.confirmed_vessels() {
                m.wheel.vessels = vessels;
            }
            m.wheel.diagram.reset_requested = false;
            m.wheel.open = false;
            m.wheel.presets_open = false;
            // The Atelier closes with the Wheel and could no longer end or expire its review.
            m.wheel.gems.review = None;
            return true;
        }
        if m.world_input_blocked() || m.server_modal.is_active() {
            return false;
        }
        match action {
            WheelControl::InspectCharacter(id) => {
                let Some(id) = oteryn_platform_client::native_login::parse_uuid_v7(id.trim())
                else {
                    m.wheel.feedback = Some("Enter a valid character ID.");
                    return false;
                };
                let command =
                    oteryn_client_ui::wheel_allocation::inspect_character(&mut m.wheel, id);
                return send_presentation(&mut m.wheel, &self.commands, command);
            }
            WheelControl::GiftStatus => {
                let command = oteryn_client_ui::wheel_allocation::gift_status_query(&mut m.wheel);
                return send_presentation(&mut m.wheel, &self.commands, command);
            }
            WheelControl::PresetVessel(slot) => {
                if !editable(&m.wheel) {
                    return false;
                }
                let Some(wanted) = m.wheel.preset_vessel_change(slot) else {
                    return false;
                };
                m.wheel.vessel_slot = slot;
                m.wheel.select_gem(wanted);
                let intent = if wanted.is_some() {
                    oteryn_client_ui::wheel_allocation::Intent::ReplaceVessel
                } else {
                    oteryn_client_ui::wheel_allocation::Intent::ClearVessel
                };
                super::enqueue(&mut m, &self.commands, intent);
            }
            WheelControl::Save => wheel_presentation::activate(
                &mut m,
                &self.commands,
                wheel_presentation::Action::Apply,
            ),
            WheelControl::Reset => {
                if !editable(&m.wheel)
                    || diagram::metadata(&m.wheel).is_none_or(|r| !r.removal_permitted)
                {
                    return false;
                }
                return diagram::reset_draft(&mut m.wheel);
            }
            WheelControl::Refresh => wheel_presentation::activate(
                &mut m,
                &self.commands,
                wheel_presentation::Action::Refresh,
            ),
            WheelControl::Retry => wheel_presentation::activate(
                &mut m,
                &self.commands,
                wheel_presentation::Action::Retry,
            ),
            WheelControl::Close => return false,
        }
        true
    }
}

fn send_presentation(
    panel: &mut WheelPanel,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    command: Option<oteryn_client_ui::wheel_allocation::WheelCommand>,
) -> bool {
    let Some(command) = command else { return false };
    if commands
        .send(crate::combat_input::PlayCommand::Wheel(command))
        .is_err()
    {
        panel.pending = None;
        panel.feedback = Some(tr!("The session has ended"));
        return false;
    }
    true
}

impl PlayLink {
    pub fn resolve_reshape_bound(&self, expected: &WheelPanel, take: bool) -> bool {
        let mut m = lock(&self.mailbox);
        if m.world_input_blocked() || m.wheel_shutdown || !m.wheel.open || &m.wheel != expected {
            return false;
        }
        let command = oteryn_client_ui::wheel_allocation::request(
            &mut m.wheel,
            oteryn_client_ui::wheel_allocation::Intent::ResolveReshape(take),
            [0; 16],
        );
        send_presentation(&mut m.wheel, &self.commands, command)
    }

    pub fn gem_control_bound(
        &self,
        expected: &WheelPanel,
        action: Option<super::gem_presentation::Action>,
    ) -> bool {
        let mut m = lock(&self.mailbox);
        if m.world_input_blocked() || m.wheel_shutdown || !m.wheel.open || &m.wheel != expected {
            return false;
        }
        if let Some(action) = action {
            super::gem_presentation::activate(&mut m, &self.commands, action);
        } else {
            oteryn_client_ui::wheel_allocation::gems::expire(&mut m.wheel);
            if m.wheel.gems.last_revision != m.wheel.confirmed_atelier.as_ref().map(|a| a.revision)
            {
                super::gem_presentation::query(&mut m, &self.commands);
            }
            oteryn_client_ui::wheel_allocation::gems::resume_reshape(&mut m.wheel);
        }
        true
    }
}

#[cfg(any(test, feature = "test-support", feature = "live-ui"))]
impl crate::play::Outbox {
    pub fn bevy_wheel_state(&self, panel: WheelPanel) {
        lock(&self.0).wheel = panel;
    }
}

#[cfg(any(test, feature = "test-support"))]
mod regression_tests {
    use super::*;
    use oteryn_client_runtime::wheel_presentation as wire;
    use oteryn_client_ui::wheel_allocation::{atelier, wheel};
    fn locked_ring_panel() -> WheelPanel {
        let mut points = [0; 36];
        points[0] = 3;
        let request = wire::Request {
            nonce: 1,
            wheel_revision: 2,
            atelier_revision: 3,
            points,
            vessels: [None; 4],
        };
        let mut panel = WheelPanel {
            open: true,
            selected: true,
            synchronized: true,
            points,
            confirmed_wheel: Some(wheel::WheelAllocationReply {
                refused: false,
                revision: 2,
                points,
                vessels: Some([None; 4]),
            }),
            confirmed_atelier: Some(atelier::AtelierReply {
                refused: false,
                revision: 3,
                gems: vec![],
                grades: vec![],
                quality_quotes: vec![],
                grade_quotes: vec![],
            }),
            ..Default::default()
        };
        panel.diagram.selected = true;
        panel.diagram.reply = Some(wire::Reply {
            request: request.clone(),
            catalogue: "test".into(),
            vocation: "knight".into(),
            available: 50,
            unlock_points: 50,
            removal_permitted: true,
            eligible: true,
            draft_valid: false,
            reason: "Ring locked".into(),
            nodes: (0..36)
                .map(|_| wire::Node {
                    domain: 0,
                    capacity: 50,
                    minimum_points: 100,
                    unlock_from: vec![],
                    name: "Locked".into(),
                    per_point: vec![],
                    full_slot: vec![],
                })
                .collect(),
            revelations: vec![],
            current: vec![],
            draft: vec![],
        });
        panel.diagram.last = Some(request);
        panel
    }

    #[test]
    fn locked_ring_allocation_can_be_removed_one_point_at_a_time() {
        let mut panel = locked_ring_panel();
        assert!(!adjust(&mut panel, 0, Change::Add(1)));
        for remaining in [2, 1, 0] {
            assert!(adjust(&mut panel, 0, Change::Remove(1)));
            assert_eq!(panel.points[0], remaining);
        }
        // Editing a proposal does not bypass the authoritative Save preview.
        assert!(diagram::submit(&mut panel, [0; 16]).is_none());
    }

    use super::super::super::view::presets::TEST_PATH;
    use oteryn_client_ui::wheel_allocation::presets::PresetBook;

    fn saved(path: &std::path::Path, name: &str) -> Option<String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if let Some(code) = PresetBook::load(path)
                .ok()
                .and_then(|book| book.0.get(name).cloned())
            {
                return Some(code);
            }
            if std::time::Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn wheel_bound_saves_validated_build() -> std::io::Result<()> {
        let (link, _commands, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        let panel = locked_ring_panel();
        outbox.bevy_wheel_state(panel.clone());
        let root = tempfile::tempdir()?;
        let path = root.path().join("wheel.json");
        let target = path.clone();
        let mailbox = link.mailbox.clone();
        TEST_PATH.set(Some(Box::new(move || {
            if let Ok(mut m) = mailbox.try_lock() {
                m.wheel.points[0] += 1;
            }
            target
        })));
        assert!(link.wheel_preset_bound(&panel, 0, ["First".into(), String::new()]));
        assert_eq!(saved(&path, "First"), Some(panel.build_code()));
        Ok(())
    }

    #[test]
    fn wheel_bound_named_preset_restores_gem_in_its_vessel() -> std::io::Result<()> {
        let (link, _commands, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        let mut panel = locked_ring_panel();
        let id = [17; 16];
        panel
            .confirmed_atelier
            .as_mut()
            .ok_or_else(|| std::io::Error::other("atelier"))?
            .gems
            .push(oteryn_client_ui::wheel_allocation::atelier::GemView {
                id,
                quality: 0,
                domain: 0,
                locked: false,
                vessel: false,
                modifiers: vec![7],
            });
        panel.vessels[0] = Some(id);
        outbox.bevy_wheel_state(panel.clone());
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("wheel.json");
        let target = path.clone();
        TEST_PATH.set(Some(Box::new(move || target)));
        assert!(link.wheel_preset_bound(&panel, 0, ["Copied".into(), String::new()]));
        let code = saved(&path, "Copied").ok_or_else(|| std::io::Error::other("preset"))?;
        panel
            .preset_book
            .insert("Copied", &code)
            .map_err(std::io::Error::other)?;
        panel.vessels = [None; 4];
        outbox.bevy_wheel_state(panel.clone());
        assert!(link.wheel_switch_preset("Copied", None));
        assert_eq!(link.wheel_panel().vessels[0], Some(id));
        Ok(())
    }

    /// The preset asked for an empty vessel; saved again, it asks for the gem that lies there.
    #[test]
    fn wheel_bound_saved_preset_wants_the_gems_of_the_board() -> std::io::Result<()> {
        let (link, _commands, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        let mut panel = locked_ring_panel();
        panel.atelier_v2 = true;
        let mut slots = vec![
            atelier::v2::VesselSlotView {
                quality: 0,
                open: true,
                gem: None,
            };
            12
        ];
        slots[6].gem = Some([8; 16]);
        panel.vessel_board = Some(oteryn_client_ui::gem_atelier::VesselBoard {
            slots,
            wheel_revision: 2,
            ..Default::default()
        });
        panel.preset_fields[0] = "Raid".into();
        panel.preset_vessels = Some(vec![None; 12]);
        assert_eq!(panel.preset_vessel_change(6), Some(None));
        outbox.bevy_wheel_state(panel.clone());
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("wheel.json");
        let target = path.clone();
        TEST_PATH.set(Some(Box::new(move || target)));
        assert!(link.wheel_preset_bound(&panel, 0, ["Raid".into(), String::new()]));
        assert!(saved(&path, "Raid").is_some());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !link.wheel_panel().preset_book.0.contains_key("Raid")
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let panel = link.wheel_panel();
        assert!(panel.preset_book.0.contains_key("Raid"));
        assert_eq!(panel.preset_vessel_change(6), None);
        Ok(())
    }

    #[test]
    fn wheel_bound_saves_second_preset_during_write() -> std::io::Result<()> {
        let (link, _commands, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        outbox.bevy_wheel_state(locked_ring_panel());
        let root = tempfile::tempdir()?;
        let path = root.path().join("wheel.json");
        let held = crate::atomic_file::lock(&path)?;
        for name in ["First", "Second"] {
            let target = path.clone();
            TEST_PATH.set(Some(Box::new(move || target)));
            assert!(link.wheel_preset_bound(&link.wheel_panel(), 0, [name.into(), String::new()]));
        }
        drop(held);
        let code = link.wheel_panel().build_code();
        assert_eq!(saved(&path, "First"), Some(code.clone()));
        assert_eq!(saved(&path, "Second"), Some(code));
        Ok(())
    }

    fn written(link: &crate::play::PlayLink) -> WheelPanel {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while link.wheel_presets_saving() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        link.wheel_panel()
    }

    #[test]
    fn a_draft_stays_until_its_preset_is_in_the_file() -> std::io::Result<()> {
        use super::super::player::NewPreset;
        let (link, _commands, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        let mut panel = locked_ring_panel();
        let code = panel.build_code();
        for index in 0..32 {
            panel
                .preset_book
                .insert(&format!("Preset {index}"), &code)
                .map_err(std::io::Error::other)?;
        }
        panel.preset_fields[0] = "Preset 1".into();
        panel.points[0] = 2;
        let draft = panel.points;
        outbox.bevy_wheel_state(panel.clone());
        let root = tempfile::tempdir()?;
        let path = root.path().join("wheel.json");
        let use_path = |target: std::path::PathBuf| {
            TEST_PATH.set(Some(Box::new(move || target)));
        };

        // A folder that is a file cannot take the presets.
        let blocked = root.path().join("blocked");
        std::fs::write(&blocked, b"")?;
        use_path(blocked.join("wheel.json"));
        assert!(link.wheel_switch_preset("Preset 2", Some("Preset 1".into())));
        let shown = written(&link);
        assert_eq!(
            (shown.points, &*shown.preset_fields[0]),
            (draft, "Preset 1")
        );
        assert!(!shown.preset_feedback.is_empty());

        // The file holds as many presets as it can.
        std::fs::write(
            &path,
            panel.preset_book.encoded().map_err(std::io::Error::other)?,
        )?;
        use_path(path.clone());
        assert!(link.wheel_new_preset("One more", &NewPreset::Empty));
        let shown = written(&link);
        assert_eq!(
            (shown.points, &*shown.preset_fields[0]),
            (draft, "Preset 1")
        );
        assert!(!shown.preset_book.0.contains_key("One more"));

        use_path(path);
        assert!(link.wheel_switch_preset("Preset 2", Some("Preset 1".into())));
        let shown = written(&link);
        assert_eq!((shown.points[0], &*shown.preset_fields[0]), (3, "Preset 2"));
        assert_ne!(shown.preset_book.0.get("Preset 1"), Some(&code));
        Ok(())
    }
}
