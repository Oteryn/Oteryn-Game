# Guild war stakes

Capability 750 extends command 119 and requires Guild War Escrow (723).
In a two-stake declaration, varint fields 5 and 6 name the declaring and
opposing Guild stakes respectively, each from zero to 2,000,000,000 gold.
A single positive field 5 retains the original symmetric terms. Omission of
both fields retains the original zero-stake declaration.

A successful reply to a two-stake war includes both amounts in varint fields
3 and 4 when capability 750 is selected. Other sessions still receive the
original reply. Acceptance of a two-stake war requires selection of 750.
Durable replay uses the immutable amounts recorded with the war.

Each Guild reserves its own stake plus the fixed charge. Cancellation before
start returns each funded Guild's reserve. A tied war returns both stakes.
A frag-limit win transfers the losing stake in full.
On timeout the winner receives the fraction of the losing stake given by
the kill margin divided by the winner's kills, rounded down.
