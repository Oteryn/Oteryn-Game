//! Character Cyclopedia over the retained capability-199 owner and confirmed rows.
pub(super) mod artwork;
mod rows;
mod widgets;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    modal::ModalGuard,
};
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_runtime::cyclopedia_character::{CharacterTab, items::Location};
use oteryn_client_ui::cyclopedia_character::{
    AugmentIntent, BadgeFilter, CyclopediaCharacterPanel, FeedbackTab, Intent,
};
const WINDOW: &str = "0199-cyclopedia-character-open";
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    General,
    Character(CharacterTab),
    Items,
    KillCredits,
    Familiars,
    Badges,
    Titles,
}
impl Tab {
    pub(super) const ALL: [Self; 14] = [
        Self::General,
        Self::Character(CharacterTab::Offence),
        Self::Character(CharacterTab::Defence),
        Self::Character(CharacterTab::Misc),
        Self::Character(CharacterTab::RecentDeaths),
        Self::Character(CharacterTab::RecentPvpKills),
        Self::Character(CharacterTab::Achievements),
        Self::Items,
        Self::Character(CharacterTab::Appearances),
        Self::Familiars,
        Self::Character(CharacterTab::StoreSummary),
        Self::Character(CharacterTab::Inspection),
        Self::Badges,
        Self::Titles,
    ];
    fn intent(self) -> Option<Intent> {
        Some(match self {
            Self::General => Intent::SelectTab(CharacterTab::GeneralStats),
            Self::Character(CharacterTab::Appearances) | Self::Familiars => Intent::Appearances,
            Self::Character(CharacterTab::Inspection) => Intent::ProfileInspection,
            Self::Character(tab) => Intent::SelectTab(tab),
            Self::Items => Intent::Items,
            Self::KillCredits => {
                Intent::KillCredits(oteryn_client_ui::combat_occurrences::Page::First)
            }
            Self::Badges => Intent::Badges,
            Self::Titles => return None,
        })
    }
    fn feedback_tab(self) -> FeedbackTab {
        match self {
            Self::General => FeedbackTab::Character(CharacterTab::GeneralStats),
            Self::Character(tab) => FeedbackTab::Character(tab),
            Self::Items => FeedbackTab::Items,
            Self::KillCredits => FeedbackTab::KillCredits,
            Self::Familiars => FeedbackTab::Familiars,
            Self::Badges => FeedbackTab::Badges,
            Self::Titles => FeedbackTab::Titles,
        }
    }

