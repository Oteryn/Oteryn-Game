# Stash stack maximum v1

Capability 735 requires Stash v1 (62) and extends command 79 and its mirrored
domain 27/type 1 page delta through [the existing Stash schema](stash_v1.proto).
When 735 is selected, field 6 of `StashRowV1` carries the optional `uint32`
`stack_maximum` in units per output stack. A non-stackable item carries 1.
Rows without an authoritative maximum omit the field. Peers without 735
receive the original row shape.

The withdraw picker caps the requested amount at the smaller of the row's
balance and 20 times its stack maximum. The server enforces the same stack
maximum and 20-output limit, then checks inventory space, weight and stock.
An `AmountLimit` refusal includes the same maximum on rows in the refreshed
page. The base Stash capability retains its quantity-only picker behavior.
