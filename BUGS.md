# M02 bugs

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:309` let the old transport retry a pending door USE when the generation changed during the cooldown. Expected `TooFar` and door revision 0. The old transport returned `Committed` and toggled the door. Fixed in `b0362de9b8859aede5e106748ccba5b0e023972f`.
