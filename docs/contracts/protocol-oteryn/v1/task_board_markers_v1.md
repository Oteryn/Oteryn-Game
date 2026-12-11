# Task Board markers (capability 732)

Capability 732 requires Task Board capability 72 and extends full Task Board replies.
Existing commands, requests, and legacy replies retain their encodings.

When 732 is selected and any marker is present, append length-delimited field
11 to the full reply. Its four payload bytes are the little-endian 16-bit
Weekly Kill Task Bestiary mask, the Bounty Bestiary mask, and the Bounty rarity
bonus mask. Weekly bits follow kill row order. Bounty bits 0 through 2 follow
offer order, and bit 3 represents the separate active Bounty.

Bestiary bits are set only for named creatures with known, complete progress
in the task's content generation. A Bounty bonus bit is set only when the
skipped-creature bonus raised that offer's actual rarity above the baseline for
the same draw. Bits referring to absent rows are invalid. An all-zero mask is
encoded by omitting the field.
