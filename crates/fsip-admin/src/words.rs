//! Words for generated passphrases (Studio "Generate", `fsip codes create
//! --generate-passphrase`): 256 short, easily distinguishable English words; five
//! of them give 40 bits; the server slows down guessing (Argon2id, limits per code).

/// Word list (exactly 256 entries, sorted, unique).
pub const WORDS: [&str; 256] = [
    "acorn", "amber", "anchor", "apple", "arch", "arrow", "aspen", "atlas", "autumn", "badge",
    "bagel", "bamboo", "banjo", "barley", "basin", "beacon", "beaver", "beetle", "berry", "birch",
    "biscuit", "bison", "blanket", "bloom", "blossom", "bottle", "boulder", "bramble", "breeze",
    "brick", "bridge", "brook", "bubble", "bucket", "button", "cabbage", "cabin", "cactus",
    "camel", "canal", "canary", "candle", "canoe", "canyon", "carbon", "carrot", "cashew",
    "castle", "cedar", "cellar", "chalk", "chapel", "cherry", "chess", "chimney", "cider",
    "cinder", "citrus", "clover", "cobalt", "cobra", "comet", "copper", "coral", "cotton",
    "cradle", "crane", "crater", "cricket", "crumb", "crystal", "cupboard", "daisy", "delta",
    "desert", "dewdrop", "dinghy", "dolphin", "donkey", "dragon", "drum", "dune", "eagle", "easel",
    "echo", "elbow", "ember", "engine", "falcon", "fennel", "fern", "ferry", "fiddle", "figure",
    "finch", "flint", "forest", "fossil", "fountain", "fox", "galaxy", "garden", "garlic", "gecko",
    "geyser", "ginger", "glacier", "glider", "goblet", "gopher", "granite", "gravel", "guitar",
    "hammock", "harbor", "harvest", "hazel", "hedge", "helmet", "heron", "hollow", "honey",
    "horizon", "hornet", "husky", "iceberg", "igloo", "indigo", "island", "ivory", "jacket",
    "jasmine", "jelly", "jigsaw", "juniper", "kayak", "kernel", "kettle", "kiwi", "koala",
    "ladder", "lagoon", "lantern", "lemon", "lentil", "lily", "linen", "lizard", "lobster",
    "locket", "lotus", "lychee", "magnet", "mango", "maple", "marble", "marmot", "meadow", "melon",
    "meteor", "mint", "mirror", "mitten", "mosaic", "moss", "mountain", "muffin", "nectar",
    "needle", "nickel", "noodle", "nugget", "nutmeg", "oasis", "ocean", "olive", "onion", "orbit",
    "orchid", "otter", "oyster", "paddle", "panda", "parrot", "pebble", "pepper", "piano",
    "pickle", "pigeon", "pillow", "pine", "planet", "plum", "pocket", "pony", "poppy", "prism",
    "pumpkin", "puzzle", "quartz", "quill", "rabbit", "radish", "raven", "reef", "ribbon", "river",
    "robin", "rocket", "saddle", "saffron", "salmon", "sandal", "satchel", "scarf", "shadow",
    "shell", "signal", "silver", "sketch", "sled", "slope", "socket", "sparrow", "spinach",
    "spruce", "squash", "stable", "stone", "summit", "sunset", "swan", "tablet", "teapot",
    "thimble", "thistle", "thunder", "tiger", "timber", "tomato", "topaz", "torch", "tractor",
    "tulip", "tundra", "turnip", "umbrella", "valley", "velvet", "violet", "volcano", "wagon",
    "walnut", "wander", "whistle", "willow",
];

/// Passphrase of `n` random words, separated by spaces.
pub fn passphrase(n: usize) -> String {
    (0..n)
        .map(|_| {
            let mut b = [0u8; 1];
            rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
            WORDS[usize::from(b[0])]
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// FSIP link for a redeem code (spec §4 "Links"): `fsip://host[:port]/unlock?sid=…#c1.CODE`.
/// `public_url` is the server's public URL (`https://…`), `server_id` may
/// come with or without `sha256:`.
pub fn code_link(public_url: &str, server_id: Option<&str>, code: &str) -> Option<String> {
    let rest = public_url
        .strip_prefix("https://")
        .or_else(|| public_url.strip_prefix("http://"))
        .unwrap_or(public_url);
    let authority = rest.split('/').next().filter(|a| !a.is_empty())?;
    let sid = server_id.map(|s| s.trim_start_matches("sha256:"));
    let link = fsip_protocol::link::FsipLink::for_code(authority, code, sid);
    fsip_protocol::link::FsipLink::parse(&link)
        .ok()
        .map(|_| link)
}

#[cfg(test)]
mod tests {
    #[test]
    fn list_and_links() {
        let mut w = super::WORDS.to_vec();
        w.dedup();
        assert_eq!(w.len(), 256);
        assert_eq!(super::passphrase(5).split(' ').count(), 5);
        let sid = "ab".repeat(32);
        assert_eq!(
            super::code_link(
                "https://store.example.de/",
                Some(&format!("sha256:{sid}")),
                "ABCD-EFGH"
            )
            .as_deref(),
            Some(format!("fsip://store.example.de/unlock?sid={sid}#c1.ABCD-EFGH").as_str())
        );
        assert_eq!(super::code_link("https://", None, "X"), None);
    }
}
