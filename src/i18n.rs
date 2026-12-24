//! The interface, the log and the tray exist in these languages (ui/lang/<code>.json).
use crate::{server::UI, util::*};
use std::{collections::HashMap, fmt::Display, sync::{atomic::{AtomicUsize, Ordering::SeqCst}, OnceLock}};

pub const CODES: [&str; 12] = ["en", "pl", "de", "fr", "es", "it", "pt_BR", "ru", "uk", "tr", "ja", "zh_CN"];
static CUR: AtomicUsize = AtomicUsize::new(0);

fn dict(i: usize) -> &'static HashMap<String, String> {
    static ALL: [OnceLock<HashMap<String, String>>; 12] = [const { OnceLock::new() }; 12];
    ALL[i].get_or_init(|| UI.get_file(format!("lang/{}.json", CODES[i])).and_then(|f| serde_json::from_slice(f.contents()).ok()).unwrap_or_default())
}
pub fn current() -> &'static str { CODES[CUR.load(SeqCst)] }
/// The text for a key in the current language; an unknown key comes back unchanged.
pub fn tr(key: &str) -> String { dict(CUR.load(SeqCst)).get(key).or_else(|| dict(0).get(key)).cloned().unwrap_or_else(|| key.into()) }
/// The text with its %s, %d and %v filled in, in order.
pub fn say(key: &str, args: &[&dyn Display]) -> String { fill(&tr(key), args) }
fn fill(f: &str, args: &[&dyn Display]) -> String {
    let (mut out, mut args, mut c) = (String::new(), args.iter(), f.chars());
    while let Some(x) = c.next() {
        if x != '%' { out.push(x); continue }
        match c.next() {
            Some('s' | 'd' | 'v') => if let Some(a) = args.next() { out += &a.to_string() },
            Some('%') => out.push('%'),
            Some(y) => { out.push('%'); out.push(y) }
            None => out.push('%'),
        }
    }
    out
}
/// A system locale name ("pl-PL", "pt_BR.UTF-8") → one of the supported languages.
fn matching(tag: &str) -> usize {
    let t = tag.to_lowercase().replace('_', "-");
    let t = t.split(['.', '@', '-']).next().unwrap_or("");
    let want = match t { "pt" => "pt_BR", "zh" => "zh_CN", t => t };
    CODES.iter().position(|c| *c == want).unwrap_or(0)
}
/// An explicit choice wins, otherwise the language of the system.
pub fn apply(pref: &str) {
    let forced = env("DROPOMAT_LANG");
    CUR.store(CODES.iter().position(|c| *c == pref).unwrap_or_else(|| matching(&if forced.is_empty() { system() } else { forced })), SeqCst)
}
fn system() -> String {
    let mut b = [0u16; 85];
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut b) };
    String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn languages() {
        for (t, c) in [("pl-PL", "pl"), ("pt-PT", "pt_BR"), ("zh-Hant-TW", "zh_CN"), ("ja_JP.UTF-8", "ja"), ("sv-SE", "en"), ("", "en")] { assert_eq!(CODES[matching(t)], c, "{t}") }
        for i in 1..12 { // every language has every text of the English one, with the same fields in it
            let marks = |s: &str| s.matches("%s").count() + s.matches("%d").count() + s.matches("%v").count();
            for (k, v) in dict(0) { assert_eq!(dict(i).get(k).map(|x| marks(x)), Some(marks(v)), "{} {k}", CODES[i]) }
        }
        assert_eq!(fill("%s of %s · %d%%", &[&"5 min", &"15 min", &33]), "5 min of 15 min · 33%");
    }
}