    fn label(self) -> &'static str {
        use crate::bevy_shell::gameplay_dialogs::popup::context_caption as localized;
        match self {
            Self::General | Self::Character(CharacterTab::GeneralStats) => {
                localized("General stats", "Statystyki ogólne")
            }
            Self::Character(CharacterTab::Offence) => localized("Offence", "Atak"),
            Self::Character(CharacterTab::Defence) => localized("Defence", "Obrona"),
            Self::Character(CharacterTab::Misc) => localized("Miscellaneous", "Pozostałe"),
            Self::Character(CharacterTab::RecentDeaths) => {
                localized("Recent deaths", "Ostatnie zgony")
            }
            Self::Character(CharacterTab::RecentPvpKills) => {
                localized("Recent PvP kills", "Ostatnie zabójstwa PvP")
            }
            Self::Character(CharacterTab::Achievements) => tr!("Achievements"),
            Self::Character(CharacterTab::Appearances) => {
                localized("All appearances", "Wszystkie wyglądy")
            }
            Self::Character(CharacterTab::StoreSummary) => {
                localized("Store summary", "Podsumowanie sklepu")
            }
            Self::Character(CharacterTab::Inspection) => {
                localized("Character profile", "Profil postaci")
            }
            Self::Items => localized("Item summary", "Zestawienie przedmiotów"),
            Self::KillCredits => localized("Player kill credits", "Punkty za zabójstwa graczy"),
            Self::Familiars => localized("Familiars", "Chowańce"),
            Self::Badges => localized("Badges", "Odznaki"),
            Self::Titles => tr!("Titles"),
        }
    }
    fn can_page(self, next: bool, panel: &CyclopediaCharacterPanel) -> bool {
        if matches!(
            self,
            Self::Familiars | Self::Character(CharacterTab::Appearances)
        ) {
            return panel.gallery.page.as_ref().is_some_and(|page| {
                if next {
                    usize::from(page.offset) + page.entries.len() < usize::from(page.total)
                } else {
                    page.offset > 0
                }
            });
        }
        if self == Self::Items {
            return panel.items.page.as_ref().is_some_and(|page| {
                if next {
                    usize::from(page.offset) + page.rows.len() < usize::from(page.total)
                } else {
                    page.offset > 0
                }
            });
        }
        if self == Self::KillCredits {
            return panel.kill_credits.can_page(credit_page(next));
        }
        self.page(next, panel).is_some()
    }
    fn page(self, next: bool, panel: &CyclopediaCharacterPanel) -> Option<Intent> {
        Some(match self {
            Self::Character(CharacterTab::Offence) if panel.augments.open => {
                let page = panel.augments.page.as_ref()?;
                let intent = if next && page.has_more() {
                    AugmentIntent::Next
                } else if !next && page.query.page > 0 {
                    AugmentIntent::Previous
                } else {
                    return None;
                };
                Intent::SpellAugments(intent)
            }
            Self::KillCredits => Intent::KillCredits(credit_page(next)),
            Self::Character(CharacterTab::Achievements)
                if panel.achievement_completion.is_none() =>
            {
                let page = panel.achievements.page.as_ref()?;
                if next && page.has_more && page.page < u32::from(u8::MAX) {
                    Intent::Next
                } else if !next && page.page > 0 {
                    Intent::Previous
                } else {
                    return None;
                }
            }
            Self::Items => {
                if next {
                    Intent::ItemsNext
                } else {
                    Intent::ItemsPrevious
                }
            }
            Self::Character(CharacterTab::Appearances) | Self::Familiars => {
                if next {
                    Intent::GalleryNext
                } else {
                    Intent::GalleryPrevious
                }
            }
            Self::Character(tab @ (CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills)) => {
                let current = panel
                    .displayed_offset
                    .filter(|_| panel.history_tab == Some(tab))?;
                let step = u16::from(panel.limit);
                let offset = if next && panel.history.len() >= usize::from(panel.limit) {
                    current.checked_add(step)?
                } else if !next && current > 0 {
                    current.saturating_sub(step)
                } else {
                    return None;
                };
                Intent::HistoryPage {
                    tab,
                    offset,
                    forward: next,
                }
            }
            _ => return None,
        })
    }
}
fn credit_page(next: bool) -> oteryn_client_ui::combat_occurrences::Page {
    use oteryn_client_ui::combat_occurrences::Page;
    if next { Page::Next } else { Page::Previous }
}

#[derive(Clone, Copy, Component)]
pub(super) struct Control {
    generation: u64,
    serial: u64,
    pub(super) kind: Kind,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Toggles the public visibility of one of the player's own earned badges.
    BadgeVisibility(u8),
    BadgeFilter(BadgeFilter),
    Encyclopedia,
    Wheel,
    XpBoost,
    Blessings,
    SpellModifiers,
    GallerySource(Option<oteryn_client_runtime::cyclopedia_character::gallery::owned::Source>),
    HoldingsLayout,
    HoldingsFilter,
    HoldingsLocation(Option<Location>),
    Tab(Tab),
    Refresh,
    Previous,
    Next,
    Close,
}
#[derive(Component)]
pub(super) struct HoldingsSearch;
#[derive(Resource, Default)]
struct State {
    generation: u64,
    serial: u64,
    xp_request: Option<u64>,
    xp_unavailable: bool,
    tab: Tab,
    displayed_tab: Tab,
    initial_request_pending: bool,
    grid: bool,
    projection_dirty: bool,
    language: Option<oteryn_client_ui::localization::Language>,
    snapshot: Option<CyclopediaCharacterPanel>,
    holdings_input: (String, Option<Location>),
    draft: HoldingsDraft,
    pending_filter: Option<(Control, Entity)>,
    widgets: Option<widgets::Widgets>,
}
#[derive(Default)]
struct HoldingsDraft {
    text: Option<String>,
    edit_generation: u64,
}

