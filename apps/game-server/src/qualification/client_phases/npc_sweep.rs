//! Real node NPC content sweep. Select explicitly with NODE_BOOT_E2E_ONLY=npc_sweep.
//! Batch over key-sorted live placements and classify unplaced definitions separately.
//! Placement owner: crates/gameplay/entities/src/carrier/npc_actor.rs:346.
//! Reply oracles: crates/gameplay/content/src/content/npc_catalogue/replies.rs:56 and
//! crates/gameplay/npc/src/quest_greetings.rs:142.
//! Shop projection and charge: crates/gameplay/npc/src/npc_command.rs:117 and
//! crates/gameplay/durability/src/durability/npc_trade.rs:843.
//! Travel: crates/gameplay/dispatch-npc/src/gameplay_transport/paid_travel.rs:150.
//! Blessings and promotion: crates/gameplay/content/src/content/blessing_catalogue.rs:26 and
//! crates/gameplay/progression/src/promotion.rs:6.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef, client_runtime::npc_shop};
use oteryn_gameplay_content::content::{
    blessing_catalogue::BlessingCatalogue,
    npc_catalogue::{
        quest_access, quest_shops, shop_hours, subtype_trades, travel as travel_catalogue,
    },
};
use oteryn_gameplay_entities::rashid_schedule::server_save_weekday_and_hour;
use oteryn_gameplay_npc::npc_talk::{NpcTalkBook, TalkNpc, talk as book_talk};
use oteryn_protocol_oteryn::npc_service::{
    self as wire, NpcConversation, NpcConversationState, NpcIntentDisposition, NpcTradeSide,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

const BATCH_VARIABLE: &str = "OTERYN_E2E_NPC_SWEEP_BATCH";
const CHARACTER: usize = 0;
const LEVEL: u32 = 100;
/// Purchases stay in the bag until the next admission clears it (20 slots, gold included).
const CARRIED_PURCHASES: usize = 12;
const STEP_DEADLINE: Duration = Duration::from_secs(180);

/// The talk entries the node builds from the same content (npc_talk.rs `from_model`).
pub(super) fn talk_book(content: &Path) -> TestResult<NpcTalkBook> {
    let catalogue = crate::content::NpcDataCatalogue::load(
        content,
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )?;
    Ok(NpcTalkBook::from_model(
        &catalogue.service_model_for_project()?,
    ))
}

/// The first of these greetings that `npc`'s talk entry accepts; some accept neither "hi" nor
/// "hello".
pub(super) fn greeting(book: &NpcTalkBook, npc: &str) -> &'static str {
    book.get(npc)
        .and_then(|entry| {
            [
                "hi",
                "hello",
                "djanni'hah",
                "hi maryza",
                "charach",
                "sniffler",
            ]
            .into_iter()
            .find(|word| entry.matches_greeting(word))
        })
        .unwrap_or("hi")
}

/// The shop answers "offers" and "trade" alike, but an authored line for either word comes first,
/// as in the donor. Most NPCs author "trade"; the others get that word.
fn shop_opener(census: &Census, npc: &Definition) -> &'static str {
    let authored = npc
        .dialogue
        .as_ref()
        .and_then(|reference| census.dialogues.get(&reference.key))
        .is_some_and(|dialogue| {
            dialogue.keywords.iter().any(|keyword| {
                std::iter::once(&keyword.key)
                    .chain(&keyword.triggers)
                    .any(|word| {
                        matches!(
                            word.trim().to_ascii_lowercase().as_str(),
                            "offer" | "offers"
                        )
                    })
            })
        });
    if authored { "trade" } else { "offers" }
}

