//! The articles of the Compendium, written in `articles.*.txt`.
//!
//! `== Category | Group` begins a group, `= Title` an article. Under it `# ` is a heading, `- ` a
//! list item, `@key` a picture, `> Page | Caption` a button that opens a web page, `!` the notices
//! of the server, and any other line a paragraph.
use crate::web_links::WebLink;
use oteryn_client_ui::localization::{Language, tr};
use std::sync::LazyLock;

/// The categories in their order, each with its picture. The last one holds the published news.
/// Support has no button picture: it shows a question mark.
pub const CATEGORIES: [(&str, &str); 6] = [
    ("Major Updates", "control-forge"),
    ("Player Guide", "control-player-guide"),
    ("Client Features", "control-options"),
    ("Useful Info", "control-cyclopedia"),
    ("Support", ""),
    ("News", "control-compendium"),
];
pub const NEWS: usize = CATEGORIES.len() - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Text(&'static str),
    Heading(&'static str),
    Item(&'static str),
    Picture(&'static str),
    Link(WebLink, &'static str),
    Notices,
}

#[derive(Debug)]
pub struct Article {
    pub category: usize,
    /// The heading over the article in the list, empty for an article that stands alone.
    pub group: &'static str,
    pub title: &'static str,
    pub blocks: Vec<Block>,
}

static ENGLISH: LazyLock<Vec<Article>> = LazyLock::new(|| parse(include_str!("articles.en.txt")));
static POLISH: LazyLock<Vec<Article>> = LazyLock::new(|| parse(include_str!("articles.pl.txt")));

pub fn articles(language: Language) -> &'static [Article] {
    if language == Language::Pl {
        &POLISH
    } else {
        &ENGLISH
    }
}

/// The player's words for a text of the articles; the languages without a file of their own take
/// what the catalogue knows.
pub fn words(text: &'static str) -> &'static str {
    tr(text)
}

fn page(name: &str) -> Option<WebLink> {
    match name {
        "CoinHistory" => Some(WebLink::CoinHistory),
        "CoinTransfer" => Some(WebLink::CoinTransfer),
        "SupportTickets" => Some(WebLink::SupportTickets),
        "CookiePolicy" => Some(WebLink::CookiePolicy),
        _ => None,
    }
}

fn block(line: &'static str) -> Option<Block> {
    if line == "!" {
        return Some(Block::Notices);
    }
    if let Some(text) = line.strip_prefix("# ") {
        return Some(Block::Heading(text));
    }
    if let Some(text) = line.strip_prefix("- ") {
        return Some(Block::Item(text));
    }
    if let Some(key) = line.strip_prefix('@') {
        return Some(Block::Picture(key));
    }
    if let Some(link) = line.strip_prefix("> ") {
        let (name, caption) = link.split_once(" | ")?;
        return page(name).map(|page| Block::Link(page, caption));
    }
    Some(Block::Text(line))
}

fn parse(text: &'static str) -> Vec<Article> {
    let mut articles: Vec<Article> = Vec::new();
    let (mut category, mut group) = (0, "");
    for line in text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
    {
        if let Some(heading) = line.strip_prefix("== ") {
            let (name, rest) = heading.split_once('|').unwrap_or((heading, ""));
            category = CATEGORIES
                .iter()
                .position(|(known, _)| *known == name.trim())
                .unwrap_or_default();
            group = rest.trim();
        } else if let Some(title) = line.strip_prefix("= ") {
            articles.push(Article {
                category,
                group,
                title,
                blocks: Vec::new(),
            });
        } else if let (Some(article), Some(block)) = (articles.last_mut(), block(line)) {
            article.blocks.push(block);
        }
    }
    articles
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a block is, without its words.
    fn kind(block: &Block) -> String {
        match block {
            Block::Text(_) => "text".into(),
            Block::Heading(_) => "heading".into(),
            Block::Item(_) => "item".into(),
            Block::Picture(key) => format!("picture {key}"),
            Block::Link(link, _) => format!("link {link:?}"),
            Block::Notices => "notices".into(),
        }
    }

    #[test]
    fn both_languages_have_the_same_articles_and_every_line_is_read() {
        let (english, polish) = (articles(Language::En), articles(Language::Pl));
        assert_eq!(english.len(), polish.len());
        for (one, other) in english.iter().zip(polish) {
            assert_eq!(one.category, other.category, "{}", one.title);
            assert_eq!(one.group.is_empty(), other.group.is_empty());
            assert!(!one.blocks.is_empty(), "{} is empty", one.title);
            assert_eq!(
                one.blocks.iter().map(kind).collect::<Vec<_>>(),
                other.blocks.iter().map(kind).collect::<Vec<_>>(),
                "{}",
                one.title
            );
        }
        for (text, articles) in [
            (include_str!("articles.en.txt"), english),
            (include_str!("articles.pl.txt"), polish),
        ] {
            let lines = text
                .lines()
                .filter(|line| !line.is_empty() && !line.starts_with("=="))
                .count();
            let read: usize = articles.iter().map(|one| 1 + one.blocks.len()).sum();
            assert_eq!(read, lines, "a line of the articles was not understood");
            for heading in text.lines().filter_map(|line| line.strip_prefix("== ")) {
                assert!(
                    CATEGORIES[..NEWS]
                        .iter()
                        .any(|(name, _)| heading.starts_with(name)),
                    "{heading}"
                );
            }
        }
        for category in 0..NEWS {
            assert!(english.iter().any(|one| one.category == category));
        }
    }
}
