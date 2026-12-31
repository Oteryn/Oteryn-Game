//! Character Cyclopedia over the retained capability-199 owner and confirmed rows.
mod achievements;
pub mod artwork;
mod draw;
mod hints;
mod holdings;
mod inspect;
mod purchases;
mod rows;
mod side;
mod stats;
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
use oteryn_client_ui::account_achievements::AchievementSort;
use oteryn_client_ui::cyclopedia_character::{
    AugmentIntent, BadgeFilter, CyclopediaCharacterPanel, FeedbackTab, Intent,
};
const WINDOW: &str = "0199-cyclopedia-character-open";
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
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
    pub const ALL: [Self; 14] = [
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
pub struct Control {
    generation: u64,
    serial: u64,
    pub kind: Kind,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Opens or closes a group of the category column.
    Group(Group),
    /// Shows the outfit in place of the equipment, or the equipment again.
    Outfit,
    /// Toggles the public visibility of one of the player's own earned badges.
    BadgeVisibility(u8),
    BadgeFilter(BadgeFilter),
    /// Orders the achievements on the page.
    AchievementSort(AchievementSort),
    Wheel,
    XpBoost,
    Blessings,
    SpellModifiers,
    GallerySource(Option<oteryn_client_runtime::cyclopedia_character::gallery::owned::Source>),
    HoldingsLayout,
    HoldingsFilter,
    HoldingsLocation(Location),
    Tab(Tab),
    Refresh,
    Previous,
    Next,
    Close,
}
/// A category with subcategories; one is open at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    General,
    Battle,
    Appearances,
    /// None is open.
    Closed,
}
impl Group {
    pub fn of(tab: Tab) -> Self {
        match tab {
            Tab::General
            | Tab::Badges
            | Tab::Character(
                CharacterTab::GeneralStats
                | CharacterTab::Offence
                | CharacterTab::Defence
                | CharacterTab::Misc,
            ) => Self::General,
            Tab::KillCredits
            | Tab::Character(CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills) => {
                Self::Battle
            }
            Tab::Familiars | Tab::Character(CharacterTab::Appearances) => Self::Appearances,
            Tab::Items
            | Tab::Titles
            | Tab::Character(
                CharacterTab::Achievements | CharacterTab::StoreSummary | CharacterTab::Inspection,
            ) => Self::Closed,
        }
    }
}
#[derive(Component)]
pub struct HoldingsSearch;

/// The places of the item summary, in the order of their check boxes and of a row's quantities.
type Places = [bool; 4];
/// `selectItems` of the reference opens the summary with the inventory alone.
const INVENTORY: Places = [true, false, false, false];
/// The server filters by one place or by none; the rows of several places are added up here.
fn server_place(places: Places) -> Option<Location> {
    let mut checked = holdings::PLACES
        .into_iter()
        .zip(places)
        .filter_map(|(place, checked)| checked.then_some(place));
    checked.next().filter(|_| checked.next().is_none())
}
/// A change of the check boxes or of the search whose answer is still on its way.
#[derive(Clone, Copy)]
struct Asked {
    edit_generation: u64,
    places: Places,
    /// The refusal known before the question.
    refused: Option<u64>,
}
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
    group: Group,
    outfit: bool,
    achievement_sort: AchievementSort,
    /// The places whose amounts the rows add up.
    places: Places,
    asked: Option<Asked>,
    /// The search text sent last; another text in the field is sent by itself.
    submitted: String,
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
    crate::bevy_shell::pending_text::editing(editor)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, SystemSet)]
pub struct Projection;