impl HoldingsDraft {
    fn observe(&mut self, editor: &bevy::text::EditableText) {
        let value = editor.value();
        // Observe the editor's last contents, which are independent of confirmed search.
        if self.text.as_deref().is_none_or(|text| value != text) {
            self.edit_generation = self.edit_generation.wrapping_add(1);
            self.text = Some(value.to_string());
        }
    }
}

fn observe_holdings_editor(
    editor: Query<&bevy::text::EditableText, With<HoldingsSearch>>,
    mut state: ResMut<State>,
) {
    if let Ok(editor) = editor.single() {
        state.draft.observe(editor);
    }
}

fn track_holdings_edits(
    editor: Query<&bevy::text::EditableText, With<HoldingsSearch>>,
    mut state: ResMut<State>,
) {
    if let Ok(editor) = editor.single()
        && has_pending_edit(editor)
    {
        // A batch can edit the buffer and return it to its original text.
        state.draft.edit_generation = state.draft.edit_generation.wrapping_add(1);
    }
}

fn has_pending_edit(editor: &bevy::text::EditableText) -> bool {
    editor.pending_paste.is_some()
        || editor
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, SystemSet)]
pub(super) struct Projection;

pub(super) fn install(app: &mut App) {
    artwork::install(app);
    app.init_resource::<super::cyclopedia_navigation::CharmPage>()
        .init_resource::<super::cyclopedia_navigation::History>()
        .add_systems(Last, super::cyclopedia_navigation::update_history)
        .add_systems(Update, super::cyclopedia_frame::balances)
        .init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Update,
            (
                keyboard,
                observe_holdings_editor,
                project.in_set(Projection),
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            track_holdings_edits.before(bevy::text::EditableTextSystems),
        )
        .add_systems(
            PostUpdate,
            finish_filter.after(bevy::text::EditableTextSystems),
        );
}
fn inside(mut entity: Option<Entity>, ancestor: Entity, parents: &Query<&ChildOf>) -> bool {
    while let Some(current) = entity {
        if current == ancestor {
            return true;
        }
        entity = parents.get(current).ok().map(ChildOf::parent);
    }
    false
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    mut search: Query<(Entity, &mut bevy::text::EditableText), With<HoldingsSearch>>,
) {
    if let Some(generation) = state.xp_request {
        if Some(generation) != owner.play.as_ref().map(|_| owner.generation())
            || owner.phase != Phase::Playing
        {
            state.xp_request = None;
        } else if let Some(play) = &owner.play {
            let store = play.link.store_panel();
            if !store.open || store.browser.search != "XP Boost" {
                state.xp_request = None;
            } else if !store.pending {
                state.xp_request = None;
                if store.feedback.is_none()
                    && store
                        .browser
                        .page
                        .as_ref()
                        .is_some_and(|page| page.products.is_empty())
                {
                    play.link.store_set_open(false);

                    state.xp_unavailable = true;
                    state.projection_dirty = true;
                } else if store.feedback.is_none() && play.link.cyclopedia_character_panel().open {
                    play.link.window_toggle(WINDOW, &[]);
                }
            }
        }
    }
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .map(|play| play.link.cyclopedia_character_with_holdings_input())
        .filter(|(panel, _)| panel.open);
    let changed_session = state.generation != owner.generation();
    if changed_session {
        state.draft = HoldingsDraft::default();
    }
    if panel.is_none() || changed_session {
        if let Some(widgets) = state.widgets.take() {
            if inside(focus.get(), widgets.overlay, &parents) {
                focus.clear();
            }
            commands.entity(widgets.overlay).despawn();
        }
        state.snapshot = None;
        state.projection_dirty = true;
        state.initial_request_pending = false;
        state.pending_filter = None;
        state.generation = owner.generation();
        state.tab = Tab::default();
        state.grid = false;
        state.xp_unavailable = false;
    }
    let Some((mut panel, mut holdings_input)) = panel else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if state.widgets.is_none() {
        state.initial_request_pending = true;
    }
    if state.initial_request_pending
        && panel.selected
        && let Some(intent) = state.tab.intent()
    {
        play.link.cyclopedia_visible_tab(state.tab.feedback_tab());
        state.initial_request_pending = !play.link.cyclopedia_project_initial_read(intent);
        (panel, holdings_input) = play.link.cyclopedia_character_with_holdings_input();
    }
    // A PostUpdate submission still needs the editor and control from this projection.
    if state.pending_filter.is_some() {
        return;
    }
    let language = oteryn_client_ui::localization::current();
    if !state.projection_dirty
        && state.language == Some(language)
        && state.snapshot.as_ref() == Some(&panel)
        && state.holdings_input == holdings_input
    {
        return;
    }
    let Some(serial) = state.serial.checked_add(1) else {
        return;
    };
    state.serial = serial;
    let tab = state.tab;
    let grid = state.grid;
    let control = Control {
        generation: state.generation,
        serial,
        kind: Kind::Close,
    };
    let xp_unavailable = state.xp_unavailable && tab == Tab::General;
    let editor = (tab == Tab::Items).then(|| {
        let confirmed = panel.items.confirmed_edit_generation;
        let new_confirmation = confirmed.is_some()
            && state
                .snapshot
                .as_ref()
                .and_then(|previous| previous.items.confirmed_edit_generation)
                != confirmed;
        let submitted_draft = confirmed == Some(state.draft.edit_generation) && new_confirmation;
        if !changed_session && let Ok((entity, mut editor)) = search.single_mut() {
            // Keep focus and guard edits which Bevy has queued for PostUpdate.
            if submitted_draft && !has_pending_edit(&editor) {
                editor.editor_mut().set_text(&panel.items.search);
                state.draft.text = Some(panel.items.search.clone());
            }
            commands.entity(entity).remove::<ChildOf>();
            entity
        } else {
            if submitted_draft || state.draft.text.is_none() {
                state.draft.text = Some(panel.items.search.clone());
            }
            let draft = state.draft.text.as_deref().unwrap_or_default();
            widgets::holdings_editor(&mut commands, &skins, draft)
        }
    });
    let widgets = state
        .widgets
        .get_or_insert_with(|| widgets::build(&mut commands, &skins, owner.generation()));
    if let Some(content) = widgets.content.take() {
        if focus.get() != editor && inside(focus.get(), content, &parents) {
            focus.clear();
        }
        commands.entity(content).despawn();
    }
    // Row builders compare reply ownership against the tab being rendered.
    let reserved_tab = panel.tab;
    if let FeedbackTab::Character(tab) = tab.feedback_tab() {
        panel.tab = tab;
    }
    widgets.content = Some(widgets::render(
        &mut commands,
        &skins,
        widgets.panel,
        control,
        (tab, grid),
        &panel,
        editor.map(|editor| (editor, holdings_input.1)),
    ));
    panel.tab = reserved_tab;
    if xp_unavailable && let Some(content) = widgets.content {
        widgets::text(
            &mut commands,
            &skins,
            content,
            crate::bevy_shell::gameplay_dialogs::popup::context_caption(
                "XP boosts are unavailable in the current Store catalogue.",
                "Premie PD są niedostępne w bieżącej ofercie sklepu.",
            ),
        );
    }
    state.language = Some(language);
    state.snapshot = Some(panel);
    state.displayed_tab = tab;
    state.projection_dirty = false;
    state.holdings_input = holdings_input;
}
fn perform(
    owner: &HostOwner,
    state: &mut State,
    control: Control,
    widget: Option<&mut super::hud::EquipmentWidget>,
) {
    if control.generation != owner.generation()
        || control.serial != state.serial
        || owner.modal_active()
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.cyclopedia_character_panel();
    if !panel.open
        || state
            .snapshot
            .as_ref()
            .is_some_and(|shown| shown.target != panel.target)
    {
        return;
    }
    if control.kind == Kind::Encyclopedia {
        play.link.window_toggle(WINDOW, &[]);
        play.link.item_catalogue_open();
        return;
    }
    if control.kind == Kind::Close {
        play.link.window_toggle(WINDOW, &[]);
        return;
    }
    let summary_click = control.kind == Kind::Tab(Tab::Items)
        || (control.kind == Kind::Refresh && state.tab == Tab::Items);
    let displayed_summary =
        summary_click && state.snapshot.as_ref().is_some_and(|shown| shown.selected);
    let achievements_tab = Tab::Character(CharacterTab::Achievements);
    let achievement_refresh = control.kind == Kind::Tab(achievements_tab)
        || (control.kind == Kind::Refresh
            && state.displayed_tab == achievements_tab
            && state.tab == achievements_tab);
    let displayed_achievements = state.snapshot.as_ref().filter(|shown| {
        achievement_refresh && shown.selected && shown.achievement_completion.is_some()
    });
    if play.view.gameplay_input_blocked(&play.link)
        || (!panel.selected && !displayed_summary && displayed_achievements.is_none())
    {
        return;
    }
    if let Kind::BadgeFilter(filter) = control.kind
        && state.tab == Tab::Badges
    {
        play.link.cyclopedia_badge_filter(filter);
        return;
    }
    if let Kind::BadgeVisibility(badge) = control.kind {
        play.link
            .cyclopedia_character_request(Intent::SetBadgeVisibility {
                badge,
                public: panel.server_hidden_badges.contains(&badge),
            });
        state.projection_dirty = true;
        return;
    }
    let intent = match control.kind {
        Kind::Tab(tab) => {
            let entering_titles = tab == Tab::Titles && state.tab != Tab::Titles;
            state.initial_request_pending = false;
            state.tab = tab;
            play.link.cyclopedia_visible_tab(tab.feedback_tab());
            if entering_titles {
                play.link.request_own_character_title();
            }
            let Some(intent) = tab.intent() else {
                state.pending_filter = None;
                state.projection_dirty = true;
                return;
            };
            intent
        }
        Kind::HoldingsLayout if state.tab == Tab::Items => {
            state.grid = !state.grid;
            state.projection_dirty = true;
            return;
        }
        Kind::XpBoost if state.tab == Tab::General => {
            let store = play.link.store_panel();
            if store.selected && !store.pending && store.confirmed_purchase.is_none() {
                state.xp_request = Some(owner.generation());
                play.link.store_open_cyclopedia_xp_boost();
            }
            return;
        }
        Kind::Wheel if state.tab == Tab::General => {
            play.link.window_toggle(WINDOW, &[]);
            play.link.open_wheel();
            return;
        }
        Kind::Blessings
            if matches!(
                state.tab,
                Tab::Character(CharacterTab::Defence | CharacterTab::Offence)
            ) =>
        {
            if let Some(widget) = widget {
                widget.blessings = true;
                play.link.window_toggle(WINDOW, &[]);
            }
            return;
        }
        Kind::GallerySource(source) => Intent::GallerySource(source),
        Kind::SpellModifiers if state.tab == Tab::Character(CharacterTab::Offence) => {
            Intent::SpellAugments(AugmentIntent::Refresh)
        }
        Kind::Refresh
            if state.tab == Tab::Character(CharacterTab::Offence) && panel.augments.open =>
        {
            Intent::SpellAugments(AugmentIntent::Refresh)
        }
        Kind::Refresh
            if matches!(
                state.tab,
                Tab::Character(CharacterTab::Appearances) | Tab::Familiars
            ) =>
        {
            Intent::GalleryRefresh
        }
        Kind::Refresh => {
            let Some(intent) = state.tab.intent() else {
                return;
            };
            intent
        }
        Kind::Previous | Kind::Next => {
            if state.tab != state.displayed_tab {
                return;
            }
            let Some(displayed) = &state.snapshot else {
                return;
            };
            let forward = control.kind == Kind::Next;
            let tab = state.displayed_tab;
            let Some(intent) = tab
                .page(forward, displayed)
                .filter(|_| tab != Tab::KillCredits || tab.can_page(forward, displayed))
            else {
                return;
            };
            play.link.cyclopedia_page_request(intent, displayed);
            return;
        }
        Kind::BadgeVisibility(_)
        | Kind::BadgeFilter(_)
        | Kind::Close
        | Kind::XpBoost
        | Kind::Wheel
        | Kind::Blessings
        | Kind::SpellModifiers
        | Kind::HoldingsLayout
        | Kind::Encyclopedia
        | Kind::HoldingsFilter
        | Kind::HoldingsLocation(_) => {
            return;
        }
    };
    if let Some(displayed) = displayed_achievements {
        play.link.cyclopedia_page_request(intent, displayed);
    } else if play.link.cyclopedia_character_request(intent) {
        state.initial_request_pending = false;
    }
    state.projection_dirty = true;
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut history: ResMut<super::cyclopedia_navigation::History>,
    mut widget: Option<ResMut<super::hud::EquipmentWidget>>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        if matches!(
            control.kind,
            Kind::HoldingsFilter | Kind::HoldingsLocation(_)
        ) {
            state.pending_filter = Some((*control, event.entity));
        } else {
            perform(&owner, &mut state, *control, widget.as_deref_mut());
            if control.kind == Kind::Encyclopedia
                && let Some(play) = &owner.play
                && !play.link.cyclopedia_character_panel().open
                && play.link.inspection_panel().catalogue_open
            {
                use super::cyclopedia_navigation::Subject;
                history.visit(control.generation, Subject::Character, Subject::Items);
            }
        }
    }
}
fn finish_filter(
    guard: ModalGuard,
    search: Query<(Entity, &bevy::text::EditableText), With<HoldingsSearch>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let Some((control, source)) = state.pending_filter.take() else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.cyclopedia_character_panel();
    if control.generation != owner.generation()
        || control.serial != state.serial
        || owner.modal_active()
        || !panel.open
        || state.tab != Tab::Items
        || !panel.holdings_selected
        || panel.target.is_some()
        || !guard.allows(source)
    {
        return;
    }
    let Ok((field, search)) = search.single() else {
        return;
    };
    if !guard.allows(field) {
        return;
    }
    if has_pending_edit(search) {
        state.pending_filter = Some((control, source));
        return;
    }
    let location = if let Kind::HoldingsLocation(location) = control.kind {
        location
    } else {
        play.link.cyclopedia_holdings_input().1
    };
    state.draft.observe(search);
    let draft = state.draft.text.as_deref().unwrap_or_default();
    if play
        .link
        .cyclopedia_submit_holdings(draft, location, state.draft.edit_generation)
    {
        state.projection_dirty = true;
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    focus: Res<InputFocus>,
    search: Query<Entity, With<HoldingsSearch>>,
) {
    let Some(panel) = state.widgets.as_ref().map(|widgets| widgets.panel) else {
        events.clear();
        return;
    };
    if !guard.allows(panel) {
        events.clear();
        return;
    }
    for event in events.read() {
        if event.state != bevy::input::ButtonState::Pressed || event.repeat {
            continue;
        }
        if event.key_code == KeyCode::Escape {
            let control = Control {
                generation: state.generation,
                serial: state.serial,
                kind: Kind::Close,
            };
            perform(&owner, &mut state, control, None);
        } else if matches!(event.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
            && state.tab == Tab::Items
            && focus.get().is_some_and(|field| search.contains(field))
        {
            let control = Control {
                generation: state.generation,
                serial: state.serial,
                kind: Kind::HoldingsFilter,
            };
            state.pending_filter = Some((control, focus.get().unwrap_or(panel)));
        }
    }
}