/// Whether the server keeps the shop of `npc` closed at this moment.
fn shop_closed(npc: &str) -> TestResult<bool> {
    let Some(hours) = shop_hours::hours(npc)? else {
        return Ok(false);
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis();
    let (weekday, hour) = server_save_weekday_and_hour(now.try_into()?);
    Ok(!hours.open(weekday, hour))
}

/// The lines of the talk entry for an NPC whose own definition authors no greeting.
fn unauthored_greeting(book: &NpcTalkBook, npc: &str, word: &str) -> Vec<String> {
    let position = oteryn_gameplay_foundation::foundation::speech::ChatPosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    book.get(npc)
        .and_then(|entry| {
            book_talk(
                position,
                word,
                &[TalkNpc {
                    id: 0_u8,
                    position,
                    entry,
                }],
                &mut None,
            )
        })
        .map(|reply| reply.into_lines().collect())
        .unwrap_or_default()
}

/// A conversation reply that did not arrive in time: it can still be read as the answer to a
/// later message, so the connection must not be used again.
#[derive(Debug)]
struct LateReply(String);

impl std::fmt::Display for LateReply {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for LateReply {}

/// A trade that the shop refused without settling it.
#[derive(Debug)]
struct RefusedTrade(String);

impl std::fmt::Display for RefusedTrade {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RefusedTrade {}

fn stale_exchange(error: &(dyn std::error::Error + 'static)) -> bool {
    error.is::<LateReply>() || error.is::<tokio::time::error::Elapsed>()
}

fn batch(value: Option<&str>) -> TestResult<(usize, usize)> {
    let Some(text) = value else { return Ok((0, 3)) };
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<usize>().ok())
            .flatten()
    };
    match text
        .split_once(':')
        .and_then(|(start, len)| Some((number(start)?, number(len)?)))
    {
        Some((start, len)) if len > 0 => Ok((start, len)),
        _ => Err(format!("invalid {BATCH_VARIABLE}: expected start:len with len > 0").into()),
    }
}

#[derive(Deserialize)]
struct Identity {
    key: String,
    revision: String,
}

#[derive(Deserialize)]
struct Definition {
    identity: Identity,
    dialogue: Option<Identity>,
    services: Vec<Identity>,
    fields: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    field_path: String,
    value: serde_json::Value,
}

#[derive(Deserialize)]
struct Placement {
    identity: Identity,
    npc: String,
    cell: Cell,
}

#[derive(Clone, Copy, Deserialize)]
struct Cell {
    x: u16,
    y: u16,
    floor: i8,
}

impl Cell {
    fn native(self) -> TestResult<TilePos> {
        if !(0..=15).contains(&self.floor) {
            return Err("authored floor outside global coordinates".into());
        }
        Ok(TilePos {
            x: self.x,
            y: self.y,
            floor: -self.floor,
        })
    }
}

#[derive(Deserialize)]
struct Dialogue {
    identity: Identity,
    #[serde(default)]
    greet: Vec<String>,
    #[serde(default)]
    farewell: Vec<String>,
    #[serde(default)]
    keywords: Vec<Keyword>,
}

#[derive(Deserialize)]
struct Keyword {
    key: String,
    #[serde(default)]
    triggers: Vec<String>,
    reply: Vec<String>,
    #[serde(default)]
    children: Vec<Keyword>,
    #[serde(default)]
    only_unfocus: bool,
    #[serde(default)]
    ungreet: bool,
}

#[derive(Deserialize)]
struct Service {
    identity: Identity,
    #[serde(default)]
    offers: Vec<Offer>,
    #[serde(default)]
    routes: Vec<Route>,
}

#[derive(Deserialize)]
struct RegionalTrades {
    services: BTreeMap<String, RegionalShop>,
}

#[derive(Deserialize)]
struct RegionalShop {
    offers: Vec<Offer>,
}

#[derive(Deserialize)]
struct Offer {
    direction: Direction,
    item: Identity,
    unit_price: u64,
    currency: Option<Identity>,
    #[serde(default = "one")]
    count: u32,
}

const fn one() -> u32 {
    1
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
enum Direction {
    BuyFromPlayer,
    SellToPlayer,
}

impl Direction {
    const fn side(self) -> NpcTradeSide {
        match self {
            Self::BuyFromPlayer => NpcTradeSide::Sell,
            Self::SellToPlayer => NpcTradeSide::Buy,
        }
    }

    const fn deltas(self, price: u64, count: u32) -> (i128, i128) {
        match self {
            Self::BuyFromPlayer => (price as i128, -(count as i128)),
            Self::SellToPlayer => (-(price as i128), count as i128),
        }
    }
}

#[derive(Deserialize)]
struct Route {
    key: String,
    destination: Cell,
    price: u64,
    #[serde(default)]
    required_quest_tracks: Vec<QuestRequirement>,
}

#[derive(Deserialize)]
struct QuestRequirement {
    track: String,
    minimum: i64,
}

#[derive(Deserialize)]
struct Index {
    #[serde(default)]
    shards: Vec<String>,
    record_count: Option<usize>,
    population_state: Option<String>,
}

#[derive(Deserialize)]
struct Shard<T> {
    records: Vec<Record<T>>,
}

#[derive(Deserialize)]
struct Record<T> {
    declaration: T,
}

fn read_family<T: serde::de::DeserializeOwned>(root: &Path, family: &Path) -> TestResult<Vec<T>> {
    let index: Index = serde_json::from_reader(std::fs::File::open(family.join("index.json"))?)?;
    let mut records = Vec::new();
    for path in index.shards {
        let shard: Shard<T> = serde_json::from_reader(std::fs::File::open(root.join(path))?)?;
        records.extend(shard.records.into_iter().map(|row| row.declaration));
    }
    if index.record_count != Some(records.len())
        && !(records.is_empty() && index.population_state.as_deref() == Some("READY_UNPOPULATED"))
    {
        return Err(format!("NPC census disagrees with {}", family.display()).into());
    }
    Ok(records)
}

struct Census {
    npcs: BTreeMap<String, Definition>,
    placements: BTreeMap<String, Vec<Placement>>,
    dialogues: BTreeMap<String, Dialogue>,
    services: BTreeMap<String, Service>,
}

fn keyed<T>(values: Vec<T>, identity: impl Fn(&T) -> &Identity) -> TestResult<BTreeMap<String, T>> {
    let mut sorted = BTreeMap::new();
    for value in values {
        let key = identity(&value).key.clone();
        if sorted.insert(key.clone(), value).is_some() {
            return Err(format!("duplicate NPC census key {key}").into());
        }
    }
    Ok(sorted)
}

impl Census {
    fn load(root: &Path) -> TestResult<Self> {
        let npcs = keyed(
            read_family(root, &root.join("content/npcs/definitions"))?,
            |npc: &Definition| &npc.identity,
        )?;
        let dialogues = keyed(
            read_family(root, &root.join("content/dialogues/definitions"))?,
            |dialogue: &Dialogue| &dialogue.identity,
        )?;
        let mut placements: BTreeMap<String, Vec<Placement>> = BTreeMap::new();
        for placement in keyed(
            read_family(root, &root.join("content/world/npc-placements"))?,
            |placement: &Placement| &placement.identity,
        )?
        .into_values()
        {
            placements
                .entry(placement.npc.clone())
                .or_default()
                .push(placement);
        }
        let mut services = Vec::new();
        for entry in std::fs::read_dir(root.join("content/services"))? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                services.extend(read_family(root, &entry.path())?);
            }
        }
        let mut services = keyed(services, |service: &Service| &service.identity)?;
        // The served catalogue adds these source offers to the authored service
        // (crates/gameplay/content/src/content/npc_catalogue/subtype_trades.rs:195).
        let regional: RegionalTrades = serde_json::from_str(subtype_trades::REGIONAL_DATA)?;
        for (key, shop) in regional.services {
            if let Some(service) = services.get_mut(&key)
                && service.offers.is_empty()
            {
                service.offers = shop.offers;
            }
        }
        // An authored count that names the full charges is one charged Item on the wire
        // (`subtype_trades::normalize`).
        let charges = item_sweep::full_charges(&root.join("content/items/definitions"))?;
        for offer in services
            .values_mut()
            .flat_map(|service| &mut service.offers)
        {
            let full = offer
                .item
                .key
                .strip_prefix("oteryn:item.tibia.i")
                .and_then(|id| charges.get(&id.parse().ok()?));
            if full == Some(&u64::from(offer.count)) {
                offer.count = 1;
            }
        }
        let bound: BTreeSet<&str> = npcs
            .values()
            .flat_map(|npc| npc.services.iter().map(|service| service.key.as_str()))
            .collect();
        if placements.keys().any(|key| !npcs.contains_key(key))
            || services.keys().any(|key| !bound.contains(key.as_str()))
        {
            return Err("NPC census contains an unbound placement or service".into());
        }
        Ok(Self {
            npcs,
            placements,
            dialogues,
            services,
        })
    }
}

#[derive(Default)]
struct Tally {
    pass: usize,
    fail: usize,
}

struct Rows<'a> {
    npc: &'a str,
    lap: std::time::Instant,
    counts: Tally,
}

fn token(text: &str) -> String {
    text.chars()
        .take(400)
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._:-,;/".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect()
}

impl Rows<'_> {
    fn emit(&mut self, step: &str, cause: &str, result: TestResult) -> bool {
        let (status, detail, cause) = match result {
            Ok(()) => {
                self.counts.pass += 1;
                ("PASS", "verified".to_owned(), String::new())
            }
            Err(error) => {
                self.counts.fail += 1;
                ("FAIL", token(&error.to_string()), format!(" cause={cause}"))
            }
        };
        let seconds = self.lap.elapsed().as_secs_f64();
        self.lap = std::time::Instant::now();
        evidence(&format!(
            "e2e_all scenario=NS.{}.{step} status={status} seconds={seconds:.3} evidence={detail} mode=seeded{cause}",
            self.npc,
        ));
        status == "PASS"
    }
}

