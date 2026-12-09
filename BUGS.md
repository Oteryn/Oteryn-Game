# I16 inspection

- **NOT FIXED** `crates/gameplay/dispatch/src/gameplay_transport/player_trade/ports.rs:31`. PostgreSQL case `f_i16_expired_trade_offer_refuses_exact_instance_details` advanced the owner clock past the idle timeout after observing a live offer. Expected inspection status 2 with no items. The owner returned status 1 and disclosed the offered stack of three fish, including its 15.60 oz weight. The inspection read checks offer identity and custody but omits the trade owner's lifecycle check. The direct fix would change the player-trade mechanic's files.
