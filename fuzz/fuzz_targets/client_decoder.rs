#![no_main]

use libfuzzer_sys::fuzz_target;
use oteryn_protocol_oteryn::{Direction, decoder_robustness};

fuzz_target!(|input: &[u8]| decoder_robustness::exercise(Direction::ServerToClient, input));