enum Action<'a> {
    Greet(&'a [String]),
    Farewell(&'a [String]),
    Keyword(Vec<&'a Keyword>),
    Missing(&'a str),
    Offer(&'a Offer, usize),
    Route(&'a Service, &'a Route),
    Service(&'a Service),
    /// Today is not a trading day: the NPC answers and opens no window.
    ClosedShop,
}

fn actions<'a>(census: &'a Census, npc: &'a Definition) -> Vec<(String, Action<'a>)> {
    let dialogue = npc.dialogue.as_ref().and_then(|reference| {
        census
            .dialogues
            .get(&reference.key)
            .filter(|row| row.identity.revision == reference.revision)
    });
    let mut steps = vec![(
        "greet".into(),
        Action::Greet(dialogue.map_or(&[], |row| row.greet.as_slice())),
    )];
    if let Some(dialogue) = dialogue {
        dialogue_steps(&dialogue.keywords, "dialogue", &mut Vec::new(), &mut steps);
        if !dialogue.farewell.is_empty() {
            steps.push(("farewell".into(), Action::Farewell(&dialogue.farewell)));
        }
    } else if let Some(reference) = &npc.dialogue {
        steps.push(("dialogue".into(), Action::Missing(&reference.key)));
    }
    let mut quote_occurrences = BTreeMap::new();
    for reference in &npc.services {
        let name = token(reference.key.trim_start_matches("oteryn:service."));
        let Some(service) = census
            .services
            .get(&reference.key)
            .filter(|row| row.identity.revision == reference.revision)
        else {
            steps.push((format!("service.{name}"), Action::Missing(&reference.key)));
            continue;
        };
        if service.offers.is_empty() && service.routes.is_empty() {
            steps.push((format!("service.{name}"), Action::Service(service)));
        }
        for (index, offer) in service.offers.iter().enumerate() {
            let side = match offer.direction.side() {
                NpcTradeSide::Buy => "buy",
                NpcTradeSide::Sell => "sell",
            };
            let occurrence = quote_occurrences
                .entry((
                    offer.item.key.as_str(),
                    offer.item.revision.as_str(),
                    offer.direction,
                    offer.unit_price,
                    offer.count,
                ))
                .or_insert(0);
            steps.push((
                format!("service.{name}.{side}.{index}"),
                Action::Offer(offer, *occurrence),
            ));
            *occurrence += 1;
        }
        for route in &service.routes {
            steps.push((
                format!("service.{name}.{}", token(&route.key)),
                Action::Route(service, route),
            ));
        }
    }
    steps
}

fn dialogue_steps<'a>(
    keywords: &'a [Keyword],
    prefix: &str,
    path: &mut Vec<&'a Keyword>,
    steps: &mut Vec<(String, Action<'a>)>,
) {
    for (index, keyword) in keywords.iter().enumerate() {
        let step = format!("{prefix}.{index}.{}", token(&keyword.key));
        path.push(keyword);
        steps.push((step.clone(), Action::Keyword(path.clone())));
        dialogue_steps(&keyword.children, &step, path, steps);
        path.pop();
    }
}

// Derived from the <npc name=...> elements in the pinned Crystal spawn XMLs.
// The fixture stores normalized identities and source locations only.
const CRYSTAL_PLACEMENTS: &str = include_str!("npc_sweep_crystal_placements.tsv");

fn donor_slug(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("_")
}

fn placement_census(census: &Census) -> TestResult<Tally> {
    let mut donor = BTreeMap::new();
    for line in CRYSTAL_PLACEMENTS
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let (name, source) = line
            .split_once('\t')
            .ok_or("invalid Crystal placement fixture")?;
        if donor.insert(name, source).is_some() {
            return Err("duplicate Crystal placement identity".into());
        }
    }
    let mut tally = Tally::default();
    for (key, npc) in &census.npcs {
        if census.placements.contains_key(key) {
            continue;
        }
        let short = key.trim_start_matches("oteryn:npc.");
        let name = npc_name(npc);
        let source = donor
            .get(short)
            .or_else(|| donor.get(donor_slug(&name).as_str()));
        let (status, reason) = match source {
            Some(source) => {
                tally.fail += 1;
                (
                    "FAIL",
                    format!(
                        "donor map placement missing source=Crystal@201189f8/{source} cause=donor_placement_missing"
                    ),
                )
            }
            None => {
                // `pass` is only the census count of these; the row is not a PASS.
                tally.pass += 1;
                (
                    "SKIPPED",
                    "not-placed, not map-placed in donor (spawned by script/quest/event)".into(),
                )
            }
        };
        evidence(&format!(
            "e2e_all scenario=NS.{short}.placement status={status} seconds=0.000 evidence={reason}"
        ));
    }
    evidence(&format!(
        "npc_sweep placement_census definitions={} placed_npcs={} placed_entries={} donor_placed_but_missing={} not_placed_in_donor={} donor=Crystal@201189f8",
        census.npcs.len(),
        census.placements.len(),
        census.placements.values().map(Vec::len).sum::<usize>(),
        tally.fail,
        tally.pass,
    ));
    Ok(tally)
}

pub(super) async fn run(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    if !std::env::var("NODE_BOOT_E2E_ONLY").is_ok_and(|list| !list.trim().is_empty()) {
        return Ok(());
    }
    let (start, len) = match std::env::var(BATCH_VARIABLE) {
        Ok(text) => batch(Some(&text))?,
        Err(std::env::VarError::NotPresent) => batch(None)?,
        Err(error) => return Err(error.into()),
    };
    let census = Census::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
    let total = census.placements.len();
    if start >= total {
        return Err(format!("{BATCH_VARIABLE} start {start} is beyond the {total} NPCs").into());
    }
    let selected = len.min(total - start);
    // The census is a static content report with its own rows and summary line: it does not
    // decide the live result of a batch.
    let placement_tally = placement_census(&census)?;
    let book = talk_book(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))?;
    evidence(&format!(
        "npc_sweep census total={total} placements={} dialogues={} services={} offers={} routes={} start={start} selected={selected} mode=seeded",
        census.placements.values().map(Vec::len).sum::<usize>(),
        census.dialogues.len(),
        census.services.len(),
        census
            .services
            .values()
            .map(|service| service.offers.len())
            .sum::<usize>(),
        census
            .services
            .values()
            .map(|service| service.routes.len())
            .sum::<usize>(),
    ));
    let mut fixture = Fixture {
        clients,
        world,
        classed: false,
        client: None,
        focused: false,
        greeting: "hi",
        opener: "offers",
        unauthored: Vec::new(),
    };
    let mut tally = Tally::default();
    let started = std::time::Instant::now();
    for (key, placements) in census.placements.iter().skip(start).take(selected) {
        let npc = census
            .npcs
            .get(key)
            .ok_or("placement NPC definition missing")?;
        let mut steps = actions(&census, npc);
        if shop_closed(key)? {
            let offers = steps.len();
            steps.retain(|(_, action)| !matches!(action, Action::Offer(..)));
            evidence(&format!(
                "npc_sweep {key} shop is closed today by content/npcs/shop-hours.json: {} offers not traded",
                offers - steps.len()
            ));
            steps.push(("closed_shop".into(), Action::ClosedShop));
        }
        fixture.greeting = greeting(&book, key);
        fixture.unauthored = unauthored_greeting(&book, key, fixture.greeting);
        fixture.opener = shop_opener(&census, npc);
        for (index, placement) in placements.iter().enumerate() {
            verdict::Harness::global().progress("npc-sweep-entry");
            let short = format!("{}.p{index}", token(key.trim_start_matches("oteryn:npc.")));
            let mut rows = Rows {
                npc: &short,
                lap: std::time::Instant::now(),
                counts: Tally::default(),
            };
            fixture
                .sweep_placement(&mut rows, npc, placement, &steps)
                .await;
            rows.emit(
                "full",
                "entry_failed",
                if rows.counts.fail == 0 {
                    Ok(())
                } else {
                    Err("see NPC step rows".into())
                },
            );
            tally.pass += rows.counts.pass;
            tally.fail += rows.counts.fail;
        }
    }
    evidence(&format!(
        "npc_sweep summary total={total} start={start} selected={selected} rows_pass={} rows_fail={} placement_census_missing={} seconds={:.3} mode=seeded",
        tally.pass,
        tally.fail,
        placement_tally.fail,
        started.elapsed().as_secs_f64(),
    ));
    if tally.fail > 0 {
        return Err(format!("NPC sweep: {} live FAIL rows", tally.fail).into());
    }
    Ok(())
}

async fn within_step<T>(future: impl std::future::Future<Output = TestResult<T>>) -> TestResult<T> {
    tokio::time::timeout(STEP_DEADLINE, future).await?
}

struct Fixture<'a> {
    clients: &'a SeamClients<'a>,
    world: &'a BundleWorld,
    classed: bool,
    client: Option<DevClientSession>,
    focused: bool,
    /// The greeting of the NPC under test.
    greeting: &'static str,
    /// The word that opens its shop.
    opener: &'static str,
    /// Its first reply when the definition authors none.
    unauthored: Vec<String>,
}

fn npc_name(npc: &Definition) -> String {
    npc.fields
        .iter()
        .filter(|field| field.field_path == "oteryn:source.npc.display_name")
        .find_map(|field| {
            let name = field.value.get("value")?.as_str()?;
            oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(name).ok()?;
            Some(name)
        })
        .map_or_else(
            || {
                npc.identity
                    .key
                    .rsplit('.')
                    .next()
                    .unwrap_or(&npc.identity.key)
                    .split('_')
                    .filter_map(|word| {
                        let mut chars = word.chars();
                        Some(
                            chars
                                .next()?
                                .to_uppercase()
                                .chain(chars)
                                .collect::<String>(),
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            },
            str::to_owned,
        )
}

fn nearby(world: &BundleWorld, at: TilePos) -> TestResult<TilePos> {
    // Prefer orthogonal contact before diagonals or distant tiles. A walkable
    // diagonal may be across two blocked edges.
    for distance in 1_i32..=3 {
        for orthogonal in [true, false] {
            for dx in -distance..=distance {
                for dy in -distance..=distance {
                    if dx.abs().max(dy.abs()) != distance
                        || (dx == 0 || dy == 0) != orthogonal
                        || dx.abs() + dy.abs() > 4
                    {
                        continue;
                    }
                    let (Ok(x), Ok(y)) = (
                        u16::try_from(i32::from(at.x) + dx),
                        u16::try_from(i32::from(at.y) + dy),
                    ) else {
                        continue;
                    };
                    let pos = TilePos {
                        x,
                        y,
                        floor: at.floor,
                    };
                    if world.enterable(pos)
                        && world
                            .base()
                            .tile(x, y, at.floor)
                            .is_some_and(|tile| tile.walkable())
                    {
                        return Ok(pos);
                    }
                }
            }
        }
    }
    Err("no walkable fixture tile within NPC talk range".into())
}

#[derive(Deserialize)]
struct TravelGate {
    key: String,
    #[serde(default)]
    yalahar_gate: bool,
    yalahar_town_gate: Option<String>,
    quest_gate: Option<String>,
    quest_clear_gate: Option<String>,
}

fn travel_quest_owner(track: &str) -> TestResult<String> {
    let owner = track
        .strip_prefix("oteryn:quest-progress/")
        .and_then(|track| track.rsplit_once('/'))
        .map(|(owner, _)| owner)
        .ok_or("travel prerequisite has no quest owner")?;
    Ok(format!("oteryn:{owner}"))
}

// Match the travel owner's predicates in durability/npc_travel/paid.rs:95.
fn travel_gate_tracks(service: &Service, route: &Route) -> TestResult<Vec<(String, i64)>> {
    let gates: Vec<TravelGate> = serde_json::from_str(travel_catalogue::revision_material())?;
    let key = format!("{}/{}", service.identity.key, route.key);
    let mut tracks = Vec::new();
    if let Some(gate) = gates.into_iter().find(|gate| gate.key == key) {
        tracks.extend(gate.quest_gate.map(|track| (track, 1)));
        tracks.extend(gate.quest_clear_gate.map(|track| (track, 0)));
        if gate.yalahar_gate || gate.yalahar_town_gate.is_some() {
            let town = gate.yalahar_town_gate.as_deref().unwrap_or("ab_dendriel");
            tracks.push((
                format!("oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/searoutes_around_yalahar/{town}"),
                1,
            ));
        }
    }
    Ok(tracks)
}

impl Fixture<'_> {
    async fn release(&mut self) -> TestResult {
        self.focused = false;
        if let Some(mut client) = self.client.take() {
            match fixture_logout_retrying_busy(&mut client).await {
                Ok((Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted), ..)) => {}
                Ok((_, detail, _, _)) => {
                    return Err(format!("fixture logout refused: {detail}").into());
                }
                // The step before reported the lost connection. There is nothing left to log out,
                // and the wait below still proves that the server released the character.
                Err(error) => evidence(&format!("npc_sweep release after a lost session: {error}")),
            }
        }
        wait_character_released(self.clients, CHARACTER).await
    }

    /// Edit only this sweep's released fixture. Position retains the owner-written frame
    /// digests and generation. Item seeding follows item_look_fixtures.rs:592.
    async fn seed(
        &self,
        at: TilePos,
        npc: Option<&str>,
        sell: Option<&Offer>,
        route: Option<(&Service, &Route)>,
        required_gold: u64,
    ) -> TestResult {
        let mut database = sqlx::PgConnection::connect(self.clients.url).await?;
        let mut tx = sqlx::Connection::begin(&mut database).await?;
        let character = self.clients.characters[CHARACTER].as_slice();
        let world = self.clients.world.as_slice();
        sqlx::query("SELECT character_id FROM game_character_roots
            WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid FOR UPDATE")
            .bind(character).bind(world).fetch_one(&mut *tx).await?;
        let live: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions
            WHERE character_id=encode($1,'hex')::uuid AND session_state<>3)",
        )
        .bind(character)
        .fetch_one(&mut *tx)
        .await?;
        if live {
            return Err("refusing to seed an admitted NPC sweep fixture".into());
        }
        let changed = sqlx::query(
            "UPDATE game_character_last_positions SET
            tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
            WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
        )
        .bind(character)
        .bind(world)
        .bind(i32::from(at.x))
        .bind(i32::from(at.y))
        .bind(-i16::from(at.floor))
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Err("fixture last position missing after owner logout".into());
        }
        // Declared fixture data: quest tracks without a receipt and seeded stock.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        // Goods of earlier offers leave the fixture here. Dropping them on the ground would fill
        // the NPC's tile (20 items) and every later admission would load that pile. The money goes
        // too: coins of many sales can fill the 20 slots, and then no trade fits.
        sqlx::query(
            "WITH cleared AS (
                DELETE FROM game_item_container_entries e USING game_item_instances i
                WHERE e.item_instance_id=i.item_instance_id
                    AND e.character_id=encode($1,'hex')::uuid AND e.world_id=encode($2,'hex')::uuid
                RETURNING e.item_instance_id)
             DELETE FROM game_item_instances USING cleared
             WHERE game_item_instances.item_instance_id=cleared.item_instance_id",
        )
        .bind(character)
        .bind(world)
        .execute(&mut *tx)
        .await?;
        let crystal = required_gold.div_ceil(10_000);
        let mut tracks = BTreeMap::new();
        if let Some(npc) = npc {
            // The shared and retained trade gates read these same tracks under the root lock.
            for shop in quest_shops::shops()?.iter().filter(|shop| shop.npc == npc) {
                for requirement in shop.offers.iter().flat_map(|offer| &offer.requirements) {
                    tracks.insert(
                        requirement.track.clone(),
                        (requirement.quest.clone(), requirement.minimum),
                    );
                }
            }
            if let Some(rule) = quest_access::rule(npc)? {
                tracks.insert(rule.track.clone(), (rule.quest.clone(), rule.minimum));
                // The retained trade gate also checks the completed state
                // (crates/gameplay/durability/src/durability/npc_trade/quest_access.rs:44).
                sqlx::query(
                    "INSERT INTO game_character_quest_states
                     (character_id,quest_key,pinned_content_revision,definition_hash,
                      started_character_revision,completed_character_revision,committed_character_revision)
                     SELECT character_id,$2,'npc-sweep-fixture',sha256(convert_to($2,'UTF8')),
                            character_revision,character_revision,character_revision
                     FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
                     ON CONFLICT(character_id,quest_key) DO UPDATE SET
                       completed_character_revision=EXCLUDED.completed_character_revision,
                       committed_character_revision=EXCLUDED.committed_character_revision",
                )
                .bind(character)
                .bind(&rule.quest)
                .execute(&mut *tx)
                .await?;
            }
        }
        if let Some((service, route)) = route {
            for requirement in &route.required_quest_tracks {
                tracks.insert(
                    requirement.track.clone(),
                    (travel_quest_owner(&requirement.track)?, requirement.minimum),
                );
            }
            for (track, value) in travel_gate_tracks(service, route)? {
                tracks.insert(track.clone(), (travel_quest_owner(&track)?, value));
            }
        }
        for (track, (quest, value)) in tracks {
            let written = sqlx::query(
                "INSERT INTO game_character_quest_tracks
                 (character_id,track_key,quest_key,value,committed_character_revision)
                 SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots
                 WHERE character_id=encode($1,'hex')::uuid
                 ON CONFLICT(character_id,track_key) DO UPDATE
                 SET value=EXCLUDED.value,committed_character_revision=EXCLUDED.committed_character_revision
                 WHERE game_character_quest_tracks.quest_key=EXCLUDED.quest_key",
            )
            .bind(character)
            .bind(&track)
            .bind(quest)
            .bind(value)
            .execute(&mut *tx)
            .await?;
            if written.rows_affected() != 1 {
                return Err(format!("fixture quest track {track} belongs to another quest").into());
            }
        }
        if sell.is_some() || crystal != 0 {
            // A previous placement may have killed the released fixture and
            // transferred its backpack to a corpse. Seed an empty starter bag
            // before adding the stock for this independent placement.
            sqlx::query("WITH minted AS (
                INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                    definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                SELECT uuidv7(),encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i2854',
                    'definition-r1',1,1,uuidv7()
                WHERE NOT EXISTS (SELECT 1 FROM game_item_container_slots
                    WHERE character_id=encode($1,'hex')::uuid)
                RETURNING item_instance_id,world_id,minted_transaction_id)
                INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
                SELECT encode($1,'hex')::uuid,item_instance_id,world_id,minted_transaction_id FROM minted")
                .bind(character).bind(world).execute(&mut *tx).await?;
            let stock = sell.map(|offer| {
                (
                    offer.item.key.as_str(),
                    offer.item.revision.as_str(),
                    offer.count,
                )
            });
            let gold = (0..crystal.div_ceil(100)).map(|stack| {
                (
                    "oteryn:item.tibia.i3043",
                    "definition-r1",
                    crystal.saturating_sub(stack * 100).min(100),
                )
            });
            for (key, revision, quantity) in
                gold.chain(stock.map(|(key, revision, count)| (key, revision, u64::from(count))))
            {
                let inserted = sqlx::query("WITH minted AS (
                    INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                        definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                    SELECT uuidv7(),world_id,'Item',$3,$4,$5,1,uuidv7()
                    FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
                        AND world_id=encode($2,'hex')::uuid
                    RETURNING item_instance_id
                )
                INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,
                    item_instance_id,placement_ordinal,placed_transaction_id)
                SELECT s.character_id,s.world_id,s.item_instance_id,minted.item_instance_id,
                    COALESCE((SELECT max(e.placement_ordinal) FROM game_item_container_entries e
                        WHERE e.parent_item_instance_id=s.item_instance_id),0)+1,uuidv7()
                FROM game_item_container_slots s CROSS JOIN minted
                WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid")
                    .bind(character).bind(world).bind(key).bind(revision).bind(i64::try_from(quantity)?)
                    .execute(&mut *tx).await?;
                if inserted.rows_affected() != 1 {
                    return Err("fixture backpack missing after provisioning".into());
                }
            }
        }
        tx.commit().await?;
        Ok(())
    }

    async fn enter(
        &mut self,
        at: TilePos,
        npc: Option<&str>,
        sell: Option<&Offer>,
        route: Option<(&Service, &Route)>,
        required_gold: u64,
    ) -> TestResult<&mut DevClientSession> {
        let fund = !self.classed;
        if fund {
            let client = connect_character(self.clients, 0x72, CHARACTER).await?;
            self.client = Some(
                provisioning::provision_fixture(client, self.clients, CHARACTER, LEVEL).await?,
            );
        }
        self.release().await?;
        self.seed(at, npc, sell, route, required_gold).await?;
        self.classed = true;
        let client = connect_character(self.clients, 0x72, CHARACTER).await?;
        let observed = tile(client.world_spatial().actor_position)?;
        self.client = Some(client);
        // The NPC walks: when it stands on the start, the server puts the character beside it.
        if observed.floor != at.floor
            || observed.x.abs_diff(at.x).max(observed.y.abs_diff(at.y)) > 1
        {
            return Err(format!("fixture admission expected {at:?}, got {observed:?}").into());
        }
        self.client
            .as_mut()
            .ok_or_else(|| "fixture client missing".into())
    }

    async fn sweep_placement(
        &mut self,
        rows: &mut Rows<'_>,
        npc: &Definition,
        placement: &Placement,
        steps: &[(String, Action<'_>)],
    ) {
        let name = npc_name(npc);
        let setup = within_step(async {
            let there = placement.cell.native()?;
            let at = nearby(self.world, there)?;
            let client = self
                .enter(at, Some(&npc.identity.key), None, None, 100)
                .await?;
            let actor = visible_npc(client, there, &name).await?;
            Ok((at, actor))
        })
        .await;
        let (at, actor) = match setup {
            Ok(value) => {
                rows.emit("placement", "", Ok(()));
                value
            }
            Err(error) => {
                rows.emit("placement", "placement_or_fixture", Err(error));
                rows.emit("look", "blocked", Err("blocked-by-placement".into()));
                rows.emit("attack", "blocked", Err("blocked-by-placement".into()));
                rows.emit("push", "blocked", Err("blocked-by-placement".into()));
                rows.emit("premium", "blocked", Err("blocked-by-placement".into()));
                for (step, _) in steps {
                    rows.emit(step, "blocked", Err("blocked-by-placement".into()));
                }
                self.finish_placement(rows).await;
                return;
            }
        };
        let looked = within_step(async {
            let client = self.client.as_mut().ok_or("NPC fixture client missing")?;
            look_sweep::creature(client, actor, &name).await
        })
        .await;
        rows.emit("look", "look", looked);
        let attacked = within_step(async {
            let client = self.client.as_mut().ok_or("NPC fixture client missing")?;
            attack_refused(client, actor).await
        })
        .await;
        rows.emit("attack", "attack", attacked);
        let pushed = within_step(async {
            let client = self.client.as_mut().ok_or("NPC fixture client missing")?;
            push_refused(client, self.world, actor).await
        })
        .await;
        rows.emit("push", "push", pushed);
        let premium = within_step(async {
            let client = self.client.as_mut().ok_or("NPC fixture client missing")?;
            current_premium(client).await
        })
        .await;
        rows.emit("premium", "premium_snapshot", premium);
        let mut failures: Vec<&str> = Vec::new();
        for (step, action) in steps {
            verdict::Harness::global().progress("npc-sweep-step");
            let row = step;
            if let Some(root) = failures.iter().find(|root| {
                **root == "greet"
                    || step
                        .strip_prefix(**root)
                        .is_some_and(|suffix| suffix.starts_with('.'))
            }) {
                rows.emit(row, "blocked", Err(format!("blocked-by-{root}").into()));
                continue;
            }
            let result = within_step(self.step(at, actor, action)).await;
            if result
                .as_ref()
                .is_err_and(|error| stale_exchange(error.as_ref()))
            {
                // A cancelled exchange may still have a reply on the wire: leave the world before
                // the next step can send a command. A refused logout drops the connection.
                if let Err(error) = within_step(self.release()).await {
                    evidence(&format!("npc_sweep dropped connection: {error}"));
                }
            }
            // Another greeting text still opened the conversation: the later steps can run.
            let opened = matches!(action, Action::Greet(_)) && self.focused;
            if !rows.emit(row, action.cause(), result) && !opened {
                failures.push(step);
            }
        }
        self.finish_placement(rows).await;
    }

    async fn finish_placement(&mut self, rows: &mut Rows<'_>) {
        if self.client.is_some() {
            let released = within_step(self.release()).await;
            rows.emit("release", "fixture_release", released);
        }
    }

    async fn step(&mut self, at: TilePos, actor: EntityRef, action: &Action<'_>) -> TestResult {
        let clients = self.clients;
        let greeting = self.greeting;
        let opener = self.opener;
        // A dropped connection must not fail the dialogue steps behind it.
        if self.client.is_none()
            && matches!(
                action,
                Action::Greet(_) | Action::Keyword(_) | Action::Farewell(_)
            )
        {
            self.enter(at, None, None, None, 100).await?;
        }
        match action {
            Action::ClosedShop => {
                let client = self.enter(at, None, None, None, 100).await?;
                talk(client, actor, greeting).await?;
                match shop_window(client, actor, opener).await {
                    Ok(_) => Err("a shop that is closed today opened its window".into()),
                    Err(error) if stale_exchange(error.as_ref()) => {
                        // No window came: leave the world, as after every unanswered request.
                        self.release().await
                    }
                    Err(error) => Err(error),
                }
            }
            Action::Missing(key) => Err(format!("missing or stale authored binding {key}").into()),
            Action::Greet(expected) => {
                let client = self.client.as_mut().ok_or("NPC fixture client missing")?;
                let reply = talk(client, actor, greeting).await?;
                if reply.open != Some((actor, NpcConversationState::Open)) {
                    return Err("NPC greeting did not open the expected actor conversation".into());
                }
                let expected = if expected.is_empty() {
                    &self.unauthored
                } else {
                    *expected
                };
                self.focused = true;
                if expected.is_empty() {
                    // Neither the definition nor the talk book authors this greeting: a quest
                    // callback speaks it. Its words belong to the quest rows.
                    return if reply.lines.iter().any(|line| !line.trim().is_empty()) {
                        Ok(())
                    } else {
                        Err("the NPC opened the conversation without a word".into())
                    };
                }
                check_reply(&reply, expected, &player_name(clients).await?)
            }
            Action::Farewell(expected) => {
                let player = player_name(clients).await?;
                let client = self.client.as_mut().ok_or("NPC fixture client missing")?;
                if !self.focused {
                    let reply = talk(client, actor, greeting).await?;
                    if reply.open != Some((actor, NpcConversationState::Open)) {
                        return Err(
                            "farewell prerequisite: greeting did not open the conversation".into(),
                        );
                    }
                }
                let reply = talk(client, actor, "bye").await?;
                self.focused = reply.open.is_some();
                if self.focused {
                    return Err("farewell left the conversation open".into());
                }
                check_reply(&reply, expected, &player)
            }
            Action::Keyword(path) => {
                let keyword = path.last().ok_or("authored dialogue path is empty")?;
                let client = self.client.as_mut().ok_or("NPC fixture client missing")?;
                if self.focused && (keyword.only_unfocus || path.len() > 1) {
                    talk(client, actor, "bye").await?;
                    self.focused = false;
                }
                if !self.focused && !keyword.only_unfocus {
                    talk(client, actor, greeting).await?;
                    self.focused = true;
                }
                let player = player_name(clients).await?;
                for (index, node) in path.iter().enumerate() {
                    let trigger = if node.triggers.is_empty() {
                        "npc sweep unmatched phrase".to_owned()
                    } else {
                        node.triggers.join(" ")
                    };
                    let reply = talk(client, actor, &trigger).await.map_err(|error| {
                        let message = format!("dialogue path node {}: {error}", node.key);
                        if stale_exchange(error.as_ref()) {
                            Box::<dyn std::error::Error>::from(LateReply(message))
                        } else {
                            message.into()
                        }
                    })?;
                    self.focused = reply.open.is_some();
                    check_reply(&reply, &node.reply, &player)?;
                    if node.ungreet && self.focused {
                        return Err("ungreet keyword left the conversation open".into());
                    }
                    if !self.focused && index + 1 < path.len() {
                        return Err(format!("dialogue path blocked after {}", node.key).into());
                    }
                }
                Ok(())
            }
            // The placement row proved this exact actor generation. Re-admission
            // changes the customer session, not the NPC, which may wander afterward.
            Action::Offer(offer, occurrence) => {
                let sell = (offer.direction.side() == NpcTradeSide::Sell).then_some(*offer);
                // An already funded buyer can use the same conversation. A sale
                // still needs the exact authored stock, seeded while released.
                if sell.is_none()
                    && self.focused
                    && let Some(client) = self.client.as_mut()
                    && client
                        .inventory()
                        .is_some_and(|bag| bag.entries.len() < CARRIED_PURCHASES)
                    && i128::from(offer.unit_price) <= gold(balances(client).await?)
                {
                    match trade(client, actor, offer, *occurrence, opener).await {
                        // The goods of earlier purchases can use up the bag or the capacity: only
                        // a refused purchase is asked again, with a cleared bag.
                        Err(error) if error.is::<RefusedTrade>() => {}
                        verdict => return verdict,
                    }
                }
                let client = self
                    .enter(
                        at,
                        None,
                        sell,
                        None,
                        if sell.is_none() { offer.unit_price } else { 0 },
                    )
                    .await?;
                let reply = talk(client, actor, greeting).await?;
                if reply.open != Some((actor, NpcConversationState::Open)) {
                    return Err("trade greeting did not open the target conversation".into());
                }
                let result = trade(client, actor, offer, *occurrence, opener).await;
                self.focused = result.is_ok();
                result
            }
            Action::Route(service, route) => {
                let client = self
                    .enter(at, None, None, Some((service, route)), route.price)
                    .await?;
                talk(client, actor, greeting).await?;
                travel(client, actor, route).await
            }
            Action::Service(service) => {
                let fee = service_price(&service.identity.key).map_or(100, |(_, fee)| fee.max(100));
                let client = self.enter(at, None, None, None, fee).await?;
                talk(client, actor, greeting).await?;
                perform_service(client, actor, clients, service, opener).await
            }
        }
    }
}

impl Action<'_> {
    fn cause(&self) -> &'static str {
        match self {
            Self::Greet(_) => "greeting",
            Self::Farewell(_) => "farewell",
            Self::Keyword(_) => "dialogue",
            Self::Missing(_) => "missing_binding",
            Self::Offer(..) => "shop_offer",
            Self::ClosedShop => "closed_shop",
            Self::Route(..) => "travel",
            Self::Service(_) => "service",
        }
    }
}

