//! Reads the expiry date of an X.509 certificate (DER) without an ASN.1 library.
//! Only as much as `check` needs: `tbsCertificate.validity.notAfter`.

fn read_tlv(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = data.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n]
            .iter()
            .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
        (len, &rest[n..])
    };
    if rest.len() < len {
        return None;
    }
    Some((tag, &rest[..len], &rest[len..]))
}

fn digits(s: &str) -> Option<i64> {
    s.chars()
        .all(|c| c.is_ascii_digit())
        .then(|| s.parse().ok())?
}

/// Unix time from `UTCTime` (`YYMMDDHHMMSSZ`) or `GeneralizedTime` (`YYYYMMDDHHMMSSZ`).
fn parse_time(tag: u8, v: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(v).ok()?.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 => {
            let y = digits(s.get(..2)?)?;
            (if y >= 50 { 1900 + y } else { 2000 + y }, s.get(2..)?)
        }
        0x18 => (digits(s.get(..4)?)?, s.get(4..)?),
        _ => return None,
    };
    let n = |a: usize| rest.get(a..a + 2).and_then(digits);
    let month = time::Month::try_from(u8::try_from(n(0)?).ok()?).ok()?;
    let date =
        time::Date::from_calendar_date(i32::try_from(year).ok()?, month, u8::try_from(n(2)?).ok()?)
            .ok()?;
    let t = time::Time::from_hms(
        u8::try_from(n(4)?).ok()?,
        u8::try_from(n(6)?).ok()?,
        u8::try_from(n(8).unwrap_or(0)).ok()?,
    )
    .ok()?;
    Some(
        time::PrimitiveDateTime::new(date, t)
            .assume_utc()
            .unix_timestamp(),
    )
}

/// `notAfter` as Unix time.
pub fn not_after(der: &[u8]) -> Option<i64> {
    let (_, cert, _) = read_tlv(der)?;
    let (_, tbs, _) = read_tlv(cert)?;
    let mut rest = tbs;
    // [0] version (optional)
    if rest.first() == Some(&0xa0) {
        rest = read_tlv(rest)?.2;
    }
    // serial, signature, issuer
    for _ in 0..3 {
        rest = read_tlv(rest)?.2;
    }
    let (_, validity, _) = read_tlv(rest)?;
    let (_, _, after) = read_tlv(validity)?;
    let (tag, v, _) = read_tlv(after)?;
    parse_time(tag, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time(0x17, b"300101000000Z"), Some(1_893_456_000));
        assert_eq!(parse_time(0x18, b"20300101000000Z"), Some(1_893_456_000));
        assert_eq!(parse_time(0x17, b"broken"), None);
        assert_eq!(not_after(&[0x30, 0x01]), None);
    }
}
