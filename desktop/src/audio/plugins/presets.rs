// SPDX-License-Identifier: GPL-3.0-or-later
//! Presets in the forms the plugin formats have for them.
//!
//! A `.vstpreset` file holds the two states of a VST3 plugin, so it is read and
//! written here without running anything. CLAP plugins declare where their
//! presets are and load them on their own, both in their child process. A CLAP
//! file written here is the plugin's state as it saved it.
use super::*;
use std::{
    collections::BTreeSet as Set,
    ffi::{c_char, c_void, CStr, CString},
    ptr::null,
};

/// Presets listed for one plugin, and files looked at for them.
pub const MOST: usize = 65_536;
/// Largest preset file.
const MAX_FILE: u64 = MAX_STATE as u64;

/// One preset that a plugin offers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub from: From,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum From {
    /// A file, with the key of the preset inside it.
    File(PathBuf, Option<String>),
    /// Inside the plugin, by its key.
    Inside(Option<String>),
    /// A program of a VST3 plugin: the parameter that chooses it, and its value.
    Program(u32, f64),
}

// ---- VST3 files --------------------------------------------------------------

/// The parts of a VST3 plugin's saved state: component and controller.
pub(super) fn halves(state: &[u8]) -> Result<(&[u8], &[u8])> {
    if state.is_empty() {
        return Ok((&[], &[]));
    }
    let (size, rest) = state.split_at_checked(4).context("Damaged plugin state")?;
    let size = u32::from_ne_bytes(size.try_into()?) as usize;
    rest.split_at_checked(size).context("Damaged plugin state")
}
pub(super) fn whole(component: &[u8], controller: &[u8]) -> Vec<u8> {
    if component.is_empty() && controller.is_empty() {
        return vec![];
    }
    let mut out = Vec::with_capacity(4 + component.len() + controller.len());
    out.extend((component.len() as u32).to_ne_bytes());
    out.extend(component);
    out.extend(controller);
    out
}
/// The plugin that a `.vstpreset` file is for, by its class.
pub fn class_of(path: &Path) -> Option<String> {
    let mut head = [0; 40];
    let mut file = std::fs::File::open(path).ok()?;
    std::io::Read::read_exact(&mut file, &mut head).ok()?;
    let class = head.strip_prefix(b"VST3")?.get(4..)?;
    let hex = class.iter().all(u8::is_ascii_hexdigit);
    hex.then(|| String::from_utf8_lossy(class).into())
}
/// A `.vstpreset` file: a header, the chunks, and a list of where they are.
fn vst_file(class: &str, state: &[u8]) -> Result<Vec<u8>> {
    let (component, controller) = halves(state)?;
    ensure!(
        class.len() == 32 && class.is_ascii(),
        "Invalid VST3 class for a preset"
    );
    let mut out = b"VST3".to_vec();
    out.extend(1i32.to_le_bytes());
    out.extend(class.as_bytes());
    out.extend([0; 8]);
    let mut list = vec![];
    for (id, data) in [(b"Comp", component), (b"Cont", controller)] {
        if !data.is_empty() || id == b"Comp" {
            list.push((id, out.len() as i64, data.len() as i64));
            out.extend(data);
        }
    }
    let at = (out.len() as i64).to_le_bytes();
    out[40..48].copy_from_slice(&at);
    out.extend(b"List");
    out.extend((list.len() as i32).to_le_bytes());
    for (id, at, size) in list {
        out.extend(id);
        out.extend(at.to_le_bytes());
        out.extend(size.to_le_bytes());
    }
    Ok(out)
}
/// The state in a `.vstpreset` file that was made for this class.
fn vst_state(class: &str, file: &[u8]) -> Result<Vec<u8>> {
    const DAMAGED: &str = "This is not a VST3 preset, or it is damaged";
    let number = |at: usize| -> Result<usize> {
        let bytes = file.get(at..at + 8).context(DAMAGED)?;
        Ok(i64::from_le_bytes(bytes.try_into()?).try_into()?)
    };
    ensure!(file.starts_with(b"VST3"), DAMAGED);
    let of = file.get(8..40).context(DAMAGED)?;
    ensure!(
        of.eq_ignore_ascii_case(class.as_bytes()),
        "This preset belongs to another plugin"
    );
    let list = number(40)?;
    let head = file.get(list..).and_then(|l| l.get(..8)).context(DAMAGED)?;
    ensure!(head.starts_with(b"List"), DAMAGED);
    let count = i32::from_le_bytes(head[4..].try_into()?).clamp(0, 128) as usize;
    let mut parts: [&[u8]; 2] = [&[]; 2];
    for i in 0..count {
        let entry = list + 8 + i * 20;
        let id = file.get(entry..entry + 4).context(DAMAGED)?;
        let (at, size) = (number(entry + 4)?, number(entry + 12)?);
        let end = at.checked_add(size).context(DAMAGED)?;
        let data = file.get(at..end).context(DAMAGED)?;
        match id {
            b"Comp" => parts[0] = data,
            b"Cont" => parts[1] = data,
            _ => {}
        }
    }
    Ok(whole(parts[0], parts[1]))
}