/// An NPC is no creature for combat: the server names that reason (NPC-BEHAVIOUR-0 and ATTACK-0
/// decisions), and the character has no target afterwards.
async fn attack_refused(client: &mut DevClientSession, actor: EntityRef) -> TestResult {
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let answer = client.session_mut().attack_target(Some(&actor)).await?;
        // A busy owner decided nothing.
        if answer.retryable && tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(250)).await?;
            continue;
        }
        if answer.disposition == AttackIntentDisposition::TargetNotACreature {
            return Ok(());
        }
        // An accepted attack must not follow the character into the dialogue steps.
        if answer.disposition == AttackIntentDisposition::Ok {
            client.session_mut().attack_target(None).await?;
        }
        return Err(format!(
            "attack on an NPC expected TargetNotACreature, got {:?}/{:?}",
            answer.status, answer.disposition
        )
        .into());
    }
}

/// A player pushes no NPC, not even onto a free tile (Canary `game.cpp:1878`).
async fn push_refused(
    client: &mut DevClientSession,
    world: &BundleWorld,
    actor: EntityRef,
) -> TestResult {
    let position = client
        .world_entities()
        .and_then(|entities| entities.get(&actor))
        .map(|npc| npc.position)
        .ok_or("the NPC left the screen before the push")?;
    let from = tile(position)?;
    let own = tile(client.world_spatial().actor_position)?;
    let occupied = visible_blocking_tiles(client);
    let beside = |free: bool| {
        full_row_a19::around(from).find(|to| {
            *to != own && (!free || full_row_a19::plain(world, *to) && !occupied.contains(to))
        })
    };
    // An NPC behind its counter can have no free neighbour; the answer is the same there.
    let to = beside(true)
        .or_else(|| beside(false))
        .ok_or("the NPC has no neighbour tile")?;
    let answer = full_row_a19::push(client, actor, to).await?;
    if answer != full_row_a19::NOT_ENOUGH_ROOM {
        return Err(format!("push of an NPC to {to:?} answered {answer}").into());
    }
    Ok(())
}

