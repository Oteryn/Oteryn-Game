//! Chat message rows and their context menu.
use super::*;
use crate::bevy_shell::game_ui::hud_panes::context_menu;
use crate::bevy_shell::ui::sheet;
use bevy::{
    clipboard::{Clipboard, ClipboardRead},
    picking::{
        events::{PointerDragStart, PointerPress},
        pointer::PointerButton,
    },
    text::{
        ComputedTextBlock, EditableTextSystems, FontCx, LayoutCx, LineHeight, TextEdit,
        TextLayoutInfo,
    },
    ui::{ComputedUiRenderTargetInfo, UiGlobalTransform},
};

#[derive(Component, Clone)]
pub(super) struct MessageRow {
    generation: u64,
    row: RenderedRow,
}

pub fn message_row(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    row: &RenderedRow,
) -> Entity {
    let font_size = f32::from(row.font_px);
    let font = bevy::text::TextFont {
        font_size: bevy::text::FontSize::Px(font_size),
        ..source::font(skins.font.clone(), false)
    };
    let line_height = LineHeight::RelativeToFont(15. / 11.);
    // Each log entry already owns its layout row. Its final separator is
    // retained in row.text for copying, but would create a second empty line.
    let text = row.text.strip_suffix('\n').unwrap_or(&row.text);
    let mut editor = EditableText::new(text);
    // A read-only message must reflow when the mirror or sidebar narrows the log.
    // The composer is a separate single-line editor.
    editor.visible_lines = None;
    let entity = commands
        .spawn((
            Transcript,
            crate::bevy_shell::input::ChatComposer,
            MessageRow {
                generation,
                row: row.clone(),
            },
            TextInput,
            bevy::input_focus::tab_navigation::TabIndex(-1),
            editor,
            bevy::text::TextReadWriteMode::ReadOnly,
            TextCursorStyle::default(),
            source::text(text, font.clone()),
            sheet::named("chat.message"),
        ))
        .try_insert((
            chat_font(font_size),
            TextLayout::default(),
            Pickable::default(),
            TextColor(row.ink()),
            line_height,
        ))
        .observe(message_menu)
        .observe(super::selection::press)
        .observe(super::selection::drag)
        .id();
    if let Some(npc) = row.npc.as_ref().filter(|npc| !npc.spans.is_empty()) {
        // Keep the read-only editor for mouse selection and copying. Its glyphs are drawn
        // by the rich text child because Bevy's plain editor cannot color individual spans.
        commands
            .entity(entity)
            .remove::<Text>()
            .try_insert((
                TextColor(Color::NONE),
                TextLayout::default(),
                KeywordDrag::default(),
            ))
            .observe(keyword_press)
            .observe(keyword_drag)
            .observe(keyword_click);
        let rich = commands
            .spawn((
                source::text("", font.clone()),
                chat_font(font_size),
                sheet::named("chat.message.rich"),
            ))
            .try_insert((TextLayout::default(), line_height))
            .id();
        let mut offset = 0;
        let mut span = |label: &str, keyword| {
            if label.is_empty() {
                return;
            }
            let color = if keyword { KEYWORD } else { row.ink() };
            let mut span = commands.spawn((
                TextSpan::new(label),
                font.clone(),
                chat_font(font_size),
                line_height,
                TextColor(color),
                ChildOf(rich),
            ));
            if keyword {
                span.try_insert(Keyword);
            }
        };
        for range in &npc.spans {
            span(&text[offset..range.start], false);
            span(&text[range.clone()], true);
            offset = range.end;
        }
        span(&text[offset..], false);
        commands.entity(entity).add_child(rich);
    } else {
        // EditableText owns the viewport, selection and visible glyphs. Give Taffy
        // a separate non-pickable text measurement so the row follows its wraps.
        commands.entity(entity).remove::<Text>();
        commands.spawn((
            ChildOf(entity),
            Text::new(text),
            font,
            chat_font(font_size),
            line_height,
            TextLayout::default(),
            Visibility::Hidden,
            Pickable::IGNORE,
            sheet::named("chat.message.measure"),
        ));
    }
    entity
}

/// A line of the read-only copy of a tab: it can be read and its NPC words clicked, no more.
#[derive(Component)]
pub(super) struct MirrorRow;

