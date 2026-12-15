//! Range requests (`Range: bytes=…`, RFC 9110 section 14) for custom storage.
//!
//! Supports exactly one range. Several ranges (`bytes=0-1,5-6`) or other
//! units are ignored; then the whole file is returned (allowed per RFC 9110).

/// A requested range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteRange {
    /// `bytes=a-b` (both inclusive).
    FromTo(u64, u64),
    /// `bytes=a-`.
    From(u64),
    /// `bytes=-n`: the last `n` bytes.
    Last(u64),
}

impl ByteRange {
    /// Parses the header; `None` for a missing, repeated or unknown range.
    pub fn parse(header: &str) -> Option<Self> {
        let spec = header.trim().strip_prefix("bytes=")?.trim();
        if spec.contains(',') {
            return None;
        }
        let (a, b) = spec.split_once('-')?;
        let (a, b) = (a.trim(), b.trim());
        match (a.is_empty(), b.is_empty()) {
            (true, false) => b.parse().ok().map(Self::Last),
            (false, true) => a.parse().ok().map(Self::From),
            (false, false) => {
                let (x, y) = (a.parse().ok()?, b.parse().ok()?);
                (x <= y).then_some(Self::FromTo(x, y))
            }
            (true, true) => None,
        }
    }

    /// Concrete range `(start, end)` (inclusive) for a file of length
    /// `total`; `None` = not satisfiable (416).
    pub fn resolve(self, total: u64) -> Option<(u64, u64)> {
        if total == 0 {
            return None;
        }
        let last = total - 1;
        match self {
            Self::FromTo(a, b) if a <= last => Some((a, b.min(last))),
            Self::From(a) if a <= last => Some((a, last)),
            Self::Last(n) if n > 0 => Some((total.saturating_sub(n), last)),
            _ => None,
        }
    }

    /// Value for a forwarded `Range` header.
    pub fn header_value(self) -> String {
        match self {
            Self::FromTo(a, b) => format!("bytes={a}-{b}"),
            Self::From(a) => format!("bytes={a}-"),
            Self::Last(n) => format!("bytes=-{n}"),
        }
    }
}

/// Parses `Content-Range: bytes a-b/total`.
pub fn parse_content_range(v: &str) -> Option<(u64, u64, u64)> {
    let rest = v.trim().strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (a, b) = range.split_once('-')?;
    Some((a.parse().ok()?, b.parse().ok()?, total.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_resolve() {
        assert_eq!(ByteRange::parse("bytes=0-9"), Some(ByteRange::FromTo(0, 9)));
        assert_eq!(ByteRange::parse("bytes=5-"), Some(ByteRange::From(5)));
        assert_eq!(ByteRange::parse("bytes=-3"), Some(ByteRange::Last(3)));
        for bad in [
            "bytes=0-1,4-5",
            "items=0-1",
            "bytes=9-1",
            "bytes=-",
            "bytes=a-b",
        ] {
            assert_eq!(ByteRange::parse(bad), None, "{bad}");
        }
        assert_eq!(ByteRange::FromTo(2, 100).resolve(10), Some((2, 9)));
        assert_eq!(ByteRange::From(10).resolve(10), None);
        assert_eq!(ByteRange::Last(30).resolve(10), Some((0, 9)));
        assert_eq!(ByteRange::Last(0).resolve(10), None);
        assert_eq!(ByteRange::From(0).resolve(0), None);
        assert_eq!(parse_content_range("bytes 2-4/10"), Some((2, 4, 10)));
        assert_eq!(ByteRange::Last(4).header_value(), "bytes=-4");
    }
}
