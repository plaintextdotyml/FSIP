//! Content-defined chunking (Gear rolling hash, like FastCDC without normalization).
//!
//! Cut points depend only on the preceding bytes: if something is inserted into a large
//! file, only the chunks nearby shift; all others keep their hash and are not
//! downloaded again on updates (spec §7).

use crate::config::ChunkSection;

/// Hint for `chunking` in the manifest (spec §7: only a hint).
pub const CHUNKING_HINT: &str = "gear-cdc";

const fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

const fn gear_table() -> [u64; 256] {
    let mut t = [0u64; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = splitmix(i as u64 ^ 0x4653_4950); // "FSIP"
        i += 1;
    }
    t
}

static GEAR: [u64; 256] = gear_table();

/// Splits `data` into ranges `(start, end)`; empty input yields no
/// range (empty files have no chunks).
pub fn cut_points(data: &[u8], cfg: &ChunkSection) -> Vec<(usize, usize)> {
    let min = cfg.min_size as usize;
    let max = (cfg.max_size as usize).max(1);
    let mask = u64::from(cfg.avg_size.max(1)) - 1;
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < data.len() {
        let rest = data.len() - start;
        if rest <= min {
            out.push((start, data.len()));
            break;
        }
        let limit = rest.min(max);
        let mut h: u64 = 0;
        let mut cut = limit;
        for (i, b) in data.iter().enumerate().skip(start + min).take(limit - min) {
            h = (h << 1).wrapping_add(GEAR[*b as usize]);
            if h & mask == 0 {
                cut = i + 1 - start;
                break;
            }
        }
        out.push((start, start + cut));
        start += cut;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> ChunkSection {
        ChunkSection {
            min_size: 64,
            avg_size: 256,
            max_size: 1024,
            zstd_level: 3,
        }
    }

    fn pseudo(n: usize, seed: u64) -> Vec<u8> {
        (0..n)
            .map(|i| (splitmix(i as u64 ^ seed) & 0xff) as u8)
            .collect()
    }

    #[test]
    fn covers_input_and_respects_limits() {
        let data = pseudo(20_000, 1);
        let cuts = cut_points(&data, &cfg());
        assert_eq!(cuts.first().unwrap().0, 0);
        assert_eq!(cuts.last().unwrap().1, data.len());
        for w in cuts.windows(2) {
            assert_eq!(w[0].1, w[1].0);
        }
        for (a, b) in &cuts[..cuts.len() - 1] {
            assert!(b - a >= 64 && b - a <= 1024);
        }
        assert!(cut_points(&[], &cfg()).is_empty());
    }

    #[test]
    fn insertion_only_changes_nearby_chunks() {
        let data = pseudo(50_000, 2);
        let mut changed = data[..10_000].to_vec();
        changed.extend_from_slice(b"EINGEFUEGT");
        changed.extend_from_slice(&data[10_000..]);
        let pieces = |d: &[u8]| -> std::collections::BTreeSet<Vec<u8>> {
            cut_points(d, &cfg())
                .into_iter()
                .map(|(a, b)| d[a..b].to_vec())
                .collect()
        };
        let a = pieces(&data);
        let b = pieces(&changed);
        let shared = a.intersection(&b).count();
        assert!(shared + 4 >= a.len(), "{shared} of {}", a.len());
    }
}
