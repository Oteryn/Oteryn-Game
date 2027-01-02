//! A click farther away than one walk command reaches. As in OTClient, the client finds the way
//! over the explored minimap; it then sends that way to the server piece by piece.
use crate::play::feature_local_minimap::state::{Known, Minimap};
use oteryn_session::ActorPosition;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

type Cell = (i32, i32);

/// The server finds a way to a tile at most this far from the player, along each axis.
pub(super) const REACH: u32 = 12;
/// The next piece goes out when the player is this near the end of the last one.
const NEXT_PIECE: u32 = 2;
/// How far beside the piece the server may lead the player around something in the way.
const DETOUR: i32 = 3;
/// Searches of one walk; each search over unexplored ground ends where the explored ground does.
const MAX_SEARCHES: u32 = 64;

/// As OTClient's `newFindPath`: the cells of one search, and the unexplored cells in a row.
const MAX_CELLS: u32 = 50_000;
const MAX_UNSEEN: u8 = 50;
/// The cells one frame looks at, so that a long search does not hold the frame.
const CELLS_PER_FRAME: u32 = 1_000;
const STEP: u32 = 100;
const UNSEEN_STEP: u32 = 400;
/// Stairs, holes and doors are walked over only when the way around is long.
const STAIRS_STEP: u32 = 1_000;
const DIAGONAL: u32 = 3;

#[derive(Debug, Clone, Copy)]
struct Node {
    cost: u32,
    unseen: u8,
    from: Cell,
    done: bool,
}

#[derive(Debug, Clone)]
struct Search {
    goal: Cell,
    start: Cell,
    nodes: HashMap<Cell, Node>,
    open: BinaryHeap<Reverse<(u32, u32, Cell)>>,
    looked_at: u32,
}

enum Found {
    Searching,
    NoWay,
    /// The way after the start, and whether it reaches the goal.
    Way(Vec<Cell>, bool),
}

impl Search {
    fn new(start: Cell, goal: Cell) -> Self {
        let left = distance_cost(start, goal);
        Self {
            goal,
            start,
            nodes: HashMap::from([(
                start,
                Node {
                    cost: 0,
                    unseen: 0,
                    from: start,
                    done: false,
                },
            )]),
            open: BinaryHeap::from([Reverse((left, left, start))]),
            looked_at: 0,
        }
    }

    fn advance(&mut self, map: &Minimap, floor: i16, refused: &[Cell]) -> Found {
        for _ in 0..CELLS_PER_FRAME {
            let Some(Reverse((_, _, cell))) = self.open.pop() else {
                return Found::NoWay;
            };
            let Some(node) = self.nodes.get_mut(&cell) else {
                continue;
            };
            if node.done {
                continue;
            }
            node.done = true;
            let node = *node;
            if cell == self.goal {
                return self.way(map, floor);
            }
            self.looked_at += 1;
            if self.looked_at > MAX_CELLS {
                return Found::NoWay;
            }
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if (dx, dy) != (0, 0) {
                        self.reach(map, floor, refused, node, cell, (dx, dy));
                    }
                }
            }
        }
        Found::Searching
    }

    fn reach(
        &mut self,
        map: &Minimap,
        floor: i16,
        refused: &[Cell],
        node: Node,
        from: Cell,
        (dx, dy): Cell,
    ) {
        let next = (from.0 + dx, from.1 + dy);
        if u16::try_from(next.0).is_err()
            || u16::try_from(next.1).is_err()
            || refused.contains(&next)
        {
            return;
        }
        let (step, unseen) = match map.known(floor, next.0, next.1) {
            Known::Blocked => return,
            Known::Ground => (STEP, 0),
            Known::Stairs if next == self.goal => (STEP, 0),
            Known::Stairs => (STAIRS_STEP, 0),
            Known::Unseen if node.unseen >= MAX_UNSEEN => return,
            Known::Unseen => (UNSEEN_STEP, node.unseen + 1),
        };
        let step = if dx != 0 && dy != 0 {
            step * DIAGONAL
        } else {
            step
        };
        let cost = node.cost + step;
        if self
            .nodes
            .get(&next)
            .is_some_and(|known| known.done || known.cost <= cost)
        {
            return;
        }
        self.nodes.insert(
            next,
            Node {
                cost,
                unseen,
                from,
                done: false,
            },
        );
        let left = distance_cost(next, self.goal);
        self.open.push(Reverse((cost + left, left, next)));
    }

    /// The way found, only as far as the ground is explored.
    fn way(&self, map: &Minimap, floor: i16) -> Found {
        let mut cells = Vec::new();
        let mut cell = self.goal;
        while cell != self.start {
            cells.push(cell);
            let Some(node) = self.nodes.get(&cell) else {
                return Found::NoWay;
            };
            cell = node.from;
        }
        cells.reverse();
        let explored = cells
            .iter()
            .position(|&(x, y)| map.known(floor, x, y) == Known::Unseen)
            .unwrap_or(cells.len());
        let whole = explored == cells.len();
        cells.truncate(explored);
        if cells.is_empty() {
            Found::NoWay
        } else {
            Found::Way(cells, whole)
        }
    }
}