pub fn install(app: &mut App) {
    artwork::install(app);
    app.init_resource::<super::cyclopedia_navigation::CharmPage>()
        .init_resource::<super::cyclopedia_navigation::History>()
        .add_systems(Last, super::cyclopedia_navigation::update_history)
        .add_systems(Update, super::cyclopedia_frame::balances)
        .add_systems(
            Update,
            super::cyclopedia_frame::escape.after(crate::bevy_shell::input::RouteInput),
        )
        .add_systems(PostUpdate, super::cyclopedia_navigation::strip_feedback)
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
    (mut focus, icons): (ResMut<InputFocus>, Option<Res<super::art::LocalIcons>>),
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
        state.group = Group::default();
        state.outfit = false;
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
        state.places = INVENTORY;
        state.asked = None;
        state.submitted.clear();
        state.draft.text = Some(String::new());
    }
    if state.initial_request_pending
        && panel.selected
        && let Some(intent) = state.tab.intent()
    {
        play.link.cyclopedia_visible_tab(state.tab.feedback_tab());
        state.initial_request_pending = !play.link.cyclopedia_project_initial_read(intent);
        (panel, holdings_input) = play.link.cyclopedia_character_with_holdings_input();
    }
    if let Some(asked) = state.asked {
        if panel.items.confirmed_edit_generation == Some(asked.edit_generation) {
            state.places = asked.places;
            state.asked = None;
            state.projection_dirty = true;
        } else if panel.items.refused_request.is_some()
            && panel.items.refused_request != asked.refused
        {
            state.asked = None;
            state.projection_dirty = true;
        }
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
    let (group, outfit) = (state.group, state.outfit);
    let achievement_sort = state.achievement_sort;
    let own_holdings = panel.holdings_selected && panel.target.is_none();
    let counted = if own_holdings {
        state.places
    } else {
        [true; 4]
    };
    let checked = state.asked.map_or(counted, |asked| asked.places);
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
                state.submitted.clone_from(&panel.items.search);
            }
            commands.entity(entity).remove::<ChildOf>();
            entity
        } else {
            if submitted_draft || state.draft.text.is_none() {
                state.draft.text = Some(panel.items.search.clone());
            }
            let draft = state.draft.text.clone().unwrap_or_default();
            state.submitted.clone_from(&draft);
            holdings::editor(&mut commands, &skins, &draft)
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
    let facts = stats::Facts::read(&play.link, &panel);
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
        &panel,
        &widgets::Scene {
            tab,
            grid,
            group,
            outfit,
            achievement_sort,
            checked,
            counted,
            facts: &facts,
            icons: icons.as_deref(),
            editor,
            notice: xp_unavailable.then(|| {
                widgets::localized(
                    "XP boosts are unavailable in the current Store catalogue.",
                    "Premie PD są niedostępne w bieżącej ofercie sklepu.",
                )
            }),
        },
    ));
    panel.tab = reserved_tab;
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
    widget: Option<&mut super::shared::EquipmentWidget>,
) {
    if control.generation != owner.generation()
        || control.serial != state.serial
        || owner.input_locked()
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
    match control.kind {
        Kind::Close => {
            play.link.window_toggle(WINDOW, &[]);
            return;
        }
        Kind::Group(group) => {
            state.group = if state.group == group {
                Group::Closed
            } else {
                group
            };
            state.projection_dirty = true;
            return;
        }
        Kind::Outfit => {
            state.outfit = !state.outfit;
            state.projection_dirty = true;
            return;
        }
        Kind::AchievementSort(sort) => {
            state.achievement_sort = sort;
            state.projection_dirty = true;
            return;
        }
        _ => {}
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
            state.group = Group::of(tab);
            play.link.cyclopedia_visible_tab(tab.feedback_tab());
            if entering_titles {
                play.link.request_own_character_title();
            }
            if tab == Tab::Items
                && panel.selected
                && panel.holdings_selected
                && panel.target.is_none()
            {
                let search = state.draft.text.clone().unwrap_or_default();
                let places = state.asked.map_or(state.places, |asked| asked.places);
                submit_holdings(play, state, search, places);
                return;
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
        Kind::Wheel
            if matches!(
                state.tab,
                Tab::General | Tab::Character(CharacterTab::Inspection)
            ) =>
        {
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
        | Kind::Group(_)
        | Kind::Outfit
        | Kind::AchievementSort(_)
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
    mut widget: Option<ResMut<super::shared::EquipmentWidget>>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        perform(&owner, &mut state, *control, widget.as_deref_mut());
    }
}
/// A check box of the item summary was switched.
fn place_switched(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    controls: Query<&Control>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    if guard.allows(event.source)
        && let Ok(control) = controls.get(event.source)
    {
        // The search field may still hold edits that Bevy applies in PostUpdate.
        state.pending_filter = Some((*control, event.source));
    }
}
/// Asks for the summary of `places`, or changes the shown places where the rows already do.
fn submit_holdings(
    play: &super::super::owner::ActivePlay,
    state: &mut State,
    search: String,
    places: Places,
) {
    let refused = play.link.cyclopedia_character_panel().items.refused_request;
    state.draft.edit_generation = state.draft.edit_generation.wrapping_add(1);
    let edit_generation = state.draft.edit_generation;
    if play
        .link
        .cyclopedia_submit_holdings(&search, server_place(places), edit_generation)
    {
        state.asked = Some(Asked {
            edit_generation,
            places,
            refused,
        });
    }
    state.submitted = search;
    state.projection_dirty = true;
}
/// Sends the search as the player types, and the check boxes with the text of the field.
fn finish_filter(
    guard: ModalGuard,
    search: Query<(Entity, &bevy::text::EditableText), With<HoldingsSearch>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let pending = state.pending_filter.take();
    let Some(play) = &owner.play else {
        return;
    };
    let Ok((field, search)) = search.single() else {
        return;
    };
    let panel = play.link.cyclopedia_character_panel();
    if state.generation != owner.generation()
        || pending.is_some_and(|(control, source)| {
            control.generation != owner.generation()
                || control.serial != state.serial
                || !guard.allows(source)
        })
        || owner.input_locked()
        || !panel.open
        || state.tab != Tab::Items
        || !panel.holdings_selected
        || panel.target.is_some()
        || !guard.allows(field)
    {
        return;
    }
    if has_pending_edit(search) {
        state.pending_filter = pending;
        return;
    }
    let text = search.value().to_string();
    let shown = state.asked.map_or(state.places, |asked| asked.places);
    let Some((control, _)) = pending else {
        if text != state.submitted && panel.items.pending_offset.is_none() {
            state.draft.observe(search);
            submit_holdings(play, &mut state, text, shown);
        }
        return;
    };
    state.draft.observe(search);
    let mut places = shown;
    if let Kind::HoldingsLocation(place) = control.kind {
        places[place as usize] = !places[place as usize];
        // Another set of several places holds the same rows of the server.
        if panel.items.page.is_some()
            && (text.clone(), server_place(places)) == play.link.cyclopedia_holdings_input()
        {
            if let Some(asked) = &mut state.asked {
                asked.places = places;
            } else {
                state.places = places;
            }
            state.projection_dirty = true;
            return;
        }
    }
    submit_holdings(play, &mut state, text, places);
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