async fn current_premium(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::{character_info, premium_overview};

    let reply = client
        .session_mut()
        .settled_reply(
            character_info::CAPABILITY_CHARACTER_INFO_V1,
            character_info::COMMAND_TYPE_CHARACTER_INFO,
            &[premium_overview::OPERATION],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Premium overview refused: {:?}", reply.status).into());
    }
    let overview = premium_overview::Overview::decode(&reply.payload)
        .ok_or("Premium overview returned malformed evidence")?;
    if overview.state != premium_overview::State::Active || overview.valid_for_us == 0 {
        return Err(format!(
            "Platform Premium is not current: state={:?} authority_revision={}",
            overview.state, overview.authority_revision
        )
        .into());
    }
    Ok(())
}

async fn visible_npc(
    client: &mut DevClientSession,
    at: TilePos,
    name: &str,
) -> TestResult<EntityRef> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        // A walking NPC is not on its spawn tile: take the nearest of its name in the radius.
        let seen: Vec<_> = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.iter())
            .filter(|npc| {
                npc.kind == EntityKind::Npc
                    && npc
                        .display_name
                        .as_ref()
                        .and_then(|name| name.as_str().ok())
                        == Some(name)
            })
            .map(|npc| {
                (
                    npc.entity,
                    npc.position.x,
                    npc.position.y,
                    -npc.position.floor,
                )
            })
            .collect();
        if let Some(npc) = quest_sweep::nearest_visible(&seen, &[at], quest_sweep::NPC_RADIUS) {
            return Ok(npc);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("NPC {name} missing from wire near {at:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

async fn player_name(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[CHARACTER].as_slice())
    .fetch_one(&mut database)
    .await?)
}