/// What to do with a chosen file: a state to take over, or a preset that the
/// plugin has to load itself.
pub enum Loaded {
    State(Vec<u8>),
    Own(Preset),
}
#[allow(dead_code)] // Classic has no page for them.
impl Plugin {
    /// The ending of preset files of this plugin's format.
    pub fn preset_ending(&self) -> &'static str {
        if kind(&self.path) == Some("vst3") {
            "vstpreset"
        } else {
            "clap-preset"
        }
    }
    /// The settings as a preset file. `state` must have the parameters folded in.
    /// A preset file with this state, or else with the one of the project.
    pub fn preset_file(&self, state: Option<&State>) -> Result<Vec<u8>> {
        let state = state.unwrap_or(&self.state).bytes()?;
        if kind(&self.path) == Some("vst3") {
            vst_file(&self.id, state)
        } else {
            Ok(state.to_vec())
        }
    }
    pub fn read_preset(&self, path: &Path) -> Result<Loaded> {
        let size = fs::metadata(path)?.len();
        ensure!(size <= MAX_FILE, "The preset file is too large");
        let ending = path.extension().and_then(|x| x.to_str());
        if kind(&self.path) == Some("vst3") {
            return Ok(Loaded::State(vst_state(&self.id, &fs::read(path)?)?));
        }
        if ending == Some("clap-preset") {
            return Ok(Loaded::State(fs::read(path)?));
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        Ok(Loaded::Own(Preset {
            name: name.into(),
            from: From::File(fs::canonicalize(path)?, None),
        }))
    }
    /// Preset files of this plugin in the folders that VST3 sets aside for
    /// them: a folder for each maker, and in it one for each plugin.
    pub fn preset_files(&self) -> Vec<Preset> {
        if kind(&self.path) != Some("vst3") {
            return vec![];
        }
        let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".vst3/presets"));
        let roots = ["/usr/share/vst3/presets", "/usr/local/share/vst3/presets"];
        let roots = home.into_iter().chain(roots.map(PathBuf::from));
        let mut found = Set::new();
        for maker in roots.flat_map(|r| list(&r)) {
            let mut left = MOST;
            files(&maker.join(&self.label), 4, &mut left, &mut |p| {
                if p.extension().is_some_and(|x| x == "vstpreset") {
                    found.insert(p.to_path_buf());
                }
            });
        }
        let preset = |p: PathBuf| Preset {
            name: p.file_stem().unwrap_or_default().to_string_lossy().into(),
            from: From::File(p, None),
        };
        found.into_iter().map(preset).collect()
    }
}
fn list(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten();
    let mut all: Vec<_> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    all.sort();
    all
}
fn files(dir: &Path, depth: u8, left: &mut usize, f: &mut dyn FnMut(&Path)) {
    for path in list(dir) {
        if *left == 0 {
            return;
        }
        *left -= 1;
        if path.is_file() {
            f(&path);
        } else if depth > 0 && path.is_dir() {
            files(&path, depth - 1, left, f);
        }
    }
}

