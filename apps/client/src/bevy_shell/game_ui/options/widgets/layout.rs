//! Section layout is independent of the draft adapters. The same row IDs handle
//! keyboard navigation, validation, reset, Apply and Cancel in both views.
use super::*;
use crate::play::ReferencePreferences;

struct PageView<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    parent: Entity,
    skins: &'a Skins,
    checks: &'a CheckSkins,
    draft: &'a ReferencePreferences,
}

impl PageView<'_, '_, '_> {
    fn title(&mut self, caption: &'static str) {
        self.commands.spawn((
            source::text(
                localized(caption),
                source::font(self.skins.font.clone(), true),
            ),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.22)),
            ChildOf(self.parent),
        ));
    }
    fn field(&mut self, row: &Row) {
        let entity = spawn_row(self.commands, self.skins, self.checks, row, self.draft);
        self.commands.entity(self.parent).add_child(entity);
    }
    fn strip(&mut self, caption: &'static str, fields: &[Row], names: &[&'static str]) {
        let line = self
            .commands
            .spawn((
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    min_height: px(21.),
                    align_items: AlignItems::Center,
                    column_gap: px(3.),
                    ..default()
                },
                ChildOf(self.parent),
            ))
            .id();
        self.commands.spawn((
            source::text(
                localized(caption),
                source::font(self.skins.font.clone(), false),
            ),
            Node {
                width: px(155.),
                ..default()
            },
            ChildOf(line),
        ));
        for (row, name) in fields.iter().zip(names) {
            let item = checkbox(
                self.commands,
                self.skins,
                self.checks,
                (localized(name), row.id),
                Control::Check(row.id),
                false,
                row.value(self.draft) == Value::Check(true),
            );
            if !row.enabled(self.draft) {
                self.commands
                    .entity(item)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
            self.commands.entity(line).add_child(item);
        }
    }
    fn bars(&mut self, fields: &[Row]) {
        for (label, rows) in [
            "Bottom Action Bars",
            "Left Action Bars",
            "Right Action Bars",
        ]
        .iter()
        .zip(fields.as_chunks::<4>().0)
        {
            self.strip(label, rows, &["All", "Bar 1", "Bar 2", "Bar 3"]);
        }
    }
    fn events(&mut self, fields: &[Row]) {
        let grid = self
            .commands
            .spawn((
                Node {
                    display: Display::Grid,
                    width: percent(100.),
                    flex_shrink: 0.,
                    grid_template_columns: vec![GridTrack::flex(1.), GridTrack::flex(1.)],
                    column_gap: px(5.),
                    row_gap: px(2.),
                    ..default()
                },
                ChildOf(self.parent),
            ))
            .id();
        for row in fields {
            if matches!(
                row.id,
                "screenshots.automatic" | "screenshots.backlog" | "screenshots.game-only"
            ) {
                continue;
            }
            let mut field = *row;
            field.label = localized(field.label)
                .strip_prefix("Capture on ")
                .unwrap_or(localized(field.label));
            let entity = spawn_row(self.commands, self.skins, self.checks, &field, self.draft);
            self.commands.entity(grid).add_child(entity);
        }
    }
}

pub(super) fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    checks: &CheckSkins,
    draft: &ReferencePreferences,
    page: Page,
) {
    let mut view = PageView {
        commands,
        parent,
        skins,
        checks,
        draft,
    };
    let fields = metadata::rows(page);
    let order: &[&str] = match page {
        Page::Basic => {
            view.title("Gameplay");
            for row in &fields[..4] {
                view.field(row);
            }
            view.title("Interface");
            view.strip("HUD Style", &fields[4..6], &["Show Bars", "Show Arcs"]);
            view.bars(&fields[6..18]);
            view.field(&fields[18]);
            view.title("Graphics");
            view.field(&fields[19]);
            view.field(&fields[20]);
            view.title("Sound");
            view.field(&fields[21]);
            return;
        }
        Page::ActionBars => {
            view.bars(&fields[15..]);
            for row in &fields[..15] {
                view.field(row);
            }
            return;
        }
        Page::Screenshots => {
            for id in [
                "screenshots.game-only",
                "screenshots.backlog",
                "screenshots.automatic",
            ] {
                if let Some(row) = metadata::find(page, id) {
                    view.field(&row);
                }
            }
            view.events(fields);
            return;
        }
        Page::Controls => &[
            "controls.scheme",
            "controls.talk_on_right_click",
            "controls.default_delay",
            "controls.keyboard_delay",
            "controls.rotation",
            "controls.turn_towards_move",
            "controls.smart_walk",
            "controls.move_whole_stack",
        ],
        Page::Interface => &[
            "interface.highlight_mouse_target",
            "interface.system_cursor",
            "interface.animated_cursor",
            "interface.large_cursor",
            "interface.confirm_copy_link",
            "interface.expiry_inventory",
            "interface.expiry_containers",
            "interface.expiry_unused",
        ],
        Page::Graphics => &[
            "graphics.engine",
            "graphics.antialiasing",
            "graphics.fullscreen",
            "graphics.integer_scaling",
            "graphics.vsync",
            "graphics.limit_enabled",
            "graphics.frame_limit",
            "graphics.show_fps",
        ],
        Page::Sound => &[
            "sound.enabled",
            "sound.master",
            "sound.music",
            "sound.anthem",
            "sound.ambient",
            "sound.item",
            "sound.event",
        ],
        Page::Misc => &[
            "misc.confirm_store_purchase",
            "misc.stay_logged_in",
            "misc.connection",
            "misc.quick_login",
        ],
        _ => &[],
    };
    for &id in order {
        if let Some(row) = metadata::find(page, id) {
            view.field(&row);
        }
    }
    for row in fields.iter().filter(|row| !order.contains(&row.id)) {
        view.field(row);
    }
}
