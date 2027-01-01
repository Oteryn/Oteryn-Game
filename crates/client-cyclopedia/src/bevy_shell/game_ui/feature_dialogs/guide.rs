//! The Compendium as in Tibia: the categories in a row on top, the tree of their articles on the
//! left and the chosen article on the right. What was chosen lasts for the session.
use super::super::parts::{self, LocalPicture, Picture};
use super::*;
use crate::{
    bevy_shell::{gameplay_dialogs::popup::context_caption as localized, ui::sheet},
    web_links::WebLink,
};
use bevy::{
    input_focus::tab_navigation::TabIndex,
    picking::hover::Hovered,
    ui_widgets::{Button, ScrollArea},
};
use oteryn_client_ui::{
    localization::{Language, current},
    tutorial_notices::{GuideProgress, NoticePanel},
};
use oteryn_client_ui_bevy as source;

mod articles;
use articles::{Block, CATEGORIES, NEWS, articles, words};

/// The articles whose reading the server keeps for the character, in the order of its marks.
const SAVED: [&str; 12] = [
    "Movement",
    "Combat",
    "Inventory",
    "Quests and help",
    "Daily rewards",
    "Outfit editor",
    "Event calendar",
    "Support tickets",
    "Weapon Proficiency",
    "Battle List",
    "The Store",
    "Bug Reporting",
];

/// The server's mark of an article, 0 for one it does not know.
fn mark(index: usize) -> u16 {
    articles(Language::En)
        .get(index)
        .and_then(|article| SAVED.iter().position(|saved| *saved == article.title))
        .map_or(0, |bit| 1 << bit)
}

/// The marks of the articles the character may read and has not read yet.
fn unread(progress: &GuideProgress) -> u16 {
    if progress.selected {
        progress.unlocked & !progress.read
    } else {
        0
    }
}

const QUESTION: LocalPicture = LocalPicture::whole("images/icon-questionmark.png", 8, 21);

/// What the right side shows, line by line.
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Title(String),
    Heading(String),
    Text(String),
    Item(String),
    Picture(&'static str),
    Link(WebLink, String),
}

#[derive(Resource)]
pub struct State {
    generation: u64,
    category: usize,
    article: Option<usize>,
    /// The groups whose articles the list shows, each by its first article.
    open: Vec<usize>,
    /// The category, the language and the unread articles of the list on the screen.
    list: Option<(usize, Language, u16)>,
    /// The article on the screen.
    shown: Option<(usize, Option<usize>)>,
    page: Vec<Part>,
}
impl Default for State {
    fn default() -> Self {
        let mut state = Self {
            generation: 0,
            category: 0,
            article: None,
            open: Vec::new(),
            list: None,
            shown: None,
            page: Vec::new(),
        };
        state.show_category(0);
        state
    }
}
impl State {
    /// Another character begins at the first article again.
    fn session(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.show_category(0);
        }
    }
    /// A category opens on its first article.
    fn show_category(&mut self, category: usize) {
        self.category = category;
        self.article = articles(Language::En)
            .iter()
            .position(|article| article.category == category);
        self.open = self.article.into_iter().collect();
    }
    /// An open group closes; a closed one opens on its first article.
    fn turn_group(&mut self, first: usize) {
        if self.open.contains(&first) {
            self.open.retain(|open| *open != first);
        } else {
            self.open.push(first);
            self.article = Some(first);
        }
    }
}

#[derive(Component)]
pub(super) struct ArticleList;
/// The side with the text of the chosen article.
#[derive(Component)]
pub struct ArticlePage;
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browse {
    Category(usize),
    Group(usize),
    Article(usize),
    Link(WebLink),
}
/// Shows its node while the group is open, or while it is closed.
#[derive(Component)]
pub(super) struct WhileGroup {
    first: usize,
    open: bool,
}

pub fn browse(
    event: On<Activate>,
    controls: Query<&Browse>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity)
        || !owner
            .play
            .as_ref()
            .is_some_and(|play| !play.link.server_modal_active() && play.link.notices_panel().open)
    {
        return;
    }
    state.session(owner.generation());
    match controls.get(event.entity) {
        Ok(Browse::Category(category)) => state.show_category(*category),
        Ok(Browse::Group(first)) => state.turn_group(*first),
        Ok(Browse::Article(index)) => state.article = Some(*index),
        Ok(Browse::Link(link)) => owner.open_web_link(*link),
        Err(_) => {}
    }
}