async fn say(client: &mut DevClientSession, actor: EntityRef, text: &str) -> TestResult {
    let request = wire::NpcTalkIntent {
        npc_actor: actor,
        text: text.into(),
    };
    // The owner allows four intents in a second (npc_service.rs:45).
    // Pace the single-client fixture so content cannot fail due to its own bursts.
    tokio::time::sleep(Duration::from_millis(260)).await;
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        npc_shop::talk(client.session_mut(), &request),
    )
    .await??;
    if result != NpcIntentDisposition::Ok {
        return Err(format!("NPC talk {text:?} returned {result:?}").into());
    }
    Ok(())
}

async fn talk(
    client: &mut DevClientSession,
    actor: EntityRef,
    text: &str,
) -> TestResult<NpcConversation> {
    say(client, actor, text).await?;
    let delta = tokio::time::timeout(
        Duration::from_secs(2),
        client
            .session_mut()
            .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1),
    )
    .await
    .map_err(|_| LateReply(format!("no conversation update for {text:?}")))??;
    let reply = wire::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("NPC conversation wire: {error:?}"))?;
    if reply.open.is_some_and(|(npc, _)| npc != actor) {
        return Err(format!("conversation update for {text:?} names another NPC").into());
    }
    Ok(reply)
}

fn reply_matches(actual: &[String], expected: &[String], player: &str) -> bool {
    actual.len() == expected.len()
        && actual.iter().zip(expected).all(|(actual, line)| {
            let line = oteryn_gameplay_npc::quest_greetings::render_player_name(line, player);
            match line.split_once("|TRAVELCOST|") {
                // Crystal fills in the fare; the travel rows check its amount.
                Some((before, after)) => actual
                    .strip_prefix(before)
                    .and_then(|rest| rest.strip_suffix(after))
                    .and_then(|fare| fare.strip_suffix(" gold"))
                    .is_some_and(|fare| fare.parse::<u32>().is_ok()),
                None => *actual == *line,
            }
        })
}