// ---- CLAP, in the child process ----------------------------------------------

type Text = *const c_char;
/// The plugin's side of loading presets.
#[repr(C)]
pub(super) struct Load {
    from_location: unsafe extern "C" fn(*const c_void, u32, Text, Text) -> u8,
}
#[repr(C)]
struct HostLoad {
    failed: unsafe extern "C" fn(*const c_void, u32, Text, Text, i32, Text),
    loaded: unsafe extern "C" fn(*const c_void, u32, Text, Text),
}
unsafe extern "C" fn load_failed(_: *const c_void, _: u32, _: Text, _: Text, _: i32, _: Text) {}
unsafe extern "C" fn load_done(host: *const c_void, _: u32, _: Text, _: Text) {
    super::clap::room(host).tell(helper::News::Values);
}
static HOST_LOAD: HostLoad = HostLoad {
    failed: load_failed,
    loaded: load_done,
};
pub(super) fn host_load() -> *const c_void {
    (&raw const HOST_LOAD).cast()
}
const FILE: u32 = 0;
const INSIDE: u32 = 1;
fn words(s: &Option<String>) -> Result<Option<CString>> {
    Ok(s.as_ref().map(|s| CString::new(s.as_str())).transpose()?)
}
pub(super) fn clap_load(load: *const Load, plugin: *const c_void, p: &Preset) -> Result<()> {
    let pointer = |s: &Option<CString>| s.as_ref().map_or(null(), |s| s.as_ptr());
    let (kind, place, key) = match &p.from {
        From::File(path, key) => {
            let path = CString::new(path.to_str().context("The path is not UTF-8")?)?;
            (FILE, Some(path), words(key)?)
        }
        From::Inside(key) => (INSIDE, None, words(key)?),
        From::Program(..) => bail!("This plugin has no programs"),
    };
    let (place, key) = (&place, &key);
    let done = unsafe { ((*load).from_location)(plugin, kind, pointer(place), pointer(key)) };
    ensure!(done != 0, "The plugin could not load {}", p.name);
    Ok(())
}

