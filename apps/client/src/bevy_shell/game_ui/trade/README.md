# Player trade presentation

Both offers have labelled inspection buttons in addition to clickable item
slots. They use capability 60's existing snapshot-bound Look request and show
the server's description in the scrollable details area. Pending, modal and
stale-offer guards apply to both entry points.

Capability 590 supplies the artwork for both offer slots and the disclosed
contents rows. The scene atlas selects the item variant from the server's
appearance, count, and subtype. Offer slots keep the fallback when artwork
is unavailable. Capability 501 supplies the contents and their indices for
the existing indexed inspection request.

Structure reference only: edubart/otclient at
`dab86e610991092fe8b2471f7de55a7c986b3cd2`,
`modules/game_playertrade/playertrade.lua:35-69`: server-supplied item list,
virtual offer widgets, and per-entry inspection. This is not Global artwork
evidence and no third-party assets are included.
