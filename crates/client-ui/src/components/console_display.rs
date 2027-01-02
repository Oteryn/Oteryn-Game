use oteryn_client_runtime::chat::ChatLine;
use std::collections::BTreeMap;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsoleDisplay {
    pub font_px: u16,
    pub time: bool,
    pub seconds: bool,
    pub levels: bool,
}
impl Default for ConsoleDisplay {
    fn default() -> Self {
        Self {
            font_px: 11,
            time: true,
            seconds: false,
            levels: true,
        }
    }
}
impl ConsoleDisplay {
    pub fn valid(self) -> bool {
        (10..=32).contains(&self.font_px)
    }
    /// OTClient's `%H:%M` before a line; `time` is already in the player's local time.
    pub fn timestamp(self, time: u64) -> String {
        if !self.time {
            return String::new();
        }
        let (hours, minutes, seconds) = ((time / 3600) % 24, (time / 60) % 60, time % 60);
        if self.seconds {
            format!("{hours:02}:{minutes:02}:{seconds:02} ")
        } else {
            format!("{hours:02}:{minutes:02} ")
        }
    }
}
pub fn speaker(line: &ChatLine) -> Option<&str> {
    match line {
        ChatLine::Local {
            mode:
                oteryn_client_runtime::chat::ChatSpeechMode::MonsterSay
                | oteryn_client_runtime::chat::ChatSpeechMode::MonsterYell,
            ..
        } => None,
        ChatLine::Local { speaker_name, .. }
        | ChatLine::Private { speaker_name, .. }
        | ChatLine::Room { speaker_name, .. }
        | ChatLine::Party { speaker_name, .. } => Some(speaker_name),
        ChatLine::Guild(line) => Some(&line.speaker_name),
        ChatLine::PrivateChannel(line) => Some(&line.speaker_name),
        ChatLine::System { .. } | ChatLine::Dropped => None,
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub levels: BTreeMap<String, u32>,
    pub pending: Option<Vec<String>>,
    pub next_names: usize,
    queried: std::collections::BTreeSet<String>,
    speakers_changed: bool,
    retry_at: Option<std::time::Instant>,
    previous: Vec<ChatLine>,
    receipts: Vec<u64>,
    /// The arrival number of each line of `previous`, counted over the whole session.
    order: Vec<u64>,
    arrived: u64,
    /// For each line of `previous`, whether the ignore list refused it when it arrived.
    refused: Vec<bool>,
    /// The last lines of `previous` that the ignore list has not judged yet.
    unjudged: usize,
    /// The last lines of `previous` that came as events since the log was last observed.
    announced: usize,
}
impl Metadata {
    pub(super) fn begin_query(&mut self, names: Vec<String>) -> Option<Vec<u8>> {
        let payload = oteryn_client_runtime::chat::console::encode_names(&names)?;

        self.pending = Some(names);
        Some(payload)
    }

    pub fn finish_query(&mut self, names: &[String], accepted: bool) {
        if accepted {
            self.queried.extend(names.iter().cloned());
        } else {
            for name in names {
                self.queried.remove(name);
                self.levels.remove(name);
            }
            self.speakers_changed = true;
            self.retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
        }
    }
    /// Query new speakers once, including an unavailable level. Opening the console
    /// explicitly can still refresh a previously answered name.
    pub fn query_new_speakers(&mut self, lines: &[ChatLine]) -> Option<Vec<u8>> {
        if self.pending.is_some()
            || !self.speakers_changed
            || self
                .retry_at
                .is_some_and(|time| time > std::time::Instant::now())
        {
            return None;
        }
        let visible: std::collections::BTreeSet<_> = lines.iter().filter_map(speaker).collect();
        self.queried.retain(|name| visible.contains(name.as_str()));
        let names: Vec<_> = visible
            .into_iter()
            .filter(|name| !self.queried.contains(*name))
            .take(32)
            .map(str::to_owned)
            .collect();
        self.speakers_changed = names.len() == 32;
        if names.is_empty() {
            return None;
        }
        self.begin_query(names)
    }
    /// Capture receipt before retained-log coalescing can hide an identical new line.
    pub fn received(&mut self, line: &ChatLine, received_seconds: u64) {
        self.speakers_changed = true;
        let max = oteryn_client_runtime::chat::MAX_CHAT_LOG_LINES;
        if self.previous.len() >= max {
            let remove = self.previous.len() + 1 - max;
            self.previous.drain(..remove);
            self.receipts.drain(..remove);
            self.refused.drain(..remove);
            self.order.drain(..remove);
        }
        self.previous.push(line.clone());
        self.receipts.push(received_seconds);
        self.refused.push(false);
        self.arrived += 1;
        self.order.push(self.arrived);
        self.unjudged = (self.unjudged + 1).min(self.previous.len());
        self.announced = (self.announced + 1).min(self.previous.len());
    }
    /// Decides once for every line that arrived since the last call whether it stays hidden.
    pub(super) fn judge(&mut self, refuses: impl Fn(&ChatLine) -> bool) {
        let start = self
            .previous
            .len()
            .saturating_sub(std::mem::take(&mut self.unjudged));
        for (line, refused) in self.previous.iter().zip(&mut self.refused).skip(start) {
            *refused = refuses(line);
        }
    }
    /// How many chat lines have arrived.
    pub(super) fn arrived(&self) -> u64 {
        self.arrived
    }
    /// The arrival number of the line at this place of the log.
    pub fn order(&self, index: usize) -> u64 {
        self.order.get(index).copied().unwrap_or_default()
    }
    /// Whether the line at this place of the log was refused when it arrived.
    pub fn refused(&self, index: usize) -> bool {
        self.refused.get(index).copied().unwrap_or_default()
    }
    /// For a panel that shows single lines out of the log.
    pub fn forget_refusals(&mut self) {
        self.refused.clear();
    }
    /// The end of the log without the lines that were refused when they arrived.
    pub fn accepted(&self, lines: Vec<ChatLine>) -> Vec<ChatLine> {
        let Some(skip) = self
            .previous
            .len()
            .checked_sub(lines.len())
            .filter(|skip| self.previous[*skip..] == lines)
        else {
            return lines;
        };
        lines
            .into_iter()
            .enumerate()
            .filter(|(index, _)| !self.refused(skip + index))
            .map(|(_, line)| line)
            .collect()
    }
    pub fn reset_history(&mut self) {
        self.retry_at = None;
        self.queried.clear();
        self.speakers_changed = true;
        self.previous.clear();
        self.receipts.clear();
        self.order.clear();
        self.refused.clear();
        self.unjudged = 0;
        self.announced = 0;
        self.levels.clear();
    }
    pub fn observe(&mut self, lines: &[ChatLine], received_seconds: u64) {
        self.speakers_changed |= self.previous != lines;
        // The log is often observed before the events of its last lines come, so those lines
        // are here twice: the end that only repeats them is left out of the comparison.
        let overlap = |repeated: usize| {
            let kept = &self.previous[..self.previous.len() - repeated];
            (0..=kept.len().min(lines.len()))
                .rev()
                .find(|&n| kept[kept.len() - n..] == lines[..n])
                .unwrap_or(0)
        };
        let (overlap, repeated) = (0..=std::mem::take(&mut self.announced))
            .map(|repeated| (overlap(repeated), repeated))
            .max()
            .unwrap_or_default();
        let kept = self.previous.len() - repeated;
        let events: Vec<_> = self
            .previous
            .drain(kept..)
            .zip(self.order.drain(kept..))
            .collect();
        self.receipts.truncate(kept);
        self.refused.truncate(kept);
        self.unjudged = self.unjudged.saturating_sub(repeated);
        let old = self.receipts.len().saturating_sub(overlap);
        self.receipts = self.receipts[old..].to_vec();
        self.receipts.resize(lines.len(), received_seconds);
        self.refused = self.refused[old..].to_vec();
        self.refused.resize(lines.len(), false);
        self.order = self.order[old..].to_vec();
        while self.order.len() < lines.len() {
            self.arrived += 1;
            self.order.push(self.arrived);
        }
        // The events tell where a line stands between the notices.
        let mut end = lines.len();
        for (line, order) in events.into_iter().rev() {
            if let Some(index) = lines[..end].iter().rposition(|kept| *kept == line) {
                self.order[index] = order;
                end = index;
            }
        }
        let mut last = 0;
        for order in &mut self.order {
            last = last.max(*order);
            *order = last;
        }
        self.unjudged = self.unjudged.min(overlap) + lines.len() - overlap;
        self.previous = lines.to_vec();
        self.queried.retain(|name| {
            lines
                .iter()
                .any(|line| speaker(line) == Some(name.as_str()))
        });
        self.levels.retain(|name, _| {
            lines
                .iter()
                .any(|line| speaker(line) == Some(name.as_str()))
        });
    }
    pub(super) fn skip_receipts(&mut self, count: usize) {
        self.receipts.drain(..count.min(self.receipts.len()));
        self.refused.drain(..count.min(self.refused.len()));
        self.order.drain(..count.min(self.order.len()));
    }
    pub fn prefix(&self, display: ConsoleDisplay, index: usize) -> String {
        if !display.time {
            return String::new();
        }
        let Some(&time) = self.receipts.get(index) else {
            return String::new();
        };
        display.timestamp(time)
    }

    pub fn name(&self, display: ConsoleDisplay, name: &str) -> String {
        if display.levels
            && let Some(level) = self.levels.get(name)
        {
            return format!("{name} [{level}]");
        }
        name.to_owned()
    }
}