#[repr(C)]
struct Discovery {
    count: unsafe extern "C" fn(*const Discovery) -> u32,
    descriptor: unsafe extern "C" fn(*const Discovery, u32) -> *const ProviderInfo,
    create: unsafe extern "C" fn(*const Discovery, *const Indexer, Text) -> *const Provider,
}
#[repr(C)]
struct ProviderInfo {
    version: [u32; 3],
    id: Text,
}
#[repr(C)]
struct Provider {
    info: *const ProviderInfo,
    data: *mut c_void,
    init: unsafe extern "C" fn(*const Provider) -> u8,
    destroy: unsafe extern "C" fn(*const Provider),
    metadata: unsafe extern "C" fn(*const Provider, u32, Text, *const Receiver) -> u8,
    extension: unsafe extern "C" fn(*const Provider, Text) -> *const c_void,
}
#[repr(C)]
struct FileType {
    name: Text,
    description: Text,
    ending: Text,
}
#[repr(C)]
struct Location {
    flags: u32,
    name: Text,
    kind: u32,
    place: Text,
}
#[repr(C)]
struct Indexer {
    version: [u32; 3],
    name: Text,
    vendor: Text,
    url: Text,
    revision: Text,
    data: *mut Declared,
    file_type: unsafe extern "C" fn(*const Indexer, *const FileType) -> u8,
    location: unsafe extern "C" fn(*const Indexer, *const Location) -> u8,
    soundpack: unsafe extern "C" fn(*const Indexer, *const c_void) -> u8,
    extension: unsafe extern "C" fn(*const Indexer, Text) -> *const c_void,
}
#[derive(Default)]
struct Declared {
    endings: Vec<String>,
    places: Vec<(u32, PathBuf)>,
}
#[repr(C)]
struct PluginName {
    format: Text,
    id: Text,
}
#[repr(C)]
struct Receiver {
    data: *mut Found,
    failed: unsafe extern "C" fn(*const Receiver, i32, Text),
    begin: unsafe extern "C" fn(*const Receiver, Text, Text) -> u8,
    plugin: unsafe extern "C" fn(*const Receiver, *const PluginName),
    soundpack: unsafe extern "C" fn(*const Receiver, Text),
    flags: unsafe extern "C" fn(*const Receiver, u32),
    creator: unsafe extern "C" fn(*const Receiver, Text),
    description: unsafe extern "C" fn(*const Receiver, Text),
    times: unsafe extern "C" fn(*const Receiver, u64, u64),
    feature: unsafe extern "C" fn(*const Receiver, Text),
    extra: unsafe extern "C" fn(*const Receiver, Text, Text),
}
/// Presets as they are read, each with the plugins it is for.
#[derive(Default)]
struct Found {
    file: Option<PathBuf>,
    list: Vec<(Preset, Vec<String>)>,
}
unsafe extern "C" fn declare_type(i: *const Indexer, t: *const FileType) -> u8 {
    let ending = helper::text((*t).ending);
    (*(*i).data).endings.push(ending);
    1
}
unsafe extern "C" fn declare_place(i: *const Indexer, l: *const Location) -> u8 {
    let place = PathBuf::from(helper::text((*l).place));
    (*(*i).data).places.push(((*l).kind, place));
    1
}
unsafe extern "C" fn declare_pack(_: *const Indexer, _: *const c_void) -> u8 {
    1
}
unsafe extern "C" fn no_extension(_: *const Indexer, _: Text) -> *const c_void {
    null()
}
unsafe extern "C" fn failed(_: *const Receiver, _: i32, _: Text) {}
unsafe extern "C" fn begin(r: *const Receiver, name: Text, key: Text) -> u8 {
    let found = &mut *(*r).data;
    let key = (!key.is_null()).then(|| helper::text(key));
    let from = match &found.file {
        Some(path) => From::File(path.clone(), key),
        None => From::Inside(key),
    };
    let mut name = helper::text(name);
    if name.is_empty() {
        let stem = found.file.as_ref().and_then(|p| p.file_stem());
        name = stem.map_or("Preset".into(), |s| s.to_string_lossy().into());
    }
    found.list.push((Preset { name, from }, vec![]));
    (found.list.len() < MOST).into()
}
unsafe extern "C" fn for_plugin(r: *const Receiver, id: *const PluginName) {
    if let Some(last) = (*(*r).data).list.last_mut() {
        if CStr::from_ptr((*id).format).to_bytes() == b"clap" {
            last.1.push(helper::text((*id).id));
        }
    }
}
unsafe extern "C" fn no_text(_: *const Receiver, _: Text) {}
unsafe extern "C" fn no_flags(_: *const Receiver, _: u32) {}
unsafe extern "C" fn no_times(_: *const Receiver, _: u64, _: u64) {}
unsafe extern "C" fn no_extra(_: *const Receiver, _: Text, _: Text) {}