pub fn mirror_row(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    row: &RenderedRow,
) -> Entity {
    let entity = message_row(commands, skins, generation, row);
    commands
        .entity(entity)
        .remove::<(Transcript, bevy::input_focus::tab_navigation::TabIndex)>()
        .try_insert((MirrorRow, bevy::text::TextReadWriteMode::Static));
    entity
}

#[derive(Component)]
struct Keyword;

#[derive(Component, Default)]
struct KeywordDrag(bool);

fn keyword_press(event: On<PointerPress>, mut rows: Query<&mut KeywordDrag>) {
    if event.button == PointerButton::Primary
        && let Ok(mut drag) = rows.get_mut(event.entity)
    {
        drag.0 = false;
    }
}

fn keyword_drag(event: On<PointerDragStart>, mut rows: Query<&mut KeywordDrag>) {
    if event.button == PointerButton::Primary
        && let Ok(mut drag) = rows.get_mut(event.entity)
    {
        drag.0 = true;
    }
}

fn keyword_click(
    event: On<PointerClick>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    (state, scale): (Res<ChatState>, Res<UiScale>),
    rows: Query<(&MessageRow, &Children, &KeywordDrag, Has<MirrorRow>)>,
    blocks: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &ComputedUiRenderTargetInfo,
        &ComputedTextBlock,
        &TextLayoutInfo,
    )>,
    keywords: Query<&TextSpan, With<Keyword>>,
) {
    if event.button != PointerButton::Primary || owner.modal_active() || !guard.allows(event.entity)
    {
        return;
    }
    let Ok((row, children, drag, mirrored)) = rows.get(event.entity) else {
        return;
    };
    if drag.0
        || row.generation != owner.generation()
        || !(mirrored || state.row_entities.contains(&event.entity))
    {
        return;
    }
    let (Some(play), Some(actor), Some((scope, _, _)), Some(npc)) =
        (&owner.play, state.npc_target, &state.source, &row.row.npc)
    else {
        return;
    };
    let Some(&rich) = children.first() else {
        return;
    };
    let Ok((node, transform, target, block, layout)) = blocks.get(rich) else {
        return;
    };
    let Some(inverse) = transform.try_inverse() else {
        return;
    };
    // Same pointer coordinates as Bevy's text editor, with the rich layout's origin.
    let point = inverse.transform_point2(event.pointer.position * target.scale_factor() / scale.0);
    if !node.content_box().contains(point) {
        return;
    }
    let point = point - node.content_box().min;
    if let Some(keyword) = layout
        .run_geometry
        .iter()
        .filter(|run| run.bounds.contains(point))
        .filter_map(|run| block.entities().get(run.section_index as usize))
        .find_map(|section| keywords.get(section.entity).ok())
    {
        play.link
            .npc_chat_keyword(*scope, actor, &npc.source, keyword.as_str());
    }
}

// Measured in Tibia's own console.
/// What is said, whispered or yelled near the player.
const SPEECH: Color = Color::srgb_u8(240, 240, 0);
/// A private message or an NPC's answer to the player.
const PRIVATE_RECEIVED: Color = Color::srgb_u8(96, 248, 248);
/// The player's own words to one player or to an NPC.
const PRIVATE_SENT: Color = Color::srgb_u8(160, 160, 255);
/// A word of an NPC that can be clicked.
const KEYWORD: Color = Color::srgb_u8(32, 160, 255);
/// The answer to a look.
const LOOK: Color = Color::srgb_u8(0, 240, 0);
/// Server and client information.
const INFORMATION: Color = Color::srgb_u8(240, 240, 240);
/// A server warning.
const WARNING: Color = Color::srgb_u8(248, 96, 96);

// Not seen there: OTClient's `SpeakTypesSettings` in `game_console/console.lua`.
/// `channelYellow`.
const CHANNEL_SPEECH: Color = Color::srgb_u8(255, 255, 0);
/// `channelOrange`.
const CHANNEL_HIGHLIGHT: Color = Color::srgb_u8(246, 167, 49);
/// `channelRed`.
const CHANNEL_RED: Color = Color::srgb_u8(245, 94, 94);