fn distance_cost(from: Cell, to: Cell) -> u32 {
    (from.0.abs_diff(to.0) + from.1.abs_diff(to.1)) * STEP
}

fn within(from: Cell, to: Cell, reach: u32) -> bool {
    from.0.abs_diff(to.0) <= reach && from.1.abs_diff(to.1) <= reach
}

/// The piece on its way: indices of the path, and the corners of the area it stays in.
#[derive(Debug, Clone, Copy)]
struct Piece {
    first: usize,
    last: usize,
    low: Cell,
    high: Cell,
    /// The player reached its end before the server answered.
    arrived: bool,
}

#[derive(Debug, Clone)]
enum Plan {
    Search(Search),
    Walk {
        way: Vec<Cell>,
        whole: bool,
        piece: Option<Piece>,
    },
}

/// What the mailbox says about the walk command: its goal before and after this frame's own
/// position was compared with it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sent {
    pub before: Option<ActorPosition>,
    pub after: Option<ActorPosition>,
    pub pending: bool,
    pub no_path: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    Wait,
    Send(ActorPosition),
    NoWay,
    /// Arrived, or something else took over the walk.
    End,
}

#[derive(Debug, Clone)]
pub(in crate::play) struct LongWalk {
    pub(super) floor: i16,
    goal: Cell,
    plan: Plan,
    /// Tiles the server found no way to.
    refused: Vec<Cell>,
    refusals: u8,
    searches: u32,
}

impl LongWalk {
    pub(super) fn new(own: Cell, goal: Cell, floor: i16) -> Self {
        Self {
            floor,
            goal,
            plan: Plan::Search(Search::new(own, goal)),
            refused: Vec::new(),
            refusals: 0,
            searches: 1,
        }
    }