fn check_reply(reply: &NpcConversation, expected: &[String], player: &str) -> TestResult {
    if !reply_matches(&reply.lines, expected, player) {
        return Err(format!("expected {expected:?}, got {:?}", reply.lines).into());
    }
    Ok(())
}

pub(super) async fn balances(
    client: &mut DevClientSession,
) -> TestResult<npc_shop::resources::ResourceBalances> {
    tokio::time::timeout(
        Duration::from_secs(5),
        npc_shop::balances(client.session_mut()),
    )
    .await??
    .ok_or_else(|| "live carried and bank gold unavailable".into())
}

fn gold(value: npc_shop::resources::ResourceBalances) -> i128 {
    i128::from(value.bank_gold) + i128::from(value.carried_gold)
}

fn units(client: &DevClientSession, definition: NonZeroU32) -> TestResult<i128> {
    let inventory = client.inventory().ok_or("wire inventory missing")?;
    Ok(inventory
        .entries
        .iter()
        .chain(inventory.equipment.iter().map(|slot| &slot.item))
        .filter(|entry| entry.item_definition_ref == definition)
        .map(|entry| i128::from(entry.count.get()))
        .sum())
}

fn exact_delta(label: &str, before: i128, after: i128, expected: i128) -> TestResult {
    let actual = after - before;
    if actual != expected {
        return Err(format!("{label} delta expected {expected}, observed {actual}").into());
    }
    Ok(())
}

async fn shop_window(
    client: &mut DevClientSession,
    actor: EntityRef,
    opener: &str,
) -> TestResult<wire::NpcTradeWindow> {
    say(client, actor, opener).await?;
    let selected = client.selected_capabilities();
    let details =
        selected.contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let packed =
        selected.contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let delta = client
                .session_mut()
                .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
                .await?;
            let window = wire::decode_npc_trade_window_selected(&delta.payload, details, packed)
                .map_err(|error| format!("NPC trade window wire: {error:?}"))?;
            match window.open {
                Some((owner, _)) if owner == actor => return Ok(window),
                Some(_) => return Err("shop window names another NPC".into()),
                // A preceding conversation reset can queue a closed delta.
                None => continue,
            }
        }
    })
    .await
    .map_err(|_| LateReply(format!("no open trade window after {opener:?}")))?
}

