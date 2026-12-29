//! The forms of `house.otui`, which take the place of the list until they are sent or left.
use super::{
    captions::{action_question, bid_information, bid_question, caption},
    show::information,
    widgets::{Build, HEADING, LABEL, TEXT},
    *,
};
use crate::bevy_shell::game_ui::parts::{SearchSpec, ask, combo, search};
use bevy::{
    input_focus::tab_navigation::TabIndex,
    text::{EditableTextFilter, LineBreak, TextCursorStyle},
    ui_widgets::TextInput,
};

/// The texts below the fields that say what is wrong.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Parts {
    pub date: Option<Entity>,
    pub owner: Option<Entity>,
}

/// A single-line field of a form.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
enum Field {
    Bid,
    Price,
    Owner,
}
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
enum DatePart {
    Year,
    Month,
    Day,
}
#[derive(Clone, Copy, Component, Debug)]
struct Lists;
/// The guilds and ranks of the open access list.
#[derive(Clone, Copy, Component, Debug)]
pub(super) struct Ranks;

fn title(act: Act) -> [&'static str; 2] {
    match act {
        Act::Bid => ["Place Your Bid", "Auction Information"],
        Act::MoveOut => ["Select Move Date", "Move Information"],
        Act::Cancel => ["Cancel House Transfer", "Transfer Information"],
        Act::Accept => ["Accept House Transfer", "Transfer Information"],
        Act::Reject => ["Reject House Transfer", "Transfer Information"],
        Act::Lists => ["Edit House List", ""],
        _ => ["Transfer House", "Transfer Information"],
    }
}
fn advice(act: Act) -> &'static str {
    match act {
        Act::MoveOut => {
            "All items you have left in the house will be automatically\nsent to your inbox."
        }
        Act::Transfer => {
            "Please remember to take your personal belongings out of\nthe house before you move out. Items remaining in the\nhouse are sent to your inbox before the transfer."
        }
        Act::Cancel => "If you want to keep this house, click on \"Cancel Transfer\".",
        Act::Accept => {
            "Make sure to have enough gold in your bank account to\npay the costs for this house transfer and the next rent.\nRemember to edit the door rights as only the guest list\nwill be reset after the transfer!"
        }
        Act::Reject => "Reject the transfer if you do not want the house\ntransferred to you.",
        _ => "",
    }
}

fn below(top: f32) -> Node {
    Node {
        margin: UiRect::top(px(top)),
        flex_shrink: 0.,
        ..default()
    }
}

impl Build<'_, '_, '_> {
    /// A labelled line of a form.
    fn line(&mut self, form: Entity, label: &'static str) -> Entity {
        let row = self.row(form, 5.);
        self.commands
            .entity(row)
            .entry::<Node>()
            .and_modify(|mut node| node.margin.top = px(4.));
        self.label(row, caption(label), 90.);
        row
    }
    fn field(&mut self, row: Entity, field: Field, text: &str, width: f32) {
        let max = match field {
            Field::Owner => 29,
            Field::Bid | Field::Price => 15,
        };
        let entity = search(
            self.commands,
            self.skins,
            row,
            SearchSpec {
                text,
                width: px(width),
                max,
                ..default()
            },
        );
        self.commands
            .entity(entity)
            .try_insert((
                Name::new(match field {
                    Field::Bid => "cyclopedia.houses.bid",
                    Field::Price => "cyclopedia.houses.price",
                    Field::Owner => "cyclopedia.houses.owner",
                }),
                field,
            ))
            .observe(typed);
        if field != Field::Owner {
            self.commands
                .entity(entity)
                .try_insert(EditableTextFilter::new(|letter| letter.is_ascii_digit()));
            self.gold(row);
        }
    }
    fn date(&mut self, form: Entity, label: &'static str, date: Date) -> Entity {
        let row = self.line(form, label);
        let years = [date.base, date.base + 1].map(|year| year.to_string());
        let numbers = |last: u8| (1..=last).map(|number| format!("{number:02}")).collect();
        for (name, part, options, selected, width) in [
            (
                "cyclopedia.houses.year",
                DatePart::Year,
                years.to_vec(),
                date.year,
                70.,
            ),
            (
                "cyclopedia.houses.month",
                DatePart::Month,
                numbers(12),
                date.month,
                51.,
            ),
            (
                "cyclopedia.houses.day",
                DatePart::Day,
                numbers(31),
                date.day,
                50.,
            ),
        ] {
            if part != DatePart::Year {
                self.text(row, "-", LABEL, Node::default());
            }
            let entity = combo(self.commands, self.skins, row, options, selected, width);
            self.commands
                .entity(entity)
                .try_insert((Name::new(name), part))
                .observe(dated);
        }
        self.problem(form)
    }
    /// The place below a field for what is wrong with it.
    fn problem(&mut self, form: Entity) -> Entity {
        let text = self.text(
            form,
            "",
            TEXT,
            Node {
                display: Display::None,
                margin: UiRect::left(px(95.)),
                flex_shrink: 0.,
                ..default()
            },
        );
        self.commands
            .entity(text)
            .try_insert(TextColor(Color::srgb_u8(217, 82, 82)));
        text
    }
    fn lists(&mut self, form: Entity, state: &HouseWindow) {
        let row = self.line(form, "List:");
        let names = ["Guest List", "Subowner List", "Door where you stand"];
        let entity = combo(
            self.commands,
            self.skins,
            row,
            names.map(|name| caption(name).to_owned()).to_vec(),
            state.draft.list,
            180.,
        );
        self.commands
            .entity(entity)
            .try_insert((Name::new("cyclopedia.houses.access"), Lists))
            .observe(list_chosen);
        if !state.list_loaded {
            return;
        }
        let players = state.panel.fields[4].split_whitespace().count();
        let text = format!("{} {players}", caption("Players on this list:"));
        self.text(form, &text, TEXT, below(6.));
        if !state.panel.model.guild_acl_selected {
            return;
        }
        let hint = caption("Guilds and ranks, one per line: @Guild or Rank@Guild");
        self.text(form, hint, LABEL, below(6.));
        let mut editor = EditableText::new(state.panel.fields[7].replace("\r\n", "\n"));
        editor.allow_newlines = true;
        editor.max_characters = Some(8192);
        editor.visible_lines = Some(6.);
        self.commands.spawn((
            Ranks,
            Name::new("cyclopedia.houses.ranks"),
            editor,
            TextInput,
            TabIndex(0),
            TextCursorStyle::default(),
            TextLayout::linebreak(LineBreak::WordOrCharacter),
            source::font(self.skins.font.clone(), false),
            widgets::grey(TEXT),
            source::frame(self.skins.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                height: px(96.),
                flex_shrink: 0.,
                padding: px(4.).all(),
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(form),
        ));
    }
}

