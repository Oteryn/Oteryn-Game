const INDEX: &[[u8; 8]] = include_bytes!(concat!(
    env!("OUT_DIR"),
    "/r4_native_reward_placement_aliases.lengths"
))
.as_chunks()
.0;
const DATA: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/r4_native_reward_placement_aliases.txt"
));

pub(crate) static R4_NATIVE_REWARD_PLACEMENT_ALIASES: &[(&str, &str)] =
    &unpack::<{ INDEX.len() }>(DATA, INDEX);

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
