use super::*;
use std::cell::{Cell, RefCell};
use std::pin::Pin;
use std::task::{Context, Waker};

/// A gameplay loop that ends when it is told to. A poll after its end fails the test.
struct Loop<'a> {
    name: &'static str,
    end: &'a Cell<Option<Result<(), &'static str>>>,
    polls: &'a RefCell<Vec<&'static str>>,
    ended: bool,
}

impl Future for Loop<'_> {
    type Output = Result<(), &'static str>;

    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        assert!(!self.ended, "{} is polled after its end", self.name);
        self.polls.borrow_mut().push(self.name);
        match self.end.get() {
            Some(result) => {
                self.ended = true;
                Poll::Ready(result)
            }
            None => Poll::Pending,
        }
    }
}

#[test]
fn the_end_of_one_channel_is_seen_and_both_are_flushed() {
    let (first, second) = (Cell::new(None), Cell::new(None));
    let polls = RefCell::new(Vec::new());
    let one = |name, end| {
        Box::pin(Loop {
            name,
            end,
            polls: &polls,
            ended: false,
        })
    };
    let mut loops = GameplayLoops::new(vec![one("first", &first), one("second", &second)]);
    let mut context = Context::from_waker(Waker::noop());
    let mut error = None;
    assert!(!loops.drive(&mut context, &mut error));
    assert!(!loops.flushed(&[false, false]));

    // The second Channel ends: the supervisor hears it at once and the first one still runs.
    second.set(Some(Err("second failed")));
    assert!(loops.drive(&mut context, &mut error));
    assert!(loops.ended(1) && !loops.ended(0) && !loops.all_ended());
    // The Channel that still runs owes its last position flush.
    assert!(!loops.flushed(&[false, false]));
    assert!(loops.flushed(&[true, false]));

    // Its loop is polled until it ends, and the first error is the one that stays.
    first.set(Some(Err("first failed")));
    assert!(loops.drive(&mut context, &mut error));
    assert!(loops.all_ended());
    assert!(!loops.drive(&mut context, &mut error));
    assert_eq!(error, Some("second failed"));
    assert_eq!(
        *polls.borrow(),
        ["first", "second", "first", "second", "first"]
    );
}

#[test]
fn finishing_waits_for_every_channel() {
    let (first, second) = (Cell::new(Some(Ok(()))), Cell::new(None));
    let polls = RefCell::new(Vec::new());
    let one = |name, end| {
        Box::pin(Loop {
            name,
            end,
            polls: &polls,
            ended: false,
        })
    };
    let mut loops = GameplayLoops::new(vec![one("first", &first), one("second", &second)]);
    let mut context = Context::from_waker(Waker::noop());
    {
        let mut finish = Box::pin(loops.finish());
        assert!(finish.as_mut().poll(&mut context).is_pending());
        second.set(Some(Ok(())));
        assert!(finish.as_mut().poll(&mut context).is_ready());
    }
    assert!(loops.all_ended());
}

#[test]
fn a_channel_job_ends_with_its_last_channel() {
    let open = [Cell::new(true), Cell::new(false)];
    let mut jobs = Box::pin(every(
        open.iter()
            .map(|open| {
                Box::pin(poll_fn(move |_| {
                    if open.get() {
                        Poll::Pending
                    } else {
                        Poll::Ready(())
                    }
                }))
            })
            .collect(),
    ));
    let mut context = Context::from_waker(Waker::noop());
    assert!(jobs.as_mut().poll(&mut context).is_pending());
    open[0].set(false);
    assert!(jobs.as_mut().poll(&mut context).is_ready());
}