pub(super) fn build(
    build: &mut Build,
    form: Entity,
    act: Act,
    house: &House,
    state: &HouseWindow,
) -> Parts {
    let [name, heading] = title(act);
    let mut parts = Parts::default();
    let top = Node {
        align_self: AlignSelf::Center,
        flex_shrink: 0.,
        ..default()
    };
    build.text(form, caption(name), LABEL, top);
    information(build, form, house);
    if !heading.is_empty() {
        build.text(form, caption(heading), HEADING, below(5.));
    }
    let draft = &state.draft;
    match act {
        Act::Bid => {
            if house.bid.is_none() {
                build.text(form, caption("There is no bid so far."), TEXT, below(3.));
            }
            for fact in house.auction_facts() {
                build.fact(form, &fact, 90.);
            }
            let row = build.line(form, "Set bid limit:");
            build.field(row, Field::Bid, &draft.bid, 100.);
            let text = bid_information(house.bid.map(|bid| bid.1), house.rent);
            build.text(form, &text, TEXT, below(10.));
        }
        Act::MoveOut => parts.date = Some(build.date(form, "Move Date:", draft.date)),
        Act::Transfer => {
            parts.date = Some(build.date(form, "Transfer Date:", draft.date));
            let row = build.line(form, "New Owner:");
            build.field(row, Field::Owner, &draft.owner, 193.);
            parts.owner = Some(build.problem(form));
            let row = build.line(form, "Transfer Price:");
            build.field(row, Field::Price, &draft.price, 100.);
        }
        Act::Lists => build.lists(form, state),
        _ => {
            for fact in house.transfer_facts() {
                build.fact(form, &fact, 90.);
            }
        }
    }
    if !advice(act).is_empty() {
        build.text(form, caption(advice(act)), TEXT, below(10.));
    }
    let foot = build.node(
        form,
        Node {
            width: percent(100.),
            margin: UiRect::top(auto()),
            flex_shrink: 0.,
            flex_direction: FlexDirection::RowReverse,
            column_gap: px(7.),
            ..default()
        },
    );
    build.button(foot, Act::Back, Act::Back.button());
    if act != Act::Lists {
        build.button(foot, Act::Submit, act.button());
    } else if state.list_loaded {
        if state.panel.model.guild_acl_selected {
            build.button(foot, Act::Submit, Act::Submit.button());
        }
        build.button(foot, Act::RemovePlayers, Act::RemovePlayers.button());
    }
    parts
}

fn typed(event: On<ValueChange<String>>, fields: Query<&Field>, mut state: ResMut<HouseWindow>) {
    let value = event.value.clone();
    match fields.get(event.source) {
        Ok(Field::Bid) => state.draft.bid = value,
        Ok(Field::Price) => state.draft.price = value,
        Ok(Field::Owner) => state.draft.owner = value,
        Err(_) => {}
    }
}

