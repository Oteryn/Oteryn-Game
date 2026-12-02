macro_rules! entries {
    ($(#[$attribute:meta])* $symbol:ident, $stem:literal) => {
        $(#[$attribute])*
        pub(crate) static $symbol: &[(&str, &str)] = {
            const INDEX: &[[u8; 8]] =
                include_bytes!(concat!(env!("OUT_DIR"), "/r4_", $stem, ".lengths"))
                    .as_chunks()
                    .0;
            const DATA: &str = include_str!(concat!(env!("OUT_DIR"), "/r4_", $stem, ".txt"));
            &unpack::<{ INDEX.len() }>(DATA, INDEX)
        };
    };
}

entries!(
    // consumed by train-4 Phase A loaders (A2-A5)
    #[allow(dead_code)]
    R4_AUTHORED_BINDINGS,
    "authored_bindings"
);
entries!(R4_CLAIM_SETS, "claim_sets");
entries!(R4_NATIVE_COUNTERPARTS, "native_counterparts");
entries!(R4_NATIVE_DEATH_BINDINGS, "native_death_bindings");
entries!(R4_NATIVE_REWARD_CALLBACKS, "native_reward_callbacks");
entries!(R4_NPC_CALLBACKS, "npc_callbacks");
entries!(R4_WORLD_CALLBACKS, "world_callbacks");

// Each index row holds the byte lengths of one filename and its JSON document.
const fn unpack<const N: usize>(
    mut data: &'static str,
    index: &[[u8; 8]],
) -> [(&'static str, &'static str); N] {
    let mut entries = [("", ""); N];
    let mut i = 0;
    while i < N {
        let [a, b, c, d, e, f, g, h] = index[i];
        let (name, rest) = data.split_at(u32::from_le_bytes([a, b, c, d]) as usize);
        let (document, rest) = rest.split_at(u32::from_le_bytes([e, f, g, h]) as usize);
        entries[i] = (name, document);
        data = rest;
        i += 1;
    }
    entries
}
