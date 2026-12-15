//! Minimal ZIP without compression ("stored", spec §7 offline bundle): writing and reading.
//!
//! No ZIP64: single files and the archive up to 4 GiB. Names are UTF-8 (bit 11).

use std::collections::BTreeMap;
use std::io::Write;

use crate::error::{CliError, Result};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const UTF8: u16 = 0x0800;

fn too_big() -> CliError {
    CliError::Bundle("bundle larger than 4 GiB (ZIP64 not supported)".into())
}

fn u32_of(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| too_big())
}

fn u16_of(n: usize) -> Result<u16> {
    u16::try_from(n).map_err(|_| CliError::Bundle("too many entries or name too long".into()))
}

struct CentralEntry {
    name: String,
    crc: u32,
    size: u32,
    offset: u32,
}

/// Writes a ZIP archive without compression.
pub struct ZipWriter<W: Write> {
    out: W,
    offset: usize,
    entries: Vec<CentralEntry>,
}

impl<W: Write> ZipWriter<W> {
    /// New writer.
    pub fn new(out: W) -> Self {
        Self {
            out,
            offset: 0,
            entries: Vec::new(),
        }
    }

    fn put(&mut self, b: &[u8]) -> Result<()> {
        self.out.write_all(b)?;
        self.offset += b.len();
        Ok(())
    }

    /// Adds a file.
    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<()> {
        if name.starts_with('/') || name.split('/').any(|s| s == ".." || s.is_empty()) {
            return Err(CliError::Bundle(format!("invalid name {name}")));
        }
        let crc = crc32fast::hash(data);
        let size = u32_of(data.len())?;
        let offset = u32_of(self.offset)?;
        let mut h = Vec::with_capacity(30 + name.len());
        h.extend_from_slice(&LOCAL.to_le_bytes());
        h.extend_from_slice(&20u16.to_le_bytes()); // Version
        h.extend_from_slice(&UTF8.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes()); // stored
        h.extend_from_slice(&0u16.to_le_bytes()); // time
        h.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
        h.extend_from_slice(&crc.to_le_bytes());
        h.extend_from_slice(&size.to_le_bytes());
        h.extend_from_slice(&size.to_le_bytes());
        h.extend_from_slice(&u16_of(name.len())?.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(name.as_bytes());
        self.put(&h)?;
        self.put(data)?;
        self.entries.push(CentralEntry {
            name: name.to_owned(),
            crc,
            size,
            offset,
        });
        Ok(())
    }

    /// Writes the central directory and returns the writer.
    pub fn finish(mut self) -> Result<W> {
        let start = u32_of(self.offset)?;
        let entries = std::mem::take(&mut self.entries);
        for e in &entries {
            let mut c = Vec::with_capacity(46 + e.name.len());
            c.extend_from_slice(&CENTRAL.to_le_bytes());
            c.extend_from_slice(&20u16.to_le_bytes());
            c.extend_from_slice(&20u16.to_le_bytes());
            c.extend_from_slice(&UTF8.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0x21u16.to_le_bytes());
            c.extend_from_slice(&e.crc.to_le_bytes());
            c.extend_from_slice(&e.size.to_le_bytes());
            c.extend_from_slice(&e.size.to_le_bytes());
            c.extend_from_slice(&u16_of(e.name.len())?.to_le_bytes());
            c.extend_from_slice(&[0; 12]); // extra, comment, disk, int. Attr. (je 2), ext. Attr. (4)
            c.extend_from_slice(&e.offset.to_le_bytes());
            c.extend_from_slice(e.name.as_bytes());
            self.put(&c)?;
        }
        let size = u32_of(self.offset)? - start;
        let n = u16_of(entries.len())?;
        let mut end = Vec::with_capacity(22);
        end.extend_from_slice(&END.to_le_bytes());
        end.extend_from_slice(&[0; 4]);
        end.extend_from_slice(&n.to_le_bytes());
        end.extend_from_slice(&n.to_le_bytes());
        end.extend_from_slice(&size.to_le_bytes());
        end.extend_from_slice(&start.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        self.put(&end)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

fn rd16(b: &[u8], at: usize) -> Result<u16> {
    b.get(at..at + 2)
        .and_then(|s| s.try_into().ok())
        .map(u16::from_le_bytes)
        .ok_or_else(|| CliError::Bundle("ZIP truncated".into()))
}

fn rd32(b: &[u8], at: usize) -> Result<u32> {
    b.get(at..at + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| CliError::Bundle("ZIP truncated".into()))
}

/// Reads all entries of a ZIP without compression (name → bytes). Checks CRC-32.
pub fn read_stored(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    let min = bytes.len().saturating_sub(22 + 65_535);
    let eocd = (min..=bytes.len().saturating_sub(22))
        .rev()
        .find(|&i| rd32(bytes, i).is_ok_and(|s| s == END))
        .ok_or_else(|| CliError::Bundle("not a ZIP (end missing)".into()))?;
    let count = rd16(bytes, eocd + 10)? as usize;
    let mut at = rd32(bytes, eocd + 16)? as usize;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        if rd32(bytes, at)? != CENTRAL {
            return Err(CliError::Bundle("central directory damaged".into()));
        }
        let method = rd16(bytes, at + 10)?;
        let crc = rd32(bytes, at + 16)?;
        let size = rd32(bytes, at + 20)? as usize;
        let name_len = rd16(bytes, at + 28)? as usize;
        let extra_len = rd16(bytes, at + 30)? as usize;
        let comment_len = rd16(bytes, at + 32)? as usize;
        let local = rd32(bytes, at + 42)? as usize;
        let name = bytes
            .get(at + 46..at + 46 + name_len)
            .and_then(|n| std::str::from_utf8(n).ok())
            .ok_or_else(|| CliError::Bundle("invalid name".into()))?
            .to_owned();
        at += 46 + name_len + extra_len + comment_len;
        if method != 0 {
            return Err(CliError::Bundle(format!(
                "{name}: compressed (only stored allowed)"
            )));
        }
        if rd32(bytes, local)? != LOCAL {
            return Err(CliError::Bundle(format!("{name}: header damaged")));
        }
        let start =
            local + 30 + rd16(bytes, local + 26)? as usize + rd16(bytes, local + 28)? as usize;
        let data = bytes
            .get(start..start + size)
            .ok_or_else(|| CliError::Bundle(format!("{name}: truncated")))?;
        if crc32fast::hash(data) != crc {
            return Err(CliError::Bundle(format!("{name}: wrong CRC")));
        }
        out.insert(name, data.to_vec());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut w = ZipWriter::new(Vec::new());
        w.add("index.json", b"{}").unwrap();
        w.add("chunks/ab", &[1, 2, 3]).unwrap();
        assert!(w.add("../x", b"").is_err());
        let bytes = w.finish().unwrap();
        let m = read_stored(&bytes).unwrap();
        assert_eq!(m["index.json"], b"{}");
        assert_eq!(m["chunks/ab"], [1, 2, 3]);
        let mut bad = bytes.clone();
        bad[30 + "index.json".len()] ^= 1;
        assert!(read_stored(&bad).is_err());
    }

    #[test]
    fn readable_by_unzip_layout() {
        // The end signature is exactly 22 bytes before the end (no comment).
        let bytes = ZipWriter::new(Vec::new()).finish().unwrap();
        assert_eq!(bytes.len(), 22);
        assert!(read_stored(&bytes).unwrap().is_empty());
    }
}
