// SPDX-License-Identifier: GPL-3.0-or-later
//! What is known about the plugin files of this computer. It is kept beside the
//! settings and only ever read again for a file that has not changed since.
use super::*;

const LIST: &str = "plugin-list.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Shelved {
    mark: Mark,
    classes: Vec<Class>,
}
fn read() -> Vec<Shelved> {
    let text = config().ok().and_then(|d| fs::read(d.join(LIST)).ok());
    text.and_then(|t| serde_json::from_slice(&t).ok())
        .unwrap_or_default()
}
/// The list is changed by one at a time.
static CHANGING: Mutex<()> = Mutex::new(());
fn change(edit: impl FnOnce(&mut Vec<Shelved>)) -> Result<()> {
    let _turn = locked(&CHANGING);
    let mut all = read();
    edit(&mut all);
    all.sort_by(|a, b| a.mark.path.cmp(&b.mark.path));
    process::write_config(LIST, &serde_json::to_vec_pretty(&all)?)
}

/// Lists what is in a file, in a process of its own.
pub fn scan(mark: &Mark) -> Result<Vec<Class>> {
    scan_in(Link::spawn(None)?, mark)
}
/// The same in this process.
pub fn scan_in(mut link: Link, mark: &Mark) -> Result<Vec<Class>> {
    let reply = link.request(helper::SCAN, &serde_json::to_vec(mark)?, OPEN_TIMEOUT)?;
    let classes: Vec<Class> = serde_json::from_slice(reply)?;
    drop(link);
    let new = Shelved {
        mark: mark.clone(),
        classes: classes.clone(),
    };
    // Without it the file is only looked at again.
    let _ = change(|all| {
        all.retain(|s| s.mark.path != mark.path);
        all.push(new);
    });
    Ok(classes)
}
/// Who made a plugin that is approved here.
pub fn maker(p: &Plugin) -> Option<String> {
    let mark = p.check().ok()?;
    let known = read().into_iter().find(|s| s.mark == mark);
    let classes = known
        .map(|s| s.classes)
        .or_else(|| scan(&mark).ok())
        .unwrap_or_default();
    let class = classes.into_iter().find(|c| c.id == p.id)?;
    Some(class.maker.trim().to_string()).filter(|m| !m.is_empty())
}