/// The published entries, each under its own heading, and the events of today and tomorrow.
fn news(owner: &HostOwner) -> Vec<Part> {
    let mut parts = vec![Part::Title(words("News").to_owned())];
    let entries = owner.bulletin.entries();
    if entries.is_empty() {
        parts.push(Part::Text(
            localized("No news published.", "Brak aktualności.").to_owned(),
        ));
    }
    for entry in entries {
        parts.push(Part::Heading(entry.title.clone()));
        parts.extend(paragraphs(&entry.body));
    }
    let days = [
        localized("Today", "Dzisiaj"),
        localized("Tomorrow", "Jutro"),
    ];
    let coming = owner.bulletin.coming_days(std::time::SystemTime::now());
    for (name, (date, events)) in days.into_iter().zip(coming) {
        parts.push(Part::Heading(format!("{name} ({date})")));
        if events.is_empty() {
            let none = localized("No events published.", "Brak zaplanowanych wydarzeń.");
            parts.push(Part::Text(none.to_owned()));
        }
        for event in events {
            parts.push(Part::Item(format!("{}: {}", event.title, event.body)));
        }
    }
    parts
}

fn paragraphs(text: &str) -> impl Iterator<Item = Part> + '_ {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| Part::Text(line.to_owned()))
}

fn page(state: &State, owner: &HostOwner, notices: &NoticePanel) -> Vec<Part> {
    if state.category == NEWS {
        return news(owner);
    }
    let Some(article) = state
        .article
        .and_then(|index| articles(current()).get(index))
    else {
        return Vec::new();
    };
    let mut parts = vec![Part::Title(words(article.title).to_owned())];
    for block in &article.blocks {
        match *block {
            Block::Text(text) => parts.push(Part::Text(words(text).to_owned())),
            Block::Heading(text) => parts.push(Part::Heading(words(text).to_owned())),
            Block::Item(text) => parts.push(Part::Item(words(text).to_owned())),
            Block::Picture(key) => parts.push(Part::Picture(key)),
            Block::Link(link, caption) => parts.push(Part::Link(link, words(caption).to_owned())),
            Block::Notices => {
                let text = oteryn_client_ui::tutorial_notices::panel_text(notices);
                parts.extend(paragraphs(&text));
            }
        }
    }
    parts
}

/// Draws the list and the article anew when they are not the ones on the screen.
pub(super) fn project(
    mut commands: Commands,
    skins: Res<Skins>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    lists: Query<Entity, With<ArticleList>>,
    mut pages: Query<(Entity, &mut ScrollPosition), With<ArticlePage>>,
) {
    state.session(owner.generation());
    let Some(notices) = owner
        .play
        .as_ref()
        .map(|play| play.link.notices_panel())
        .filter(|panel| panel.open)
    else {
        return;
    };
    let (Ok(list), Ok((target, mut scroll))) = (lists.single(), pages.single_mut()) else {
        return;
    };
    let unread = unread(&notices.guide);
    let wanted = (state.category, current(), unread);
    if state.list != Some(wanted) {
        state.list = Some(wanted);
        commands.entity(list).despawn_related::<Children>();
        draw_list(&mut commands, &skins, list, &state, unread);
    }
    let shown = Some((state.category, state.article));
    if state.shown != shown {
        state.shown = shown;
        *scroll = ScrollPosition::default();
    }
    // The server keeps the article the player has open as read.
    let read = state.article.map_or(0, mark) & unread;
    if read != 0
        && !notices.guide.failed
        && let Some(play) = &owner.play
    {
        play.link.guide_request(read);
    }
    let page = page(&state, &owner, &notices);
    if state.page != page {
        commands.entity(target).despawn_related::<Children>();
        for part in &page {
            draw_part(&mut commands, &skins, target, part);
        }
        state.page = page;
    }
}

