//! Where the program keeps its files. By default %LOCALAPPDATA%\Yasaiek\<program>, a folder shared by Yasaiek's programs,
//! each in its own subfolder. In the settings another place can be chosen; the choice is kept outside the data itself,
//! in %LOCALAPPDATA%\Yasaiek\<program>-location.json.
use crate::{util::*, APP};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Location {
    /// The chosen place (the program's folder is made inside it); empty: the default one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub root: String,
    /// The files are still there: move them on the next start.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
}
pub fn default_root() -> PathBuf { local().or_else(roaming).map_or_else(|| home().join(".yasaiek"), |d| d.join("Yasaiek")) }
fn path() -> PathBuf { default_root().join(format!("{APP}-location.json")) }
pub fn read() -> Location { read_json(&path()).unwrap_or_default() }
pub fn save(l: &Location) -> std::io::Result<()> {
    if l.root.is_empty() && l.from.is_empty() { return match std::fs::remove_file(path()) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) } }
    let _ = std::fs::create_dir_all(default_root());
    write_json(&path(), l)
}
pub fn data_root() -> PathBuf { let r = read().root; if r.is_empty() { default_root() } else { r.into() } }
pub fn data_dir_in(root: &Path) -> PathBuf { root.join(APP) }

/// Without "." and "..", as a lowercase key: Windows does not tell letter sizes apart.
fn parts(p: &Path) -> Vec<String> {
    let mut out = vec![];
    for c in p.components() { match c { Component::CurDir => {} Component::ParentDir => { out.pop(); } c => out.push(c.as_os_str().to_string_lossy().to_lowercase()) } }
    out
}
fn same(a: &Path, b: &Path) -> bool { parts(a) == parts(b) }
fn inside(dir: &Path, parent: &Path) -> bool { let (d, p) = (parts(dir), parts(parent)); d.len() > p.len() && d.starts_with(&p) }

pub fn has_data(dir: &Path) -> bool { [crate::settings::FILE, "settings.json", "auth.json"].iter().any(|n| dir.join(n).exists()) }
/// Moves the files where they belong: after the folder was changed in the settings, or from where older versions kept
/// them. Called once the previous copy of the program has let go of them.
pub fn settle(dir: &Path) {
    let mut l = read();
    if !l.from.is_empty() {
        let from = PathBuf::from(&l.from);
        if !same(&from, dir) && !has_data(dir) { let _ = move_tree(&from, dir); }
        l.from.clear();
        let _ = save(&l);
    }
    if !has_data(dir) { legacy(dir) }
    let _ = std::fs::create_dir_all(dir);
}
/// Versions up to 0.9.3 kept the files in "data" next to the program. A "data" folder that holds only Orbek's leftovers is not
/// Loorek's and stays.
fn legacy(dir: &Path) {
    if let Some(old) = exe().parent().map(|p| p.join("data")).filter(|p| has_data(p)) { let _ = move_tree(&old, dir); }
}
/// Moves a folder: a rename when it can, otherwise a copy and removing the old one. The browser profile of an open panel
/// window is in use and is left behind (a new one is made).
fn move_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !src.is_dir() { return Err(std::io::ErrorKind::NotFound.into()) }
    if let Some(p) = dst.parent() { let _ = std::fs::create_dir_all(p); }
    let _ = std::fs::remove_dir(dst); // only an empty one goes
    if !dst.exists() && std::fs::rename(src, dst).is_ok() { return Ok(()) }
    if copy_tree(src, dst, true)? { let _ = std::fs::remove_dir_all(src); } // something would not copy: the old files stay as they are
    Ok(())
}
/// true = everything was copied.
fn copy_tree(src: &Path, dst: &Path, top: bool) -> std::io::Result<bool> {
    std::fs::create_dir_all(dst)?;
    let mut all = true;
    for e in std::fs::read_dir(src)?.flatten() {
        let (name, Ok(t)) = (e.file_name(), e.file_type()) else { continue };
        if t.is_dir() {
            if top && (name == "panel-profile" || name == "login-profile") { continue }
            all &= copy_tree(&e.path(), &dst.join(&name), false).unwrap_or(false);
        } else if t.is_file() { all &= std::fs::copy(e.path(), dst.join(&name)).is_ok() }
    }
    Ok(all)
}
/// Checks a place picked in the settings and notes it, so that the next start moves the files. Empty: the default place.
pub fn choose(root: &str, cur: &Path) -> Result<PathBuf, &'static str> {
    let mut root = root.trim().trim_matches('"').trim().to_string();
    if !root.is_empty() && !Path::new(&root).is_absolute() { return Err("bad") }
    root = Path::new(&root).components().collect::<PathBuf>().to_string_lossy().into(); // "D:/x/" is shown as "D:\x"
    if same(Path::new(&root), &default_root()) { root.clear() }
    let dir = data_dir_in(&if root.is_empty() { default_root() } else { root.clone().into() });
    if same(&dir, cur) { return Err("same") }
    if inside(&dir, cur) { return Err("bad") }
    std::fs::create_dir_all(&dir).map_err(|_| "bad")?;
    let test = dir.join(".write-test");
    std::fs::write(&test, "ok").map_err(|_| "bad")?;
    let _ = std::fs::remove_file(test);
    save(&Location { root, from: cur.to_string_lossy().into() }).map_err(|_| "bad")?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving() {
        let t = std::env::temp_dir().join(format!("loorek-test-{}", rand_hex(8)));
        let (a, b) = (t.join("a"), t.join("b"));
        std::fs::create_dir_all(a.join("tools/x")).unwrap();
        std::fs::write(a.join("tools/x/f"), "1").unwrap();
        std::fs::write(a.join("settings.json"), "{}").unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("other"), "2").unwrap(); // not empty: copied over, not renamed
        move_tree(&a, &b).unwrap();
        assert!(!a.exists() && b.join("tools/x/f").is_file() && b.join("other").is_file() && has_data(&b));
        assert!(inside(&b.join("X"), &b) && !inside(&b, &b) && same(Path::new(r"C:\A\.\b\..\C"), Path::new(r"c:\a\c")) && !inside(Path::new(r"C:\ab"), Path::new(r"C:\a")));
        std::fs::remove_dir_all(t).unwrap();
    }
}