pub(super) fn speech_color(line: Option<&oteryn_session::ChatLine>) -> Color {
    use oteryn_session::{ChatLine, ChatRoom};
    match line {
        Some(ChatLine::Private { .. }) => PRIVATE_RECEIVED,
        // Crystal uses highlighted channel speech for the leader and vice-leaders.
        Some(ChatLine::Guild(line)) if matches!(line.rank, 1 | 2) => CHANNEL_HIGHLIGHT,
        Some(ChatLine::Room {
            room: ChatRoom::Gamemaster,
            ..
        }) => CHANNEL_RED,
        Some(ChatLine::Local { .. }) => SPEECH,
        Some(
            ChatLine::Room { .. }
            | ChatLine::Party { .. }
            | ChatLine::PrivateChannel(_)
            | ChatLine::Guild(_),
        ) => CHANNEL_SPEECH,
        Some(ChatLine::Dropped) => Color::srgb_u8(250, 96, 96),
        Some(ChatLine::System { .. }) | None => INFORMATION,
    }
}

impl RenderedRow {
    fn ink(&self) -> Color {
        use oteryn_client_ui::chat::NoticeClass;
        if let Some(class) = self.notice {
            return match class {
                NoticeClass::Look => LOOK,
                NoticeClass::Warning => WARNING,
                NoticeClass::Event
                | NoticeClass::Status
                | NoticeClass::Combat
                | NoticeClass::OthersCombat
                | NoticeClass::Store => INFORMATION,
                NoticeClass::Loot => Color::WHITE,
            };
        }
        if let Some(npc) = &self.npc {
            if npc.own {
                PRIVATE_SENT
            } else if self.line.is_some() {
                // Said aloud to everybody near, not an answer to the player.
                SPEECH
            } else {
                PRIVATE_RECEIVED
            }
        } else if self.recipient.is_some()
            && matches!(self.line, Some(oteryn_session::ChatLine::Private { .. }))
        {
            PRIVATE_SENT
        } else {
            speech_color(self.line.as_ref())
        }
    }

    fn target(&self) -> Option<&str> {
        use oteryn_session::ChatLine;
        match self.line.as_ref()? {
            ChatLine::Local {
                speaker_name, mode, ..
            } if !mode.is_monster() => Some(speaker_name),
            ChatLine::Private { speaker_name, .. } => {
                Some(self.recipient.as_deref().unwrap_or(speaker_name))
            }
            ChatLine::Room { speaker_name, .. } | ChatLine::Party { speaker_name, .. } => {
                Some(speaker_name)
            }
            ChatLine::Guild(line) => Some(&line.speaker_name),
            ChatLine::PrivateChannel(line) => Some(&line.speaker_name),
            _ => None,
        }
    }

    /// A private message of the player: its target is who got it and not who wrote it.
    fn sent(&self) -> bool {
        self.recipient.is_some()
    }