/// Marks the chosen category and article and folds the closed groups.
pub(super) fn project_tree(
    mut commands: Commands,
    state: Res<State>,
    buttons: Query<(Entity, &Browse, Has<Checked>)>,
    mut folded: Query<(&WhileGroup, &mut Node)>,
) {
    for (entity, browse, checked) in &buttons {
        let chosen = match browse {
            Browse::Category(category) => *category == state.category,
            Browse::Article(index) => state.article == Some(*index),
            Browse::Group(_) | Browse::Link(_) => false,
        };
        if chosen == checked {
            continue;
        }
        let row = matches!(browse, Browse::Article(_));
        if chosen {
            commands.entity(entity).try_insert(Checked);
        } else {
            commands.entity(entity).try_remove::<Checked>();
        }
        if row {
            let look = if chosen {
                "guide.row.chosen"
            } else {
                "guide.row"
            };
            commands.entity(entity).try_insert(sheet::background(look));
        }
    }
    for (group, mut node) in &mut folded {
        let display = if state.open.contains(&group.first) == group.open {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}

fn draw_list(commands: &mut Commands, skins: &Skins, list: Entity, state: &State, unread: u16) {
    let mut group: Option<(&str, usize)> = None;
    for (index, article) in articles(current()).iter().enumerate() {
        if article.category != state.category {
            continue;
        }
        if article.group.is_empty() {
            group = None;
        } else if group.is_none_or(|(name, _)| name != article.group) {
            group = Some((article.group, index));
            let heading = row(commands, skins, list, "guide.group", words(article.group));
            commands.entity(heading).try_insert(Browse::Group(index));
            for open in [true, false] {
                let holder = commands
                    .spawn((
                        WhileGroup { first: index, open },
                        sheet::named("guide.arrow"),
                        Pickable::IGNORE,
                        ChildOf(heading),
                    ))
                    .id();
                parts::arrow(commands, holder, !open);
            }
        }
        let title = words(article.title);
        let caption = if mark(index) & unread != 0 {
            format!("{} · {title}", localized("New", "Nowe"))
        } else {
            title.to_owned()
        };
        let entry = row(commands, skins, list, "guide.row", &caption);
        commands.entity(entry).try_insert(Browse::Article(index));
        if let Some((_, first)) = group {
            commands
                .entity(entry)
                .try_insert(WhileGroup { first, open: true });
        }
    }
}

fn row(
    commands: &mut Commands,
    skins: &Skins,
    list: Entity,
    look: &'static str,
    caption: &str,
) -> Entity {
    let row = commands
        .spawn((
            Button,
            Hovered::default(),
            TabIndex(0),
            sheet::named(look),
            sheet::background(look),
            ChildOf(list),
        ))
        .observe(browse)
        .id();
    commands
        .spawn((
            source::text(caption, source::font(skins.font.clone(), false)),
            sheet::named("guide.row.caption"),
            ChildOf(row),
        ))
        .try_insert((TextLayout::default(), sheet::text_color(look)));
    row
}

fn draw_part(commands: &mut Commands, skins: &Skins, page: Entity, part: &Part) {
    let (look, text) = match part {
        Part::Title(text) => ("guide.title", text),
        Part::Heading(text) => ("guide.heading", text),
        Part::Text(text) => ("guide.text", text),
        Part::Item(text) => {
            let line = commands
                .spawn((sheet::named("guide.item"), Pickable::IGNORE, ChildOf(page)))
                .id();
            commands.spawn((
                sheet::named("guide.item.dot"),
                sheet::background("guide.item.dot"),
                Pickable::IGNORE,
                ChildOf(line),
            ));
            write(commands, skins, line, "guide.item.text", text);
            return;
        }
        Part::Picture(key) => {
            let holder = commands
                .spawn((
                    sheet::named("guide.picture"),
                    Pickable::IGNORE,
                    ChildOf(page),
                ))
                .id();
            parts::picture(commands, skins, holder, &Picture::Art(key, ""), 22.);
            return;
        }
        Part::Link(link, caption) => {
            let button = commands
                .spawn((
                    source::button(skins.buttons.clone(), 180.),
                    Browse::Link(*link),
                    ChildOf(page),
                ))
                .observe(browse)
                .id();
            commands.spawn((
                source::button_caption(caption, skins.font.clone()),
                ChildOf(button),
            ));
            return;
        }
    };
    write(commands, skins, page, look, text);
}

fn write(commands: &mut Commands, skins: &Skins, parent: Entity, look: &'static str, text: &str) {
    commands
        .spawn((
            source::text(text, source::font(skins.font.clone(), false)),
            sheet::named(look),
            ChildOf(parent),
        ))
        .try_insert((TextLayout::default(), sheet::text_color(look)));
}

/// Builds the window's inside: the categories, and under them the empty list and page.
pub fn setup(commands: &mut Commands, skins: &Skins, window: Entity) {
    let top = commands
        .spawn((sheet::named("guide.categories"), ChildOf(window)))
        .id();
    for (index, (title, picture)) in CATEGORIES.into_iter().enumerate() {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 140.),
                Browse::Category(index),
                ChildOf(top),
            ))
            .try_insert(sheet::named("guide.category"))
            .observe(browse)
            .id();
        let picture = if picture.is_empty() {
            Picture::Local(QUESTION, Box::new(Picture::Unknown))
        } else {
            Picture::Art(picture, "")
        };
        parts::picture(commands, skins, button, &picture, 22.);
        commands.spawn((
            source::button_caption(words(title), skins.font.clone()),
            ChildOf(button),
        ));
    }
    let columns = commands
        .spawn((sheet::named("guide.columns"), ChildOf(window)))
        .id();
    commands.spawn((
        ScrollArea,
        ArticleList,
        sheet::named("guide.list"),
        sheet::background("guide.list"),
        sheet::border_color("guide.list"),
        ChildOf(columns),
    ));
    commands.spawn((
        ScrollArea,
        ArticlePage,
        sheet::named("guide.article"),
        sheet::background("guide.article"),
        sheet::border_color("guide.article"),
        ChildOf(columns),
    ));
}

#[cfg(test)]
#[path = "guide/tests.rs"]
mod tests;
