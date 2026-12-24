//! Reading other people's JSON: missing pieces are simply empty.
use crate::util::*;
pub fn list(v: &J) -> &[J] { v.as_array().map_or(&[], |a| a) }
pub fn yes(v: &J) -> bool { v == &J::Bool(true) }
/// The first of the texts that is not empty.
pub fn first<const N: usize>(a: [&str; N]) -> String { a.into_iter().find(|s| !s.is_empty()).unwrap_or("").into() }
/// "2026-12-24T15:00:00.123Z", "…+01:00" → ms; 0 when it is no such text.
pub fn when(v: &J) -> i64 { v.as_str().and_then(rfc3339).unwrap_or(0) }
pub fn rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let n = |a: usize, z: usize| s.get(a..z).filter(|x| x.bytes().all(|c| c.is_ascii_digit())).and_then(|x| x.parse::<i64>().ok());
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't') || b[13] != b':' || b[16] != b':' { return None }
    let (y, m, d, h, mi, se) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    let mut i = 19;
    let mut ms = 0;
    if b[i] == b'.' {
        let mut k = 100;
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() { ms += (b[i] - b'0') as i64 * k; k /= 10; i += 1 }
    }
    let off = match b.get(i)? { b'Z' | b'z' => 0, s @ (b'+' | b'-') => { let o = n(i + 1, i + 3)? * 60 + n(i + 4, i + 6)?; if *s == b'-' { -o } else { o } } _ => return None };
    Some((days(y, m, d) * 86400 + h * 3600 + mi * 60 + se - off * 60) * 1000 + ms)
}
/// Days since 1970-01-01.
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
/// (year, month, day, hour, minute, second) of a moment, in UTC.
pub fn date(ms: i64) -> [i64; 6] {
    let s = ms.div_euclid(1000);
    let (z, t) = (s.div_euclid(86400) + 719468, s.rem_euclid(86400));
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    [yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1, t / 3600, t / 60 % 60, t % 60]
}
/// The same moment in this computer's time zone (with the summer time of that day).
pub fn local_date(ms: i64) -> [i64; 6] {
    use windows::Win32::{Foundation::{FILETIME, SYSTEMTIME}, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
    let t = (ms + 11_644_473_600_000) as u64 * 10_000;
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let ok = unsafe { FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut u).is_ok() && SystemTimeToTzSpecificLocalTime(None, &u, &mut l).is_ok() };
    if ok { [l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute, l.wSecond].map(|x| x as i64) } else { date(ms) }
}
/// "2026-12-24T15:00:00.123Z"
pub fn iso(ms: i64) -> String { let d = date(ms); format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", d[0], d[1], d[2], d[3], d[4], d[5], ms.rem_euclid(1000)) }
/// Dates in the program's own files are written like that; older files (written by the Go version) have the zone's offset.
pub mod stamp {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &i64, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&super::iso(*v)) }
    pub fn deserialize<'a, D: Deserializer<'a>>(d: D) -> Result<i64, D::Error> { Ok(String::deserialize(d).ok().and_then(|s| super::rfc3339(&s)).unwrap_or(0).max(0)) /* Go wrote "no date" as the year 1 */ }
}
/// The part of an address a query value may hold as it is.
pub fn escape(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 { o.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }) }
    }
    o
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        assert_eq!(rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339("2026-12-24T15:00:00.5+01:00").map(iso).as_deref(), Some("2026-12-24T14:00:00.500Z"));
        assert_eq!(rfc3339("2024-02-29T23:59:59.123456789Z").map(iso).as_deref(), Some("2024-02-29T23:59:59.123Z"));
        assert!(rfc3339("24.12.2026 15:00:00 xxx").is_none() && when(&J::Null) == 0 && rfc3339("0001-01-01T00:00:00Z").unwrap() < 0);
        assert!(base64(b"a") == "YQ==" && base64(b"ab") == "YWI=" && base64(b"abc") == "YWJj" && escape("a b&ż") == "a%20b%26%C5%BC");
    }
}