    /// What the speaker said, without the time and the name of the shown line.
    fn said(&self) -> Option<&str> {
        use oteryn_session::ChatLine;
        match self.line.as_ref()? {
            ChatLine::Local { text, .. }
            | ChatLine::Private { text, .. }
            | ChatLine::Room { text, .. }
            | ChatLine::Party { text, .. } => Some(text),
            ChatLine::Guild(line) => Some(&line.text),
            ChatLine::PrivateChannel(line) => Some(&line.text),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum MessageAction {
    Copy,
    /// The control's row holds the selected text.
    CopySelection,
    CopyName,
    Clear,
    SelectAll,
    Private,
    Ignore {
        add: bool,
    },
    AddVip,
    Report,
    Lists,
    Save,
    SaveAs,
    SaveTo {
        editor: Entity,
        append: bool,
    },
    /// Invite to or exclude from the own private channel.
    PrivateChat {
        invite: bool,
    },
    Tab(TabAction),
}

#[derive(Component, Clone)]
pub(super) struct MessageControl {
    message: MessageRow,
    action: MessageAction,
    tab: ConsoleTab,
    channel: Option<oteryn_client_ui::chat::ChannelTab>,
    scope: u64,
    position: Vec2,
}

fn menu_text(en: &'static str, pl: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current};
    if current() == Language::Pl { pl } else { en }
}

fn can_add_vip(
    link: &crate::play::PlayLink,
    lists: &oteryn_client_ui::chat::CommunicationLists,
    name: &str,
) -> bool {
    let vip = link.vip_panel();
    vip.selected && !vip.pending && !lists.vip_names.contains(&name.trim().to_lowercase())
}

/// What draws a menu: skins, scale, the fields and the one with the focus.
type MenuLook<'w, 's> = (
    Res<'w, Skins>,
    Option<Res<'w, UiScale>>,
    Query<'w, 's, &'static EditableText>,
    Res<'w, InputFocus>,
);

pub(super) fn message_menu(
    event: On<PointerClick>,
    rows: Query<&MessageRow, Without<MirrorRow>>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut commands: Commands,
    (skins, scale, texts, focus): MenuLook<'_, '_>,
    mut state: ResMut<ChatState>,
) {
    if event.button != bevy::picking::pointer::PointerButton::Secondary
        || owner.modal_active()
        || !guard.allows(event.entity)
    {
        return;
    }
    let Ok(message) = rows.get(event.entity) else {
        return;
    };
    if message.generation != owner.generation() {
        return;
    }
    if let Some(old) = state.menu.take() {
        commands.entity(old).try_despawn();
    }
    let Some((scope, tab, channel)) = state.source.clone() else {
        return;
    };
    let position = event.pointer.location().position;
    let Some(play) = owner.play.as_ref() else {
        return;
    };
    let console = play.link.chat_panel().console;
    // The own name offers nothing but the copies.
    let own = play.link.party_panel().own_character_name;
    let name = message
        .row
        .target()
        .filter(|name| !name.eq_ignore_ascii_case(&own));
    let mut actions = Vec::new();
    // Offered only when the report form can open (`rule_violation_open`).
    let report = play.link.player_report_panel();
    let separator = || (None, String::new());
    if let Some(name) = name {
        actions.push((
            Some(MessageAction::Private),
            format!("{} {name}", menu_text("Message to", "Napisz do")),
        ));
        if can_add_vip(&play.link, &console.communication, name) {
            actions.push((
                Some(MessageAction::AddVip),
                menu_text("Add to VIP List", "Dodaj do listy VIP").into(),
            ));
        }
        if play.link.vip_private_channel_available() {
            actions.extend([
                separator(),
                (
                    Some(MessageAction::PrivateChat { invite: true }),
                    popup::context_caption("Invite to private chat", "Zaproś na prywatny czat")
                        .into(),
                ),
                (
                    Some(MessageAction::PrivateChat { invite: false }),
                    popup::context_caption("Exclude from private chat", "Usuń z prywatnego czatu")
                        .into(),
                ),
            ]);
        }
        let add = !console
            .communication
            .ignored
            .contains(&name.trim().to_lowercase());
        let ignore = if add {
            menu_text("Ignore", "Ignoruj")
        } else {
            menu_text("Unignore", "Przestań ignorować")
        };
        actions.extend([
            (
                Some(MessageAction::Ignore { add }),
                format!("{ignore} {name}"),
            ),
            separator(),
        ]);
    }
    // The selection can span several lines, with or without the clicked one.
    let lines = super::selection::text(&state.row_entities, |row| texts.get(row).ok());
    let selection = lines.or_else(|| {
        let text = texts.get(focus.get()?).ok()?;
        text.editor().selected_text().map(str::to_owned)
    });
    let selection = selection.filter(|text| !text.is_empty());
    actions.push((
        Some(MessageAction::SelectAll),
        menu_text("Select All", "Zaznacz wszystko").into(),
    ));
    if selection.is_some() {
        actions.push((
            Some(MessageAction::CopySelection),
            menu_text("Copy", "Kopiuj").into(),
        ));
    }
    actions.push((
        Some(MessageAction::Copy),
        menu_text("Copy Message", "Kopiuj wiadomość").into(),
    ));
    if let Some(name) = name {
        // A report quotes the line as the words of the named player.
        if report.selected && !report.pending && !message.row.sent() {
            actions.extend([
                separator(),
                (
                    Some(MessageAction::Report),
                    format!("{} {name}", menu_text("Report", "Zgłoś")),
                ),
            ]);
        }
        actions.extend([
            separator(),
            (
                Some(MessageAction::CopyName),
                menu_text("Copy Name", "Kopiuj nazwę").into(),
            ),
        ]);
    }
    // The lists take the name of the clicked speaker.
    if name.is_some() {
        actions.extend([
            separator(),
            (
                Some(MessageAction::Lists),
                menu_text("Communication Lists", "Listy komunikacji").into(),
            ),
        ]);
    }
    let control = |action: MessageAction| {
        let mut message = message.clone();
        if matches!(action, MessageAction::CopySelection) {
            message.row.text = selection.clone().unwrap_or_default();
        }
        MessageControl {
            message,
            scope,
            position,
            tab,
            channel: channel.clone(),
            action,
        }
    };
    state.menu = Some(open_actions(
        &mut commands,
        &skins,
        (position, scale.as_deref()),
        actions,
        control,
    ));
}

/// Opens the shared popup with these chat actions; an entry without one is a separator.
fn open_actions(
    commands: &mut Commands,
    skins: &Skins,
    place: (Vec2, Option<&UiScale>),
    rows: Vec<(Option<MessageAction>, String)>,
    control: impl Fn(MessageAction) -> MessageControl,
) -> Entity {
    let rows = rows
        .into_iter()
        .map(|(action, label)| match action {
            Some(action) => (popup::Item::entry(label), Some(control(action))),
            None => (popup::Item::Separator, None),
        })
        .collect();
    let opened = context_menu::open(commands, skins, place, rows);
    for entry in opened.entries {
        commands.entity(entry).observe(message_action);
    }
    opened.layer
}

#[derive(Resource, Default)]
struct LogExport {
    task: Option<bevy_tasks::Task<()>>,
    pending: Option<(Entity, Entity)>,
    deferred_paste: Option<DeferredPathPaste>,
}

struct DeferredPathPaste {
    editor: Entity,
    read: ClipboardRead,
    edits: Vec<TextEdit>,
}

pub fn install(app: &mut App) {
    app.init_resource::<LogExport>().add_systems(
        PostUpdate,
        (
            check_export_paste
                .run_if(|export: Res<LogExport>| export.pending.is_some())
                .before(EditableTextSystems),
            finish_export.after(EditableTextSystems),
        ),
    );
}

fn check_export_paste(
    owner: NonSend<HostOwner>,
    controls: Query<&MessageControl>,
    mut editors: Query<&mut EditableText>,
    mut export: ResMut<LogExport>,
    mut clipboard: ResMut<Clipboard>,
    (mut fonts, mut layout): (ResMut<FontCx>, ResMut<LayoutCx>),
) {
    let Some((_, button)) = export.pending else {
        return;
    };
    let Ok(control) = controls.get(button) else {
        return;
    };
    let MessageAction::SaveTo { editor, .. } = control.action else {
        return;
    };
    let Ok(mut text) = editors.get_mut(editor) else {
        return;
    };
    loop {
        // Bevy clears a failed paste like a successful edit. Check the clipboard result
        // before the normal edit system can consume it and leave the old path in place.
        if let Some(mut read) = text.pending_paste.take() {
            match read.poll_result() {
                Some(Ok(value)) => text.pending_paste = Some(ClipboardRead::Ready(Ok(value))),
                Some(Err(_)) => {
                    export.pending = None;
                    if let Some(play) = &owner.play {
                        play.link.local_persistence_notice(
                            menu_text(
                                "Could not paste the log file path",
                                "Nie udało się wkleić ścieżki dziennika",
                            )
                            .into(),
                        );
                    }
                    return;
                }
                None => {
                    // Keep Bevy from racing this check if the read completes during PostUpdate.
                    export.deferred_paste = Some(DeferredPathPaste {
                        editor,
                        read,
                        edits: std::mem::take(&mut text.pending_edits),
                    });
                    return;
                }
            }
        }
        let Some(paste) = text
            .pending_edits
            .iter()
            .position(|edit| matches!(edit, TextEdit::Paste))
        else {
            return;
        };
        // Apply the prefix first so selection changes and clipboard writes keep their order.
        let remaining = text.pending_edits.split_off(paste + 1);
        text.pending_edits.pop();
        text.apply_pending_edits(&mut fonts, &mut layout.0, &mut clipboard, |_| true);
        text.pending_paste = Some(clipboard.fetch_text());
        text.pending_edits = remaining;
    }
}

/// Whether the last channel log is on disk, so that the next one can start.
#[cfg(any(test, feature = "test-support"))]
pub fn log_export_idle(world: &World) -> bool {
    let export = world.get_resource::<LogExport>();
    export
        .and_then(|export| export.task.as_ref())
        .is_none_or(|task| task.is_finished())
}

impl LogExport {
    fn submit(
        &mut self,
        link: &crate::play::PlayLink,
        control: &MessageControl,
        destination: Option<(std::path::PathBuf, bool)>,
    ) {
        if let Some(task) = &mut self.task
            && bevy_tasks::futures::check_ready(task).is_none()
        {
            link.local_persistence_notice(
                menu_text(
                    "A channel log is already being saved",
                    "Trwa zapisywanie dziennika kanału",
                )
                .into(),
            );
            return;
        }
        self.task = link.chat_export_log(
            control.scope,
            control.tab,
            control.channel.as_ref(),
            destination,
        );
    }
}

fn finish_export(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    (controls, mut editors): (Query<&MessageControl>, Query<&mut EditableText>),
    mut state: ResMut<ChatState>,
    mut export: ResMut<LogExport>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if let Some(deferred) = export.deferred_paste.take()
        && let Ok(mut text) = editors.get_mut(deferred.editor)
    {
        text.pending_paste = Some(deferred.read);
        text.pending_edits.splice(..0, deferred.edits);
    }
    let Some((menu, button)) = export.pending.take() else {
        return;
    };
    let (Some(play), Ok(control)) = (&owner.play, controls.get(button)) else {
        return;
    };
    let MessageAction::SaveTo { editor, append } = control.action else {
        return;
    };
    if state.menu != Some(menu)
        || owner.modal_active()
        || !guard.allows(button)
        || !guard.allows(editor)
        || control.message.generation != owner.generation()
        || state.source.as_ref().is_none_or(|(scope, tab, channel)| {
            *scope != control.scope || *tab != control.tab || channel != &control.channel
        })
    {
        return;
    }
    let Ok(text) = editors.get(editor) else {
        return;
    };
    if text.pending_paste.is_some() || !text.pending_edits.is_empty() {
        export.pending = Some((menu, button));
        return;
    }

    let path = std::path::PathBuf::from(text.value().to_string());
    if path.is_absolute() {
        export.submit(&play.link, control, Some((path, append)));
    } else {
        play.link.local_persistence_notice(
            menu_text(
                "Enter an absolute log file path",
                "Podaj pełną ścieżkę dziennika",
            )
            .into(),
        );
    }
    if focus.get() == Some(editor) {
        focus.clear();
    }
    state.menu = None;
    commands.entity(menu).try_despawn();
}

fn save_as(
    commands: &mut Commands,
    skins: &Skins,
    control: &MessageControl,
    scale: Option<&UiScale>,
    focus: &mut InputFocus,
) -> Entity {
    let items = [
        popup::Item::entry(menu_text("Append", "Dopisz")),
        popup::Item::entry(menu_text("Overwrite", "Nadpisz")),
    ];
    let (menu, layer) = context_menu::spawn(
        commands,
        &context_menu::look(skins),
        control.position,
        scale,
        &items,
    );
    let label = commands
        .spawn(source::text(
            menu_text("Log file (absolute path)", "Plik dziennika (pełna ścieżka)"),
            source::font(skins.font.clone(), false),
        ))
        .id();
    let editor = commands
        .spawn((
            TextInput,
            EditableText::new(""),
            source::font(skins.font.clone(), false),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            // A click focuses only a node with a tab index; on another it ends the typing.
            bevy::input_focus::tab_navigation::TabIndex(0),
            sheet::background("chat.note_field"),
            sheet::styled("chat.note_field", Node::default()),
        ))
        .id();
    commands
        .entity(menu.root)
        .insert_children(0, &[label, editor]);
    focus.set(editor, bevy::input_focus::FocusCause::Navigated);
    for (entity, append) in menu.entries.into_iter().zip([true, false]) {
        commands
            .entity(entity)
            .try_insert(MessageControl {
                action: MessageAction::SaveTo { editor, append },
                ..control.clone()
            })
            .observe(message_action);
    }
    layer
}

fn message_action(
    event: On<bevy::ui_widgets::Activate>,
    controls: Query<&MessageControl>,
    (mut focus, mut texts, skins): (ResMut<InputFocus>, Query<&mut EditableText>, Res<Skins>),
    (scale, mut export): (Option<Res<UiScale>>, ResMut<LogExport>),
    (owner, guard): (NonSend<HostOwner>, ModalGuard),
    mut commands: Commands,
    mut state: ResMut<ChatState>,
) {
    if owner.modal_active() || !guard.allows(event.entity) {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    if control.message.generation != owner.generation() {
        return;
    }
    let panel = play.link.chat_panel();
    if let MessageAction::Tab(action) = control.action {
        action.run(&play.link, control);
        if let Some(menu) = state.menu.take() {
            commands.entity(menu).try_despawn();
        }
        return;
    }
    if control.scope != panel.scope
        || control.tab != panel.console.tab
        || control.channel != panel.console.current
    {
        if let Some(menu) = state.menu.take() {
            commands.entity(menu).try_despawn();
        }
        return;
    }
    let name = control.message.row.target();
    match control.action {
        MessageAction::Copy | MessageAction::CopySelection => {
            commands.trigger(super::copy_link::Request(control.message.row.text.clone()));
        }
        MessageAction::Clear => {
            play.link
                .chat_clear_transcript(control.scope, control.tab, control.channel.as_ref())
        }
        MessageAction::SelectAll => {
            for row in &state.row_entities {
                if let Ok(mut text) = texts.get_mut(*row) {
                    text.queue_edit(TextEdit::SelectAll);
                }
            }
            if let Some(first) = state.row_entities.first() {
                focus.set(*first, bevy::input_focus::FocusCause::Navigated);
            }
        }
        MessageAction::CopyName => {
            let speaker = match &control.message.row.line {
                Some(oteryn_session::ChatLine::Private { speaker_name, .. }) => {
                    Some(speaker_name.as_str())
                }
                _ => name,
            };
            if let Some(speaker) = speaker {
                commands.trigger(super::CopyText(speaker.to_owned()));
            }
        }
        MessageAction::Private => {
            if let Some(name) = name {
                play.link.chat_open_conversation(name);
            }
        }
        MessageAction::Ignore { add } => {
            if let Some(name) = name {
                play.link.chat_communication(
                    Some(oteryn_client_ui::chat::CommunicationList::Ignore),
                    name,
                    add,
                );
            }
        }
        MessageAction::AddVip => {
            if let Some(name) = name
                && can_add_vip(&play.link, &panel.console.communication, name)
            {
                play.link
                    .vip_request(oteryn_client_ui::vip::Intent::Add(name.to_owned()));
            }
        }
        MessageAction::Report => {
            if let Some(name) = name.filter(|_| !control.message.row.sent()) {
                let said = control.message.row.said().unwrap_or_default();
                play.link.rule_violation_open_quoting(name, said);
            }
        }
        MessageAction::Lists => play.link.chat_lists_open(name),
        MessageAction::Save => export.submit(&play.link, control, None),
        MessageAction::SaveAs => {
            if let Some(menu) = state.menu.take() {
                commands.entity(menu).try_despawn();
            }
            state.menu = Some(save_as(
                &mut commands,
                &skins,
                control,
                scale.as_deref(),
                &mut focus,
            ));
            return;
        }
        MessageAction::SaveTo { .. } => {
            if let Some(menu) = state.menu
                && export.pending.is_none_or(|(previous, _)| previous != menu)
            {
                export.pending = Some((menu, event.entity));
            }
            return;
        }
        MessageAction::PrivateChat { invite } => {
            if let Some(name) = name {
                play.link.vip_private_recipient(name, invite);
            }
        }
        MessageAction::Tab(_) => {}
    }
    if let Some(menu) = state.menu.take() {
        commands.entity(menu).try_despawn();
    }
}

mod tab_menu;
use tab_menu::TabAction;
pub use tab_menu::tab_menu;
#[cfg(test)]
mod tests;
