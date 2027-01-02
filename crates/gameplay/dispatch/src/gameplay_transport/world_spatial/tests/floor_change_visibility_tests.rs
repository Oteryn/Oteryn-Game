//! A player who changes to a floor the observer does not see leaves the observer's view.
use super::*;

#[test]
fn a_player_on_a_hidden_floor_leaves_the_old_floor_view_and_enters_it_again() {
    let mut view = SessionVisibility::default();
    let here = at(1, VisibleKind::Player, 101, 100, 7);
    // The ground observer sees no underground floor.
    let below = ChannelEntity {
        position: ActorPosition {
            floor: 8,
            ..here.position
        },
        revision: 1,
        ..here
    };
    let back = ChannelEntity {
        revision: 2,
        ..here
    };
    let snapshot = view
        .snapshot(&channel([here]), &mut no_handles)
        .expect("snapshot");
    assert_eq!(identities(&snapshot.entities), [id(0), id(1)]);

    let VisibilityUpdate::Delta(gone) = view
        .refresh(&channel([below]), &mut no_handles)
        .expect("floor change")
    else {
        panic!("expected a delta");
    };
    assert_eq!(gone.leave, [snapshot.entities[1].entity]);
    assert!(gone.enter.is_empty() && gone.update.is_empty());
    assert_eq!(
        view.refresh(&channel([below]), &mut no_handles),
        Ok(VisibilityUpdate::Unchanged)
    );

    let VisibilityUpdate::Delta(returned) = view
        .refresh(&channel([back]), &mut no_handles)
        .expect("return")
    else {
        panic!("expected a delta");
    };
    assert_eq!(identities(&returned.enter), [id(1)]);
    assert!(returned.leave.is_empty() && returned.update.is_empty());
}
