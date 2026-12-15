//! Precompression: put `.br` (Brotli) and `.zst` (Zstandard) next to every JSON file.
//! The server serves them when the client accepts them
//! (`Accept-Encoding`) without compressing on every request. Chunks
//! are encrypted and cannot be compressed; they stay as they are.

use std::io::Write;
use std::path::Path;

/// Result.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// Newly compressed files.
    pub written: usize,
    /// Already up to date.
    pub fresh: usize,
    /// Not worthwhile (the variant would hardly be smaller).
    pub skipped: usize,
    /// Bytes before.
    pub bytes_in: u64,
    /// Bytes of the Brotli variants.
    pub bytes_br: u64,
}

/// Smaller files are not worthwhile.
const MIN_SIZE: u64 = 256;

fn brotli(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() / 3);
    {
        let mut w = brotli::CompressorWriter::new(&mut out, 4096, 11, 22);
        w.write_all(data)?;
    }
    Ok(out)
}

fn up_to_date(src: &Path, dst: &Path) -> bool {
    match (std::fs::metadata(src), std::fs::metadata(dst)) {
        (Ok(a), Ok(b)) => match (a.modified(), b.modified()) {
            (Ok(ma), Ok(mb)) => mb >= ma,
            _ => false,
        },
        _ => false,
    }
}

fn one(path: &Path, r: &mut Report) -> std::io::Result<()> {
    let br = path.with_extension("json.br");
    let zst = path.with_extension("json.zst");
    if up_to_date(path, &br) && up_to_date(path, &zst) {
        r.fresh += 1;
        return Ok(());
    }
    let data = std::fs::read(path)?;
    if (data.len() as u64) < MIN_SIZE {
        r.skipped += 1;
        return Ok(());
    }
    let b = brotli(&data)?;
    if b.len() * 10 > data.len() * 9 {
        r.skipped += 1;
        return Ok(());
    }
    let z = zstd::bulk::compress(&data, 19)?;
    write_atomic(&br, &b)?;
    write_atomic(&zst, &z)?;
    r.written += 1;
    r.bytes_in += data.len() as u64;
    r.bytes_br += b.len() as u64;
    Ok(())
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp-fsip");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

fn walk(dir: &Path, r: &mut Report) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        let ft = e.file_type()?;
        if ft.is_dir() {
            walk(&p, r)?;
        } else if ft.is_file() && p.extension().is_some_and(|x| x == "json") {
            one(&p, r)?;
        }
    }
    Ok(())
}

/// Compresses all JSON files below `dir`.
pub fn run(dir: &Path) -> std::io::Result<Report> {
    let mut r = Report::default();
    walk(dir, &mut r)?;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compresses_once_and_leaves_small() {
        let d = tempfile::tempdir().unwrap();
        let big = serde_json::to_vec(&vec!["fsip"; 500]).unwrap();
        std::fs::write(d.path().join("a.json"), &big).unwrap();
        std::fs::write(d.path().join("b.json"), b"{}").unwrap();
        std::fs::write(d.path().join("c"), &big).unwrap();
        let r = run(d.path()).unwrap();
        assert_eq!((r.written, r.skipped), (1, 1));
        assert!(r.bytes_br < r.bytes_in / 5);
        let z = std::fs::read(d.path().join("a.json.zst")).unwrap();
        assert_eq!(zstd::bulk::decompress(&z, big.len()).unwrap(), big);
        let r = run(d.path()).unwrap();
        assert_eq!(r.fresh, 1);
    }
}
