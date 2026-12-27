//! Memorial artwork and source dialogue shortcuts never grant an outfit locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemorialAction {
    Golden,
    Tokens,
    Previous,
    Next,
    Gender,
    Addons,
    Ask,
    Yes,
    No,
    Armour,
    Boots,
    Helmet,
}
#[derive(Debug, Clone, Copy)]
pub struct MemorialEntry {
    pub key: &'static str,
    pub label: &'static str,
    pub npc: &'static str,
    pub male: u32,
    pub female: u32,
    pub phrase: &'static str,
    pub instructions: &'static str,
}
type Text = &'static str;
type Offer = (Text, Text, Text, u32, u32, Text, Text);
struct Memorial {
    golden: [MemorialEntry; 3],
    tokens: [MemorialEntry; 4],
    replies: [Text; 5],
}

static MEMORIAL: std::sync::LazyLock<Memorial> = std::sync::LazyLock::new(|| {
    let (golden, tokens, replies): ([Offer; 3], [Offer; 4], [Text; 5]) =
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/cosmetics/outfits/memorial-offers.json"
        )))
        .unwrap_or_else(|error| unreachable!("Invalid memorial offers: {error}"));
    let entry = |(key, label, npc, male, female, phrase, instructions)| MemorialEntry {
        key,
        label,
        npc,
        male,
        female,
        phrase,
        instructions,
    };
    Memorial {
        golden: golden.map(entry),
        tokens: tokens.map(entry),
        replies,
    }
});

#[test]
fn memorial_offers_load() {
    for offer in MEMORIAL.golden.iter().chain(&MEMORIAL.tokens) {
        assert!(offer.key.starts_with("oteryn:outfit."));
        assert!(offer.male > 0 && offer.female > 0);
        assert!(!offer.npc.is_empty() && !offer.phrase.is_empty());
    }
    assert!(MEMORIAL.replies.iter().all(|reply| !reply.is_empty()));
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemorialPanel {
    pub open: bool,
    pub requested: bool,
    pub watching: bool,
    pub tokens: bool,
    pub selected: usize,
    pub female: bool,
    pub addons: u8,
}
impl MemorialPanel {
    fn entries(&self) -> &'static [MemorialEntry] {
        if self.tokens {
            &MEMORIAL.tokens
        } else {
            &MEMORIAL.golden
        }
    }
    pub fn offer(&self) -> &'static MemorialEntry {
        &self.entries()[self.selected % self.entries().len()]
    }
    pub fn look(&self) -> u32 {
        let offer = self.offer();
        if self.female {
            offer.female
        } else {
            offer.male
        }
    }
    pub fn navigate(&mut self, action: MemorialAction) {
        match action {
            MemorialAction::Golden => {
                self.tokens = false;
                self.selected = 0
            }
            MemorialAction::Tokens => {
                self.tokens = true;
                self.selected = 0
            }
            MemorialAction::Previous => {
                self.selected = (self.selected + self.entries().len() - 1) % self.entries().len()
            }
            MemorialAction::Next => self.selected = (self.selected + 1) % self.entries().len(),
            MemorialAction::Gender => self.female = !self.female,
            MemorialAction::Addons => self.addons = (self.addons + 1) % 4,
            _ => {}
        }
    }
    pub fn phrase(&self, action: MemorialAction) -> Option<&'static str> {
        let [yes, no, armour, boots, helmet] = MEMORIAL.replies;
        match action {
            MemorialAction::Ask => Some(self.offer().phrase),
            MemorialAction::Yes => Some(yes),
            MemorialAction::No => Some(no),
            MemorialAction::Armour if !self.tokens => Some(armour),
            MemorialAction::Boots if !self.tokens => Some(boots),
            MemorialAction::Helmet if !self.tokens => Some(helmet),
            _ => None,
        }
    }
    pub fn text(&self) -> String {
        let offer = self.offer();
        format!(
            "{}\r\n{} | {} | addons {} (preview only)\r\nTalk to {} in the world first.\r\n{}\r\nYes/No reply to the current NPC question. The server checks costs, prerequisites and inventory capacity.",
            if self.tokens {
                "Token exchange"
            } else {
                "Golden outfits"
            },
            offer.label,
            if self.female { "Female" } else { "Male" },
            self.addons,
            offer.npc,
            offer.instructions
        )
    }
}