    /// Whether the walk has sent nothing on the way it now looks for.
    pub(super) const fn is_new(&self) -> bool {
        matches!(self.plan, Plan::Search(_))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn goal(&self) -> ActorPosition {
        ActorPosition {
            x: self.goal.0,
            y: self.goal.1,
            floor: self.floor,
        }
    }

    pub(super) fn advance(&mut self, own: Cell, sent: Sent, map: &Minimap) -> Next {
        if let Plan::Search(search) = &mut self.plan {
            if self.refused.contains(&self.goal)
                || map.known(self.floor, self.goal.0, self.goal.1) == Known::Blocked
            {
                return Next::NoWay;
            }
            match search.advance(map, self.floor, &self.refused) {
                Found::Searching => return Next::Wait,
                Found::NoWay => return Next::NoWay,
                Found::Way(way, whole) => {
                    self.plan = Plan::Walk {
                        way,
                        whole,
                        piece: None,
                    };
                }
            }
        }
        let Plan::Walk { way, whole, piece } = &mut self.plan else {
            return Next::Wait;
        };
        let Some(current) = *piece else {
            return match next_piece(way, 0, own) {
                Some(next) => {
                    *piece = Some(next);
                    self.send(next.last)
                }
                // The player walked on during a long search.
                None => self.search_again(own),
            };
        };
        let Some(&end) = way.get(current.last) else {
            return Next::End;
        };
        let end_position = ActorPosition {
            x: end.0,
            y: end.1,
            floor: self.floor,
        };
        match sent.before {
            _ if current.arrived => {}
            None if sent.no_path && !sent.pending => return self.refusal(own, current),
            Some(goal) if goal == end_position => {}
            _ => return Next::End,
        }
        let arrived = current.arrived || own == end;
        if arrived && sent.pending {
            *piece = Some(Piece { arrived, ..current });
            return Next::Wait;
        }
        let more = current.last + 1 < way.len();
        if arrived && !more {
            return if *whole {
                Next::End
            } else {
                self.search_again(own)
            };
        }
        if !arrived {
            // A floor change, a teleport or the last retry of a blocked walk.
            if sent.after.is_none()
                || own.0 < current.low.0 - DETOUR
                || own.1 < current.low.1 - DETOUR
                || own.0 > current.high.0 + DETOUR
                || own.1 > current.high.1 + DETOUR
            {
                return Next::End;
            }
            if !more || sent.pending || !within(own, end, NEXT_PIECE) {
                return Next::Wait;
            }
        }
        match next_piece(way, current.last + 1, own) {
            Some(next) => {
                *piece = Some(next);
                self.refusals = 0;
                self.send(next.last)
            }
            None => Next::Wait,
        }
    }

    fn send(&self, index: usize) -> Next {
        match &self.plan {
            Plan::Walk { way, .. } => way.get(index).map_or(Next::End, |&(x, y)| {
                Next::Send(ActorPosition {
                    x,
                    y,
                    floor: self.floor,
                })
            }),
            Plan::Search(_) => Next::Wait,
        }
    }

    /// The server found no way to the end of a piece: first a nearer tile of the way, then
    /// another way, then the walk ends.
    fn refusal(&mut self, own: Cell, current: Piece) -> Next {
        self.refusals += 1;
        if let Plan::Walk { way, piece, .. } = &mut self.plan {
            if let Some(&end) = way.get(current.last)
                && !self.refused.contains(&end)
            {
                self.refused.push(end);
            }
            if self.refusals == 1 && current.last > current.first {
                let last = current.first + (current.last - current.first) / 2;
                *piece = Some(Piece { last, ..current });
                return self.send(last);
            }
        }
        if self.refusals > 2 {
            return Next::NoWay;
        }
        self.refusals = 2;
        self.search_again(own)
    }

    fn search_again(&mut self, own: Cell) -> Next {
        self.searches += 1;
        if own == self.goal {
            return Next::End;
        }
        if self.searches > MAX_SEARCHES {
            return Next::NoWay;
        }
        self.plan = Plan::Search(Search::new(own, self.goal));
        Next::Wait
    }
}

/// The longest stretch of the way from `first` on that stays within the server's reach of `own`.
fn next_piece(way: &[Cell], first: usize, own: Cell) -> Option<Piece> {
    let stretch = way
        .get(first..)?
        .iter()
        .take_while(|cell| within(own, **cell, REACH));
    let mut piece: Option<Piece> = None;
    for (index, &(x, y)) in stretch.enumerate() {
        let (low, high) = piece.map_or((own, own), |piece| (piece.low, piece.high));
        piece = Some(Piece {
            first,
            last: first + index,
            low: (low.0.min(x), low.1.min(y)),
            high: (high.0.max(x), high.1.max(y)),
            arrived: false,
        });
    }
    piece
}
