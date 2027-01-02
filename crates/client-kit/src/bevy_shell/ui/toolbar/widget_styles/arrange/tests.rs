//! Each rule of the arrangement on a live node, and the node after the rule is gone.
use super::super::{Current, install_defaults, parse};
use super::*;
type TestResult = Result<(), &'static str>;

fn app() -> App {
    let mut app = App::new();
    install_defaults(&mut app);
    app
}
fn node(app: &App, entity: Entity) -> Result<&Node, &'static str> {
    app.world().get::<Node>(entity).ok_or("node")
}
fn rules(app: &mut App, raw: &str) -> TestResult {
    app.world_mut().resource_mut::<Current>().0 = parse(raw).ok_or("sheet")?;
    app.update();
    Ok(())
}

#[test]
fn each_rule_is_applied_and_taken_back() -> TestResult {
    let base = Node {
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::End,
        align_items: AlignItems::End,
        align_self: AlignSelf::End,
        flex_wrap: FlexWrap::Wrap,
        flex_grow: 2.,
        ..default()
    };
    type Change = fn(&mut Node);
    let cases: [(&str, Change); 17] = [
        (r#""shrink":0"#, |n| n.flex_shrink = 0.),
        (r#""basis":"auto""#, |n| n.flex_basis = Val::Auto),
        (r#""basis":"25%""#, |n| n.flex_basis = percent(25.)),
        (r#""overflow":"scroll_y""#, |n| {
            n.overflow = Overflow::scroll_y()
        }),
        (r#""align_content":"flex_end""#, |n| {
            n.align_content = AlignContent::FlexEnd;
        }),
        (r#""width":"100%","height":"auto""#, |n| {
            n.width = percent(100.)
        }),
        (r#""margin":[0,"auto",-3,1.5]"#, |n| {
            n.margin = UiRect::new(px(1.5), auto(), px(0.), px(-3.));
        }),
        (r#""flow":"row_reverse""#, |n| {
            n.flex_direction = FlexDirection::RowReverse;
        }),
        (r#""flow":"row""#, |n| n.flex_direction = FlexDirection::Row),
        (r#""justify":"space_between""#, |n| {
            n.justify_content = JustifyContent::SpaceBetween;
        }),
        (r#""align":"center""#, |n| {
            n.align_items = AlignItems::Center;
        }),
        (r#""align_self":"stretch""#, |n| {
            n.align_self = AlignSelf::Stretch;
        }),
        (r#""wrap":false"#, |n| n.flex_wrap = FlexWrap::NoWrap),
        (r#""grow":0.5"#, |n| n.flex_grow = 0.5),
        (r#""hidden":true"#, |n| n.display = Display::None),
        (r#""hidden":false"#, |_| {}),
        (r#""position":"absolute","left":7"#, |n| {
            n.position_type = PositionType::Absolute;
            n.left = px(7.);
        }),
    ];
    for (rule, change) in cases {
        let mut app = app();
        let id = app
            .world_mut()
            .spawn((Name::new("part"), base.clone()))
            .id();
        app.update();
        rules(&mut app, &format!(r#"{{"part":{{{rule}}}}}"#))?;
        let mut wanted = base.clone();
        change(&mut wanted);
        assert_eq!(node(&app, id)?, &wanted, "{rule}");
        rules(&mut app, "{}")?;
        assert_eq!(node(&app, id)?, &base, "{rule}");
        assert!(app.world().get::<Hidden>(id).is_none());
    }
    Ok(())
}

#[test]
fn the_sides_come_and_go_with_the_absolute_place() -> TestResult {
    let mut app = app();
    let base = Node {
        position_type: PositionType::Absolute,
        left: px(300.),
        ..default()
    };
    let id = app
        .world_mut()
        .spawn((Name::new("part"), base.clone()))
        .id();
    rules(&mut app, r#"{"part":{"position":"relative","left":5}}"#)?;
    assert_eq!(node(&app, id)?.left, Val::Auto);
    // The number was there before the place became absolute again.
    rules(&mut app, r#"{"part":{"position":"absolute","left":5}}"#)?;
    assert_eq!(node(&app, id)?.left, px(5.));
    rules(&mut app, "{}")?;
    assert_eq!(node(&app, id)?, &base);
    Ok(())
}

#[test]
fn a_hidden_node_stays_hidden_when_the_game_shows_it() -> TestResult {
    let mut app = app();
    let id = app
        .world_mut()
        .spawn((
            Name::new("part"),
            Node {
                display: Display::None,
                ..default()
            },
        ))
        .id();
    rules(&mut app, r#"{"part":{"hidden":true}}"#)?;
    app.world_mut().get_mut::<Node>(id).ok_or("node")?.display = Display::Grid;
    app.update();
    assert_eq!(node(&app, id)?.display, Display::None);
    rules(&mut app, "{}")?;
    assert_eq!(node(&app, id)?.display, Display::Grid);
    Ok(())
}

#[test]
fn siblings_follow_their_order_and_get_the_one_of_the_code_back() -> TestResult {
    let mut app = app();
    let parent = app.world_mut().spawn(Node::default()).id();
    let child = |app: &mut App, name: &'static str| {
        app.world_mut()
            .spawn((Name::new(name), Node::default(), ChildOf(parent)))
            .id()
    };
    let [a, b, c] = ["a", "b", "c"].map(|name| child(&mut app, name));
    let shown = |app: &App| app.world().get::<Children>(parent).map(|c| c.to_vec());
    app.update();
    rules(&mut app, r#"{"a":{"order":1},"c":{"order":-1}}"#)?;
    assert_eq!(shown(&app), Some(vec![c, b, a]));
    // A new child stands behind the others that have no order of their own.
    let d = child(&mut app, "d");
    app.update();
    assert_eq!(shown(&app), Some(vec![c, b, d, a]));
    app.world_mut().entity_mut(b).despawn();
    app.update();
    assert_eq!(shown(&app), Some(vec![c, d, a]));
    rules(&mut app, "{}")?;
    assert_eq!(shown(&app), Some(vec![a, c, d]));
    assert!(app.world().get::<CodeOrder>(parent).is_none());
    Ok(())
}

#[test]
fn a_wrong_word_or_number_is_refused() {
    for raw in [
        r#"{"a":{"flow":"up"}}"#,
        r#"{"a":{"grow":17}}"#,
        r#"{"a":{"grow":-1}}"#,
        r#"{"a":{"order":40000}}"#,
        r#"{"a":{"position":"fixed"}}"#,
    ] {
        assert!(parse(raw).is_none(), "{raw}");
    }
}