async fn trade(
    client: &mut DevClientSession,
    actor: EntityRef,
    offer: &Offer,
    occurrence: usize,
    opener: &str,
) -> TestResult {
    let items = provisioning::item_index()?;
    let definition = items
        .definition_ref("Item", &offer.item.key, &offer.item.revision)
        .ok_or("authored item reference missing")?;
    let window = shop_window(client, actor, opener).await?;
    let (owner, revision) = window.open.ok_or("shop window closed")?;
    if owner != actor {
        return Err("shop window names another NPC".into());
    }
    let side = offer.direction.side();
    let price = u32::try_from(offer.unit_price)?;
    let mut matching = window.offers.iter().enumerate().filter(|(_, quote)| {
        quote.item_definition_ref == definition.get()
            && quote.side == side
            && quote.unit_price == price
            && quote.count == offer.count
    });
    let (index, _) = matching.nth(occurrence).ok_or_else(|| {
        format!(
            "content quote missing: {} {side:?} count={} price={price} currency={}",
            offer.item.key,
            offer.count,
            offer.currency.as_ref().map_or("gold", |row| &row.key),
        )
    })?;
    // The current catalogue owner holds non-gold currency offers before the wire projection
    // (crates/gameplay/content/src/content/npc_catalogue/service.rs:289).
    if let Some(currency) = &offer.currency {
        return Err(format!(
            "offer requires {} and the wire quote settles gold",
            currency.key
        )
        .into());
    }
    let before_gold = gold(balances(client).await?);
    let before_units = units(client, definition)?;
    let request = wire::NpcTradeIntent {
        npc_actor: actor,
        catalogue_revision: revision,
        offer_index: u32::try_from(index)?,
        side,
        quantity: 1,
        expected_unit_price: price,
    };
    let disposition = tokio::time::timeout(
        Duration::from_secs(5),
        npc_shop::trade(client.session_mut(), &request),
    )
    .await??;
    if disposition != NpcIntentDisposition::Ok {
        return Err(Box::new(RefusedTrade(format!(
            "shop {side:?} returned {disposition:?}"
        ))));
    }
    let (gold_delta, item_delta) = offer.direction.deltas(offer.unit_price, offer.count);
    let after_gold = gold(balances(client).await?);
    exact_delta("gold", before_gold, after_gold, gold_delta)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let after_units = units(client, definition)?;
        if after_units - before_units == item_delta {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return exact_delta("item", before_units, after_units, item_delta);
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    Ok(())
}

async fn travel(client: &mut DevClientSession, actor: EntityRef, route: &Route) -> TestResult {
    let before = gold(balances(client).await?);
    let prompt = talk(client, actor, &route.key.replace('_', " ")).await?;
    // Paid travel uses an Open conversation with the fare prompt (paid_travel.rs:181);
    // the legacy travel owner can use Confirming.
    let fare = format!("for {} gold?", route.price);
    let quoted = prompt.lines.iter().any(|line| line.ends_with(&fare));
    if !quoted
        || !matches!(
            prompt.open,
            Some((npc, NpcConversationState::Confirming | NpcConversationState::Open)) if npc == actor
        )
    {
        return Err(format!(
            "expected a travel confirmation at price {}, got {:?}",
            route.price, prompt.lines
        )
        .into());
    }
    say(client, actor, "yes").await?;
    let destination = route.destination.native()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tile(client.world_spatial().actor_position)? != destination {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("departure did not arrive at {destination:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    exact_delta(
        "travel gold",
        before,
        gold(balances(client).await?),
        -i128::from(route.price),
    )
}

async fn perform_service(
    client: &mut DevClientSession,
    actor: EntityRef,
    clients: &SeamClients<'_>,
    service: &Service,
    opener: &str,
) -> TestResult {
    let key = service.identity.key.as_str();
    if key.starts_with("oteryn:service.bank.") {
        let before = balances(client).await?;
        let balance_reply = talk(client, actor, "balance").await?;
        if !balance_reply.lines.iter().any(|line| {
            line.split(|c: char| !c.is_ascii_digit())
                .any(|word| word.parse::<u64>().ok() == Some(before.bank_gold))
        }) {
            return Err(format!("bank balance reply disagrees with {}", before.bank_gold).into());
        }
        for (text, delta) in [("deposit 1 gold", 1), ("withdraw 1 gold", -1)] {
            let prior = balances(client).await?;
            talk(client, actor, text).await?;
            talk(client, actor, "yes").await?;
            let after = balances(client).await?;
            exact_delta(
                "bank balance",
                prior.bank_gold.into(),
                after.bank_gold.into(),
                delta,
            )?;
            exact_delta(
                "carried gold",
                prior.carried_gold.into(),
                after.carried_gold.into(),
                -delta,
            )?;
        }
        return Ok(());
    }
    if key.starts_with("oteryn:service.trade.") {
        let window = shop_window(client, actor, opener).await?;
        if window.open.is_some_and(|(npc, _)| npc == actor) && window.offers.is_empty() {
            return Ok(());
        }
        return Err("empty authored service did not produce an empty shop".into());
    }

    let (topic, fee) = service_price(key)?;
    let before = gold(balances(client).await?);
    talk(client, actor, &topic).await?;
    say(client, actor, "yes").await?;
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let session = client.join_snapshot().game_session_id.as_bytes().as_slice();
    // Receipt binds the real confirmation to this NPC, session and Service. The zero-price
    // phoenix stage has its own journal (durability/npc_purchase/receipt.rs:30).
    let charged: Option<i64> = sqlx::query_scalar(
        "SELECT fee_gold_units FROM game_character_npc_purchase_receipts
        WHERE character_id=encode($1,'hex')::uuid AND command_session_id=encode($2,'hex')::uuid
            AND service_key=$3 AND npc_identity=$4 ORDER BY command_id DESC LIMIT 1",
    )
    .bind(clients.characters[CHARACTER].as_slice())
    .bind(session)
    .bind(key)
    .bind(actor.identity.as_slice())
    .fetch_optional(&mut connection)
    .await?;
    if fee == 0 {
        let prepared: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_npc_stage_receipts
            WHERE character_id=encode($1,'hex')::uuid AND command_session_id=encode($2,'hex')::uuid AND npc_identity=$3)")
            .bind(clients.characters[CHARACTER].as_slice()).bind(session).bind(actor.identity.as_slice())
            .fetch_one(&mut connection).await?;
        if !prepared {
            return Err("phoenix stage receipt missing".into());
        }
    } else if charged != Some(i64::try_from(fee)?) {
        return Err(format!("purchase receipt expected price {fee}, observed {charged:?}").into());
    }
    exact_delta(
        "service gold",
        before,
        gold(balances(client).await?),
        -i128::from(fee),
    )
}

fn service_price(key: &str) -> TestResult<(String, u64)> {
    if key.starts_with("oteryn:service.promotion.") {
        return Ok((
            "promotion".into(),
            oteryn_gameplay_progression::promotion::PROMOTION_PRICE,
        ));
    }
    let catalogue = BlessingCatalogue::load()?;
    match key {
        "oteryn:service.blessing.henricus" => catalogue
            .henricus_quote(LEVEL, &[])
            .map(|(price, _)| ("blessing".into(), price))
            .ok_or_else(|| "owner blessing bundle missing".into()),
        "oteryn:service.blessing.phoenix_prerequisite" => Ok(("phoenix".into(), 0)),
        _ => catalogue
            .blessings
            .iter()
            .find(|blessing| blessing.service == key)
            .map(|blessing| (blessing.name.clone(), blessing.price(LEVEL)))
            .ok_or_else(|| format!("no service oracle for {key}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crystal_placement_census() -> TestResult {
        let census = Census::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
        let tally = placement_census(&census)?;
        assert_eq!(
            tally.pass + tally.fail + census.placements.len(),
            census.npcs.len()
        );
        assert!(tally.fail > 0 && tally.pass > 0);
        Ok(())
    }

    #[test]
    fn parses_only_positive_decimal_batch_lengths() -> TestResult {
        assert_eq!(batch(None)?, (0, 3));
        assert_eq!(batch(Some("0:20"))?, (0, 20));
        assert_eq!(batch(Some("100:2"))?, (100, 2));
        for text in [
            "",
            "1",
            "1:0",
            " 1:2",
            "1:2 ",
            "+1:2",
            "-1:2",
            "1:2:3",
            "9999999999999999999999999:1",
        ] {
            assert!(batch(Some(text)).is_err(), "{text:?}");
        }
        Ok(())
    }

    #[test]
    fn shop_direction_requires_both_gold_and_item_deltas() {
        assert_eq!(Direction::BuyFromPlayer.side(), NpcTradeSide::Sell);
        assert_eq!(Direction::BuyFromPlayer.deltas(25, 3), (25, -3));
        assert_eq!(Direction::SellToPlayer.side(), NpcTradeSide::Buy);
        assert_eq!(Direction::SellToPlayer.deltas(25, 3), (-25, 3));
        assert!(exact_delta("coin", 27, 2, -25).is_ok());
        assert!(exact_delta("coin", 27, 3, -25).is_err());
    }

    #[test]
    fn dialogue_oracle_requires_all_lines_in_order() {
        let expected = ["Hello |PLAYERNAME|.".to_owned(), "Have a look.".to_owned()];
        let actual = ["Hello Fixture.".to_owned(), "Have a look.".to_owned()];
        assert!(reply_matches(&actual, &expected, "Fixture"));
        assert!(!reply_matches(&actual[..1], &expected, "Fixture"));
        let fare = ["Do you seek a passage to Venore for |TRAVELCOST|?".to_owned()];
        let quoted = |text: &str| reply_matches(&[text.to_owned()], &fare, "Fixture");
        assert!(quoted("Do you seek a passage to Venore for 150 gold?"));
        assert!(!quoted("Do you seek a passage to Venore for |TRAVELCOST|?"));
        assert!(!quoted("Do you seek a passage to Thais for 150 gold?"));
    }

    #[test]
    fn owner_service_prices_and_content_bindings_resolve() -> TestResult {
        let census = Census::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
        for (key, service) in &census.services {
            if service.offers.is_empty()
                && service.routes.is_empty()
                && !key.starts_with("oteryn:service.bank.")
                && !key.starts_with("oteryn:service.trade.")
            {
                service_price(key)?;
            }
        }
        assert_eq!(
            service_price("oteryn:service.promotion.eremo")?,
            ("promotion".into(), 20_000)
        );
        assert_eq!(
            service_price("oteryn:service.blessing.the_embrace_of_tibia")?,
            ("The Embrace of Tibia".into(), 16_000)
        );
        assert_eq!(
            service_price("oteryn:service.blessing.henricus")?,
            ("blessing".into(), 88_000)
        );
        Ok(())
    }
}
