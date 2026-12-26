# Boss fight rows: additions

Adds to `S/audit/boss-fights-format.md`. Rows: `S/lg/boss-fights-rows-2.json`. The format fields are read from commits sha1 to sha4; the rows were checked only by the script `S/lg/check.py`, not by the Rust validator.
`P` = `{"x","y","floor"}` with a negative floor. Creatures, marks and counters must be named by the fight (monsters, `native`, `joins`, or an action that brings or sets them).

## Boss room
| field | meaning |
|---|---|
| `open: true` + `begins` | what starts it: `"use"`, `"tool"` (first item a `used_at` rule takes), `{"step":{"at":P,"item":n}}`, `{"death":{"creature","min","max"}}` (creature must be in `joins`), `{"harm":{"creatures":[..],"odds":n}}` (lost points out of `odds` are the chance, once per creature; `start` rules may then use `here`) |
| `doors: [{at,item,to,back,welcome?,waiting,refusals?}]` | way into an open room, open while tile `at` holds `item`; checks and charges the cooldown. `waiting` may hold `{time}`. At most 4 |
| `busy`, `farewell` | answer to a use while the fight runs; words to everyone the end sends out |
| `charge: "room"` | the kill charges every living player in the boss room |
| `kill_cooldown_s` | with charge `entry`: the kill replaces the paid cooldown for whoever did damage |
| `fight.joins: [creature]` | creatures that come by other ways (summons, map spawns) join when they stand in the room |

Rules: an open room has doors exactly when `cooldown_s` is above 0. With doors, `room_min..room_max` is the boss room, `at` and `back` lie outside it, `to` inside, and `exit` must lie outside the boss room (an annex is fine). Without doors `exit` lies outside everything and nobody is moved. Open limit up to 24 h, others 1 h.

## Triggers (`when`)
| trigger | meaning |
|---|---|
| `{"used_on":{creature,tools:[{item,vocation?}],refusals?,wrong_vocation?}}` | a carried item used on the creature; takes one |
| `{"used_at":{positions,object,item,keep?,refusals?}}` | a carried item used on a map object; at most 16 tiles, one `object` id per rule |
| `{"faded":{mark}}` | the time of a mark ran out |

`refusals: [{when: condition, text}]`, first match answers. `keep`: `"never"` (default), `"always"`, `{"while":condition}`, `{"unless":condition}`. Rules with an identical trigger share one use, in row order. A counter condition here already counts the uses that wait.

## Conditions (`only_if`)
`{"counter":{counter,min,max}}`, `{"group":{creatures,min,max,within?:[P,P]}}`, `{"visitor":{min,max}}` (a living player stands there), `{"beside":{creature,tiles}}` (up to 15 tiles from the event tile).

## Places
`{"whole":{min,max}}`: every tile of the rectangle.

## Actions
| action | meaning |
|---|---|
| `spawn` `or:[creature]`, `effect:n` | each one is `creature` or one of `or`; effect where it appears |
| `spawn_for_players {by_vocation,at,counter}` | one creature for each player by vocation; `counter` holds how many |
| `remove` `within:[P,P]`, `here:true`, `pick:n` | only those in the rectangle, on the event tile, or so many |
| `mend {healer,targets,tiles,amount:[lo,hi],effect}` | each healer heals the first hurt target near it |
| `count {counter,by}`, `roll {counter,sides}` | change a counter (never below 0); set it to 1..`sides` |
| `limit {ms}` | the fight ends so long from now |
| `reflect {creature,percent}` | attackers take this part themselves (engine cap: 1% of their maximum health per hit); 0 ends it |
| `cry {at,text,yell?}` | words over a tile without a speaker |
| `tell` `within:[P,P]` | only players in the rectangle |
| `dismiss {text}` | send the boss room to `exit`; the fight goes on |
| `drop {at,item,for_ms}` | a fight object for a time; players cannot take it |
| `turn {at,from,to,for_ms:[lo,hi]}` | turn an object, and back after a random time (from 1000 ms) |
| `swap` with `to:0` or `from:0` | take an object of the map away, or bring it back |
| `mark` with `for_ms:0` | end a mark early; `faded` does not run |