fn dated(
    event: On<ValueChange<usize>>,
    parts: Query<&DatePart>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.source) {
        return;
    }
    let date = &mut state.draft.date;
    match parts.get(event.source) {
        Ok(DatePart::Year) => date.year = event.value,
        Ok(DatePart::Month) => date.month = event.value,
        Ok(DatePart::Day) => date.day = event.value,
        Err(_) => {}
    }
}

fn list_chosen(
    event: On<ValueChange<usize>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
    guard: ModalGuard,
) {
    if ready(&owner, &state, &guard, event.source) && state.form == Some(Act::Lists) {
        state.draft.list = event.value;
        state.read_list = true;
        state.list_loaded = false;
        state.drawing = state.drawing.wrapping_add(1);
        state.notice.clear();
    }
}

/// Acts on a pressed button of a form once the typed or pasted text has reached its field.
pub(super) fn submit(
    mut commands: Commands,
    skins: Res<Skins>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
    guard: ModalGuard,
    fields: Query<(Entity, &EditableText, Has<Ranks>)>,
    parents: Query<&ChildOf>,
) {
    if state.asked.is_none()
        && let Some(question) = state.question.take()
    {
        // The house or the session it asked about is gone.
        commands.entity(question).try_despawn();
    }
    let (Some((act, waiting)), Some(view), Some(play)) = (state.act, state.view, &owner.play)
    else {
        return;
    };
    if !guard.allows(view.overlay) || owner.modal_active() {
        state.act = None;
        return;
    }
    let mut own = fields.iter().filter(|(field, ..)| {
        parents
            .iter_ancestors(*field)
            .any(|parent| parent == view.form)
    });
    if own.any(|(_, field, _)| crate::bevy_shell::pending_text::editing(field)) {
        state.act = Some((act, 2));
        return;
    }
    // The state reads a field in the frame after the last edit.
    if waiting > 0 {
        state.act = Some((act, waiting - 1));
        return;
    }
    state.act = None;
    let Some(house) = state.house().cloned() else {
        return;
    };
    let link = &play.link;
    let (asked, question) = match (act, state.form) {
        (Act::KeepHouse, _) => match state.sale(link, act, &house) {
            Some(asked) => asked,
            None => return,
        },
        (Act::Submit, Some(Act::Bid)) => {
            let Some(limit) = state
                .draft
                .bid
                .parse::<u64>()
                .ok()
                .filter(|limit| *limit > 0)
            else {
                return;
            };
            (
                Asked::Bid(limit),
                bid_question(&house.name, limit, house.rent),
            )
        }
        (Act::Submit, Some(Act::Lists)) => {
            let ranks = fields.iter().find(|field| field.2);
            if state.list_loaded
                && let Some((_, ranks, _)) = ranks
            {
                let text = ranks.value().to_string();
                let door = state.draft.door.clone();
                let selection = [16, 17, 19][state.draft.list.min(2)];
                state.change(link, selection, |fields| {
                    fields[5] = door;
                    fields[7] = text;
                });
                state.saving(link);
            }
            return;
        }
        (Act::Submit, Some(form)) => match state.sale(link, form, &house) {
            Some(asked) => asked,
            None => return,
        },
        (Act::RemovePlayers, Some(Act::Lists)) if state.list_loaded => (
            Asked::Players,
            caption("Do you really want to remove all players from this list?").to_owned(),
        ),
        _ => return,
    };
    state.notice.clear();
    state.asked = Some(asked);
    let title = caption("Confirm House Action");
    state.question = Some(ask(&mut commands, &skins, view.overlay, title, &question));
}

impl HouseWindow {
    /// Prepares an ownership action with the terms its question names.
    fn sale(
        &mut self,
        link: &crate::play::PlayLink,
        act: Act,
        house: &House,
    ) -> Option<(Asked, String)> {
        let action = act.sale()?;
        let mut terms = house.terms();
        let mut fields = <[String; 3]>::default();
        if matches!(act, Act::MoveOut | Act::Transfer) {
            terms.due = self.draft.date.due(self.now())?;
            fields[1] = self.draft.date.text();
        }
        if act == Act::Transfer {
            terms.person = self.draft.owner.trim().to_owned();
            terms.price = self.draft.price.parse().ok()?;
            fields[0].clone_from(&terms.person);
            fields[2] = terms.price.to_string();
        }
        let live = link.house_ownership_panel().model;
        let index = live
            .data()
            .and_then(|data| data.rows.iter().position(|row| row.house == house.id));
        let review = index
            .ok_or("Select a house")
            .and_then(|index| link.house_ownership_select(index))
            .map_err(str::to_owned)
            .and_then(|()| link.house_ownership_review(action, fields));
        match review {
            Ok(review) => Some((Asked::Sale(act, review), action_question(act, &terms))),
            Err(message) => {
                self.notice = message;
                None
            }
        }
    }
}