/// Every preset that the file's providers find for this plugin.
pub(super) fn clap_list(discovery: *const c_void, id: &str) -> Result<Vec<Preset>> {
    let mut out: Vec<Preset> = vec![];
    let Some(d) = (unsafe { discovery.cast::<Discovery>().as_ref() }) else {
        return Ok(out);
    };
    for i in 0..unsafe { (d.count)(d) }.min(64) {
        let mut declared = Declared::default();
        let indexer = Indexer {
            version: [1, 2, 2],
            name: c"TrackCraft".as_ptr(),
            vendor: c"TrackCraft contributors".as_ptr(),
            url: c"".as_ptr(),
            revision: c"0.3".as_ptr(),
            data: &mut declared,
            file_type: declare_type,
            location: declare_place,
            soundpack: declare_pack,
            extension: no_extension,
        };
        let mut found = Found::default();
        unsafe {
            let Some(info) = (d.descriptor)(d, i).as_ref() else {
                continue;
            };
            let Some(p) = (d.create)(d, &indexer, info.id).as_ref() else {
                continue;
            };
            if (p.init)(p) != 0 {
                let mut read = |kind: u32, path: Option<&Path>| {
                    let place = path.and_then(|p| CString::new(p.to_str()?).ok());
                    found.file = path.map(Path::to_path_buf);
                    let receiver = Receiver {
                        data: &mut found,
                        failed,
                        begin,
                        plugin: for_plugin,
                        soundpack: no_text,
                        flags: no_flags,
                        creator: no_text,
                        description: no_text,
                        times: no_times,
                        feature: no_text,
                        extra: no_extra,
                    };
                    let place = place.as_ref().map_or(null(), |s| s.as_ptr());
                    (p.metadata)(p, kind, place, &receiver);
                };
                for (kind, place) in declared.places.clone() {
                    if kind == INSIDE {
                        read(INSIDE, None);
                        continue;
                    }
                    let known = |p: &Path| {
                        let ending = p.extension().map_or("".into(), |x| x.to_string_lossy());
                        declared.endings.is_empty()
                            || declared
                                .endings
                                .iter()
                                .any(|e| e.is_empty() || *e == ending)
                    };
                    if place.is_file() {
                        read(FILE, Some(&place));
                    } else {
                        let mut left = MOST;
                        files(&place, 6, &mut left, &mut |p| {
                            if known(p) {
                                read(FILE, Some(p));
                            }
                        });
                    }
                }
            }
            (p.destroy)(p);
        }
        let mine = |ids: &[String]| ids.is_empty() || ids.iter().any(|x| x == id);
        let mine = found.list.into_iter().filter(|x| mine(&x.1));
        out.extend(mine.map(|x| x.0));
    }
    out.truncate(MOST);
    Ok(out)
}

#[cfg(test)]
mod checks {
    use super::*;

    #[test]
    fn vst_presets_have_the_layout_of_their_format() -> Result<()> {
        let class = "0123456789ABCDEF0123456789ABCDEF";
        let state = whole(b"component", b"own");
        let file = vst_file(class, &state)?;
        assert_eq!(&file[..8], b"VST3\x01\0\0\0");
        assert_eq!(&file[8..40], class.as_bytes());
        let list = i64::from_le_bytes(file[40..48].try_into()?) as usize;
        assert_eq!(&file[48..list], b"componentown");
        assert_eq!(&file[list..list + 12], b"List\x02\0\0\0Comp");
        assert_eq!(vst_state(class, &file)?, state);
        assert_eq!(vst_state(&class.to_lowercase(), &file)?, state);
        // An unknown chunk is skipped, and a missing one is left out.
        let bare = vst_file(class, &whole(b"component", b""))?;
        assert_eq!(vst_state(class, &bare)?, whole(b"component", b""));
        let other = "F123456789ABCDEF0123456789ABCDEF";
        assert!(vst_state(other, &file).is_err());
        for cut in [3, 20, 47, 60, file.len() - 1] {
            assert!(vst_state(class, &file[..cut]).is_err(), "{cut}");
        }
        let mut wild = file.clone();
        wild[list + 12..list + 20].copy_from_slice(&i64::MAX.to_le_bytes());
        assert!(vst_state(class, &wild).is_err());
        assert!(vst_file("short", &state).is_err());
        Ok(())
    }
}
