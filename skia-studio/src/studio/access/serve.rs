// SPDX-License-Identifier: GPL-3.0-or-later
//! Speaks the accessibility protocol about a tree: answers what is asked about
//! its things, and puts the difference between two trees into events. Only
//! reads. What would change something is handed on as a deed.
use super::{
    tree::{Act, Deed, Id, Node, Number, Role, State, Text, Tree, ROOT},
    wire::{Arg, Message},
};
use std::collections::HashSet;

const HERE: &str = "/org/a11y/atspi/accessible/";
const NOBODY: &str = "/org/a11y/atspi/null";
pub const HOME: &str = "/org/a11y/atspi/accessible/root";
pub const CACHE: &str = "/org/a11y/atspi/cache";
const OBJECT: &str = "org.a11y.atspi.Event.Object";
const WINDOW: &str = "org.a11y.atspi.Event.Window";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// Who we are on the bus.
#[derive(Default)]
pub struct Home {
    pub name: String,
    /// The place that all applications hang under.
    pub desktop: (String, String),
    /// The number that the registry gave.
    pub number: i32,
}
/// What becomes of a call.
#[derive(Debug, PartialEq)]
pub enum Done {
    Say(Message),
    Ask(Id, Deed),
    /// The registry numbers the applications.
    Number(i32),
}

pub fn path(id: Id) -> String {
    match id {
        ROOT => HOME.into(),
        id => format!("{HERE}{id:x}"),
    }
}
fn id_of(path: &str) -> Option<Id> {
    match path.strip_prefix(HERE)? {
        "root" => Some(ROOT),
        id => u64::from_str_radix(id, 16).ok(),
    }
}
fn pointer(name: &str, path: String) -> Arg {
    Arg::Group(vec![name.into(), Arg::Path(path)])
}

/// The parts of the protocol with what they hold, for those who look around.
const FACES: &[(&str, &[&str], &[&str])] = &[
    (
        "org.a11y.atspi.Accessible",
        &[
            "Name:s",
            "Description:s",
            "Parent:(so)",
            "ChildCount:i",
            "Locale:s",
            "AccessibleId:s",
            "HelpText:s",
        ],
        &[
            "GetChildAtIndex:i:(so)",
            "GetChildren::a(so)",
            "GetIndexInParent::i",
            "GetRelationSet::a(ua(so))",
            "GetRole::u",
            "GetRoleName::s",
            "GetLocalizedRoleName::s",
            "GetState::au",
            "GetAttributes::a{ss}",
            "GetApplication::(so)",
            "GetInterfaces::as",
        ],
    ),
    (
        "org.a11y.atspi.Application",
        &["ToolkitName:s", "Version:s", "AtspiVersion:s", "Id:i"],
        &["GetLocale:u:s"],
    ),
    (
        "org.a11y.atspi.Component",
        &[],
        &[
            "Contains:iiu:b",
            "GetAccessibleAtPoint:iiu:(so)",
            "GetExtents:u:(iiii)",
            "GetPosition:u:ii",
            "GetSize::ii",
            "GetLayer::u",
            "GetMDIZOrder::n",
            "GetAlpha::d",
            "GrabFocus::b",
        ],
    ),
    (
        "org.a11y.atspi.Action",
        &["NActions:i"],
        &[
            "GetDescription:i:s",
            "GetName:i:s",
            "GetLocalizedName:i:s",
            "GetKeyBinding:i:s",
            "GetActions::a(sss)",
            "DoAction:i:b",
        ],
    ),
    (
        "org.a11y.atspi.Value",
        &[
            "MinimumValue:d",
            "MaximumValue:d",
            "MinimumIncrement:d",
            "CurrentValue:d",
            "Text:s",
        ],
        &[],
    ),
    (
        "org.a11y.atspi.Text",
        &["CharacterCount:i", "CaretOffset:i"],
        &[
            "GetText:ii:s",
            "GetStringAtOffset:iu:sii",
            "GetTextAtOffset:iu:sii",
            "GetTextBeforeOffset:iu:sii",
            "GetTextAfterOffset:iu:sii",
            "GetCharacterAtOffset:i:i",
            "GetAttributes:i:a{ss}ii",
            "GetAttributeRun:ib:a{ss}ii",
            "GetDefaultAttributes::a{ss}",
            "GetDefaultAttributeSet::a{ss}",
            "GetCharacterExtents:iu:iiii",
            "GetRangeExtents:iiu:iiii",
            "GetNSelections::i",
            "GetSelection:i:ii",
        ],
    ),
    (
        "org.a11y.atspi.EditableText",
        &[],
        &["SetTextContents:s:b", "InsertText:isi:b", "DeleteText:ii:b"],
    ),
    (
        "org.a11y.atspi.Selection",
        &["NSelectedChildren:i"],
        &[
            "GetSelectedChild:i:(so)",
            "SelectChild:i:b",
            "IsChildSelected:i:b",
        ],
    ),
    (
        "org.a11y.atspi.Table",
        &[
            "NRows:i",
            "NColumns:i",
            "Caption:(so)",
            "Summary:(so)",
            "NSelectedRows:i",
            "NSelectedColumns:i",
        ],
        &[
            "GetAccessibleAt:ii:(so)",
            "GetIndexAt:ii:i",
            "GetRowAtIndex:i:i",
            "GetColumnAtIndex:i:i",
            "GetRowDescription:i:s",
            "GetColumnDescription:i:s",
            "GetRowExtentAt:ii:i",
            "GetColumnExtentAt:ii:i",
            "GetRowHeader:i:(so)",
            "GetColumnHeader:i:(so)",
            "GetSelectedRows::ai",
            "GetSelectedColumns::ai",
            "IsRowSelected:i:b",
            "IsColumnSelected:i:b",
            "IsSelected:ii:b",
            "GetRowColumnExtentsAtIndex:i:biiiib",
        ],
    ),
    (
        "org.a11y.atspi.TableCell",
        &["ColumnSpan:i", "Position:(ii)", "RowSpan:i", "Table:(so)"],
        &[
            "GetRowHeaderCells::a(so)",
            "GetColumnHeaderCells::a(so)",
            "GetRowColumnSpan::iiii",
        ],
    ),
];
fn faces(
    n: &Node,
) -> impl Iterator<
    Item = &'static (
        &'static str,
        &'static [&'static str],
        &'static [&'static str],
    ),
> {
    let on = [
        true,
        n.id == ROOT,
        n.id != ROOT,
        !n.acts.is_empty(),
        n.number.is_some(),
        n.text.is_some(),
        n.text.is_some(),
        n.selects(),
        n.grid.is_some(),
        n.cell.is_some(),
    ];
    FACES.iter().zip(on).filter(|(_, on)| *on).map(|(f, _)| f)
}
/// What an object says about itself to those who look around.
fn describe(t: &Tree, i: usize) -> String {
    let mut out = String::from("<node>");
    let arg = |of: &str, way: &str| {
        // One argument for each whole type.
        let mut out = String::new();
        let mut rest = of;
        while !rest.is_empty() {
            let mut deep = 0;
            let end = rest.char_indices().find_map(|(i, c)| {
                deep += matches!(c, '(' | '{') as i32 - matches!(c, ')' | '}') as i32;
                (deep == 0 && c != 'a').then_some(i + 1)
            });
            let (one, more) = rest.split_at(end.unwrap_or(rest.len()));
            out += &format!("<arg type=\"{one}\" direction=\"{way}\"/>");
            rest = more;
        }
        out
    };
    for (name, props, calls) in faces(&t.nodes[i]) {
        out += &format!("<interface name=\"{name}\">");
        for p in *props {
            let (p, of) = p.split_once(':').unwrap();
            let access = match p {
                "CurrentValue" | "Id" => "readwrite",
                _ => "read",
            };
            out += &format!("<property name=\"{p}\" type=\"{of}\" access=\"{access}\"/>");
        }
        for c in *calls {
            let mut c = c.split(':');
            let mut part = || c.next().unwrap_or_default();
            let (name, takes, gives) = (part(), part(), part());
            out += &format!("<method name=\"{name}\">");
            out += &arg(takes, "in");
            out += &arg(gives, "out");
            out += "</method>";
        }
        out += "</interface>";
    }
    out + "</node>"
}

pub fn answer(t: &Tree, home: &Home, m: &Message) -> Done {
    let unknown = |what: &str| Done::Say(m.refuse(what, "There is nothing like this here"));
    let ours = |id: Id| pointer(&home.name, path(id));
    if m.path == CACHE {
        return match (m.interface.as_str(), m.member.as_str()) {
            ("org.a11y.atspi.Cache", "GetItems") => {
                let all = (0..t.nodes.len()).map(|i| item(t, home, i)).collect();
                let of = "((so)(so)(so)iiassusau)".to_string();
                Done::Say(m.answer([Arg::List(of, all)]))
            }
            _ => unknown("UnknownMethod"),
        };
    }
    let Some(i) = id_of(&m.path).and_then(|id| t.find(id)) else {
        return unknown("UnknownObject");
    };
    let n = &t.nodes[i];
    if m.interface == "org.freedesktop.DBus.Introspectable" {
        return Done::Say(m.answer([describe(t, i).into()]));
    }
    if m.interface == PROPERTIES {
        return property(t, home, i, m).unwrap_or_else(|| unknown("UnknownProperty"));
    }
    if !faces(n).any(|f| f.0 == m.interface) {
        return unknown("UnknownInterface");
    }
    let child = |c: Option<usize>| match c {
        Some(c) => ours(t.nodes[c].id),
        None => pointer("", NOBODY.into()),
    };
    let place = |i: usize| usize::try_from(m.whole(i)).ok();
    let say = |body: Vec<Arg>| Done::Say(m.answer(body));
    let one = |a: Arg| Done::Say(m.answer([a]));
    // The corner that places are counted from.
    let corner = |k: usize| -> [i32; 2] {
        let from = match m.whole(k) {
            1 => t.frame(i),
            2 => Some(n.parent),
            _ => None,
        };
        let [x, y, ..] = from.and_then(|f| t.nodes[f].area).unwrap_or_default();
        [x, y]
    };
    let area = |k: usize| -> Vec<Arg> {
        let [x, y, w, h] = n.area.unwrap_or_default();
        let [ox, oy] = corner(k);
        [x - ox, y - oy, w, h].map(Arg::I32).into()
    };
    let inside = |j: usize| {
        let [ox, oy] = corner(2);
        let x = (m.whole(0) as i32).saturating_add(ox);
        let y = (m.whole(1) as i32).saturating_add(oy);
        t.nodes[j]
            .area
            .is_some_and(|[l, u, w, h]| x >= l && y >= u && x < l + w && y < u + h)
    };
    let selected = || {
        let on = |c: &&usize| t.nodes[**c].state.has(State::SELECTED);
        n.children.iter().filter(on).copied()
    };
    // Cells of a table, and the head of one.
    let cell = |r: Option<usize>, c: Option<usize>| t.cell(i, [r?, c?]);
    let head = |of: usize, at: [usize; 2], role: Role| {
        t.cell(of, at).filter(|c| t.nodes[*c].role == role)
    };
    let named = |c: Option<usize>| c.map_or("", |c| t.nodes[c].name.as_str());
    let at_index = |k: usize| place(0).and_then(|n| t.nodes[t.child(i, n)?].cell).map(|c| c[k] as i32);
    let is_on = |c: Option<usize>| c.is_some_and(|c| t.nodes[c].state.has(State::SELECTED));
    let act = || place(0).and_then(|k| n.acts.get(k));
    let text = || n.text.clone().unwrap_or_default();
    match m.member.as_str() {
        // ------------------------------------------------------- accessible
        "GetChildAtIndex" => one(child(place(0).and_then(|k| t.child(i, k)))),
        "GetChildren" => {
            let all = n.children.iter().map(|c| ours(t.nodes[*c].id)).collect();
            one(Arg::List("(so)".into(), all))
        }
        "GetIndexInParent" => one(index(t, i).into()),
        "GetRelationSet" => one(Arg::List("(ua(so))".into(), vec![])),
        "GetRole" => one((n.role as u32).into()),
        "GetRoleName" | "GetLocalizedRoleName" => one(n.role.word().into()),
        "GetState" => one(states(n)),
        "GetAttributes" if m.interface.ends_with("Accessible") => {
            let mut all = vec![];
            if matches!(n.role, Role::ListItem | Role::TreeItem | Role::Tab) {
                if let Some(k) = t.place(i) {
                    all.push(("posinset".into(), (k + 1).to_string()));
                    all.push(("setsize".into(), t.nodes[n.parent].count().to_string()));
                }
            }
            if let Some([r, c]) = n.cell {
                all.push(("rowindex".into(), (r + 1).to_string()));
                all.push(("colindex".into(), (c + 1).to_string()));
            }
            if let Some([r, c]) = n.grid {
                all.push(("rowcount".into(), r.to_string()));
                all.push(("colcount".into(), c.to_string()));
            }
            // Whoever keeps this would not hear when it has moved on.
            if !n.value.is_empty() && !n.moves {
                all.push(("valuetext".into(), n.value.clone()));
            }
            one(Arg::words(all))
        }
        "GetApplication" => one(ours(ROOT)),
        "GetInterfaces" => one(Arg::strings(faces(n).map(|f| f.0))),
        "GetLocale" => one("en".into()),
        // -------------------------------------------------------- component
        "Contains" => one(inside(i).into()),
        "GetAccessibleAtPoint" => {
            let mut at = inside(i).then_some(i);
            while let Some(c) = at.and_then(|a| {
                // What was drawn last lies on top.
                let mut all = t.nodes[a].children.iter().rev().copied();
                all.find(|c| inside(*c))
            }) {
                at = Some(c);
            }
            one(child(at))
        }
        "GetExtents" => one(Arg::Group(area(0))),
        "GetPosition" => say(area(0)[..2].to_vec()),
        "GetSize" => say(area(9)[2..].to_vec()),
        "GetLayer" => one(if n.role == Role::Frame { 7u32 } else { 3 }.into()),
        "GetMDIZOrder" => one(Arg::I16(-1)),
        "GetAlpha" => one(1f64.into()),
        "GrabFocus" => Done::Ask(n.id, Deed::Focus),
        // ----------------------------------------------------------- action
        "GetName" | "GetLocalizedName" => match act() {
            Some(a) => one(a.name().into()),
            None => unknown("InvalidArgs"),
        },
        "GetDescription" => match act() {
            Some(a) => one(a.about().into()),
            None => unknown("InvalidArgs"),
        },
        "GetKeyBinding" => one("".into()),
        "GetActions" => {
            let one_of = |a: &Act| Arg::Group(vec![a.name().into(), a.about().into(), "".into()]);
            let all = n.acts.iter().map(one_of).collect();
            one(Arg::List("(sss)".into(), all))
        }
        "DoAction" => match act() {
            Some(a) => Done::Ask(n.id, Deed::Act(*a)),
            None => one(false.into()),
        },
        // ------------------------------------------------------------- text
        "GetText" => {
            let (all, from) = (text().text, m.whole(0).max(0) as usize);
            let end = usize::try_from(m.whole(1)).unwrap_or(usize::MAX);
            one(letters(&all, from, end).into())
        }
        "GetStringAtOffset" | "GetTextAtOffset" | "GetTextBeforeOffset" | "GetTextAfterOffset" => {
            let unit = match (m.member.as_str(), m.whole(1)) {
                (_, 0) => Unit::Letter,
                (_, 1) => Unit::Word,
                ("GetStringAtOffset", _) => Unit::All,
                (_, 2) => Unit::Word,
                _ => Unit::All,
            };
            let go = match m.member.as_str() {
                "GetTextBeforeOffset" => -1,
                "GetTextAfterOffset" => 1,
                _ => 0,
            };
            let (from, end) = stretch(&text().text, m.whole(0).max(0) as usize, unit, go);
            say(vec![
                letters(&text().text, from, end).into(),
                (from as i32).into(),
                (end as i32).into(),
            ])
        }
        "GetCharacterAtOffset" => {
            let c = place(0).and_then(|k| text().text.chars().nth(k));
            one(c.map_or(0, |c| c as i32).into())
        }
        "GetAttributes" | "GetAttributeRun" => {
            let end = text().text.chars().count() as i32;
            say(vec![Arg::words([]), 0.into(), end.into()])
        }
        "GetDefaultAttributes" | "GetDefaultAttributeSet" => one(Arg::words([])),
        "GetCharacterExtents" => say(area(1)),
        "GetRangeExtents" => say(area(2)),
        "GetNSelections" => one((marked(&text()).is_some() as i32).into()),
        "GetSelection" => {
            let (a, b) = marked(&text()).unwrap_or_default();
            say(vec![(a as i32).into(), (b as i32).into()])
        }
        "SetTextContents" => Done::Ask(n.id, Deed::Write(m.text(0).into())),
        "InsertText" => {
            let n_ = usize::try_from(m.whole(2)).unwrap_or(usize::MAX);
            let new = letters(m.text(1), 0, n_);
            Done::Ask(n.id, Deed::Insert(m.whole(0).max(0) as usize, new))
        }
        "DeleteText" => {
            let end = usize::try_from(m.whole(1)).unwrap_or(usize::MAX);
            Done::Ask(n.id, Deed::Cut(m.whole(0).max(0) as usize, end))
        }
        // -------------------------------------------------------- selection
        "GetSelectedChild" => one(child(place(0).and_then(|k| selected().nth(k)))),
        "IsChildSelected" => {
            let c = place(0).and_then(|k| t.child(i, k));
            one(c
                .is_some_and(|c| t.nodes[c].state.has(State::SELECTED))
                .into())
        }
        "SelectChild" => match place(0).filter(|k| *k < n.count()) {
            Some(k) => Done::Ask(n.id, Deed::Pick(k)),
            None => one(false.into()),
        },
        // ----------------------------------------------------------- tables
        "GetAccessibleAt" => one(child(cell(place(0), place(1)))),
        "GetIndexAt" => one(cell(place(0), place(1)).map_or(-1, |c| index(t, c)).into()),
        "GetRowAtIndex" => one(at_index(0).unwrap_or(-1).into()),
        "GetColumnAtIndex" => one(at_index(1).unwrap_or(-1).into()),
        "GetRowDescription" => one(named(cell(place(0), Some(0))).into()),
        "GetColumnDescription" => one(named(cell(Some(0), place(0))).into()),
        "GetRowExtentAt" | "GetColumnExtentAt" => one(1.into()),
        "GetRowHeader" => one(child(cell(place(0), Some(0)))),
        "GetColumnHeader" => one(child(cell(Some(0), place(0)))),
        "GetSelectedRows" | "GetSelectedColumns" => one(Arg::List("i".into(), vec![])),
        "IsRowSelected" | "IsColumnSelected" => one(false.into()),
        "IsSelected" => one(is_on(cell(place(0), place(1))).into()),
        "GetRowColumnExtentsAtIndex" => {
            let c = place(0).and_then(|k| t.child(i, k));
            let at = c.and_then(|c| t.nodes[c].cell);
            let [r, k] = at.unwrap_or_default().map(|x| Arg::I32(x as i32));
            let on = Arg::Bool(is_on(c));
            say(vec![at.is_some().into(), r, k, 1.into(), 1.into(), on])
        }
        "GetRowHeaderCells" | "GetColumnHeaderCells" => {
            let [r, c] = n.cell.unwrap_or_default();
            let (at, role) = match m.member.as_str() {
                "GetRowHeaderCells" => ([r, 0], Role::RowHead),
                _ => ([0, c], Role::ColumnHead),
            };
            let own = head(n.parent, at, role).filter(|h| *h != i);
            let all = own.map(|h| ours(t.nodes[h].id)).into_iter().collect();
            one(Arg::List("(so)".into(), all))
        }
        "GetRowColumnSpan" => {
            let [r, c] = n.cell.unwrap_or_default().map(|x| Arg::I32(x as i32));
            say(vec![r, c, 1.into(), 1.into()])
        }
        _ => unknown("UnknownMethod"),
    }
}
fn property(t: &Tree, home: &Home, i: usize, m: &Message) -> Option<Done> {
    let n = &t.nodes[i];
    let face = faces(n).find(|f| f.0 == m.text(0));
    let read = |name: &str| -> Option<Arg> {
        let num = |f: fn(&Number) -> f64| n.number.as_ref().map(|x| f(x).into());
        Some(match name {
            "Name" => n.name.as_str().into(),
            "Description" | "HelpText" => n.about.as_str().into(),
            "Parent" if n.id == ROOT => pointer(&home.desktop.0, home.desktop.1.clone()),
            "Parent" => pointer(&home.name, path(t.nodes[n.parent].id)),
            "ChildCount" => (n.count() as i32).into(),
            "Locale" => "en".into(),
            "AccessibleId" => format!("{:x}", n.id).into(),
            "ToolkitName" => t.nodes[0].name.as_str().into(),
            "Version" => env!("CARGO_PKG_VERSION").into(),
            "AtspiVersion" => "2.1".into(),
            "Id" => home.number.into(),
            "NActions" => (n.acts.len() as i32).into(),
            "MinimumValue" => num(|x| x.low)?,
            "MaximumValue" => num(|x| x.high)?,
            "MinimumIncrement" => num(|x| x.step)?,
            "CurrentValue" => num(|x| x.now)?,
            "Text" => n.value.as_str().into(),
            "CharacterCount" => (n.text.as_ref()?.text.chars().count() as i32).into(),
            "CaretOffset" => (n.text.as_ref()?.caret as i32).into(),
            "NSelectedChildren" => {
                let on = |c: &&usize| t.nodes[**c].state.has(State::SELECTED);
                (n.children.iter().filter(on).count() as i32).into()
            }
            "NRows" => (n.grid?[0] as i32).into(),
            "NColumns" => (n.grid?[1] as i32).into(),
            "Caption" | "Summary" => pointer("", NOBODY.into()),
            "NSelectedRows" | "NSelectedColumns" => 0.into(),
            "ColumnSpan" | "RowSpan" => 1.into(),
            "Position" => Arg::Group(n.cell?.map(|x| Arg::I32(x as i32)).into()),
            "Table" => pointer(&home.name, path(t.nodes[n.parent].id)),
            _ => return None,
        })
    };
    let names = || {
        face.iter()
            .flat_map(|f| f.1)
            .map(|p| p.split(':').next().unwrap())
    };
    Some(Done::Say(match m.member.as_str() {
        "Get" => {
            let name = names().find(|p| *p == m.text(1))?;
            m.answer([Arg::any(read(name)?)])
        }
        "GetAll" => {
            let all = names().filter_map(|p| Some((p.to_string(), read(p)?)));
            m.answer([Arg::named(all)])
        }
        "Set" => {
            face?;
            match m.text(1) {
                "Id" if n.id == ROOT => return Some(Done::Number(m.whole(2) as i32)),
                "CurrentValue" if n.number.is_some() => {
                    let v = m.arg(2).and_then(Arg::number).filter(|v| v.is_finite());
                    return Some(match v {
                        Some(v) => Done::Ask(n.id, Deed::Set(v)),
                        None => Done::Say(m.refuse("InvalidArgs", "A number is needed")),
                    });
                }
                _ => m.refuse("PropertyReadOnly", "This cannot be set"),
            }
        }
        _ => return None,
    }))
}
fn index(t: &Tree, i: usize) -> i32 {
    match i {
        0 => -1,
        _ => t.place(i).map_or(-1, |k| k as i32),
    }
}
fn states(n: &Node) -> Arg {
    let (low, high) = (n.state.0 as u32, (n.state.0 >> 32) as u32);
    Arg::List("u".into(), vec![low.into(), high.into()])
}
/// Everything about one thing at once, for those who keep a copy.
fn item(t: &Tree, home: &Home, i: usize) -> Arg {
    let n = &t.nodes[i];
    let ours = |id: Id| pointer(&home.name, path(id));
    Arg::Group(vec![
        ours(n.id),
        ours(ROOT),
        match i {
            0 => pointer(&home.desktop.0, home.desktop.1.clone()),
            _ => ours(t.nodes[n.parent].id),
        },
        index(t, i).into(),
        (n.count() as i32).into(),
        Arg::strings(faces(n).map(|f| f.0)),
        n.name.as_str().into(),
        (n.role as u32).into(),
        n.about.as_str().into(),
        states(n),
    ])
}

// ---------------------------------------------------------------------- text

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Letter,
    Word,
    /// A field has one line.
    All,
}
fn letters(all: &str, from: usize, end: usize) -> String {
    let n = end.saturating_sub(from);
    all.chars().skip(from).take(n).collect()
}
fn marked(t: &Text) -> Option<(usize, usize)> {
    let n = t.text.chars().count();
    (t.marked && n > 0).then_some((0, n))
}
/// The letter, word or line at a place, or the one before or after it.
fn stretch(all: &str, at: usize, unit: Unit, go: i32) -> (usize, usize) {
    let c: Vec<char> = all.chars().collect();
    let end = c.len();
    let begins = |i: usize| match unit {
        Unit::Letter => true,
        Unit::Word => i == 0 || !c[i].is_whitespace() && c[i - 1].is_whitespace(),
        Unit::All => i == 0,
    };
    let cuts: Vec<usize> = (0..end).filter(|i| begins(*i)).chain([end]).collect();
    // Behind the last letter there is nothing.
    let Some(k) = cuts.windows(2).position(|w| (w[0]..w[1]).contains(&at)) else {
        return match (go, cuts.len()) {
            (-1, n @ 2..) => (cuts[n - 2], end),
            _ => (end, end),
        };
    };
    let Some(k) = k.checked_add_signed(go as isize) else {
        return (0, 0);
    };
    match cuts.get(k..k + 2) {
        Some(w) => (w[0], w[1]),
        None => (end, end),
    }
}

// -------------------------------------------------------------------- events

fn event(id: Id, face: &str, member: &str, detail: &str, two: [i32; 2], any: Arg) -> Message {
    Message::signal(&path(id), face, member).with([
        detail.into(),
        two[0].into(),
        two[1].into(),
        Arg::any(any),
        Arg::named([]),
    ])
}
/// Something is said that no control says. `hard` interrupts.
pub fn announce(t: &Tree, text: &str, hard: bool) -> Message {
    let active = |n: &&Node| n.state.has(State::ACTIVE);
    let from = t.nodes.iter().find(active).map_or(ROOT, |n| n.id);
    let how = if hard { 2 } else { 1 };
    event(from, OBJECT, "Announcement", "", [how, 0], text.into())
}
/// The events that lead from one tree to the next, in the order that a reader
/// needs them in: what is gone and what is new, what has changed, the window,
/// and last of all what has the focus now.
pub fn events(old: Option<&Tree>, new: &Tree, name: &str) -> Vec<Message> {
    let mut out = vec![];
    let nothing = Tree::new(&new.nodes[0].name);
    let ours = |id: Id| pointer(name, path(id));
    let first = old.is_none();
    let old = old.unwrap_or(&nothing);
    if !first {
        families(old, new, &ours, &mut out);
    }
    let turn =
        |id: Id, s: &str, on: bool| event(id, OBJECT, "StateChanged", s, [on as i32, 0], 0.into());
    let (from, to) = (old.focus(), new.focus());
    let from = from.map(|i| old.nodes[i].id);
    let left = from.filter(|_| from != to.map(|i| new.nodes[i].id));
    // What gets the focus is read with its value, as after a list of choices.
    let came = to.map(|i| new.nodes[i].id).filter(|id| from != Some(*id));
    let mut late = vec![];
    let held = |s: State| matches!(s, State::FOCUSED | State::ACTIVE);
    for n in &new.nodes {
        let was = old.find(n.id).map(|i| &old.nodes[i]);
        // What only now came is asked for by those who want to know.
        if let Some(was) = was {
            // What the focus leaves is not to be read once more before that.
            let out = if left == Some(n.id) {
                &mut late
            } else {
                &mut out
            };
            let mut say = |what: &str, any: Arg| {
                out.push(event(n.id, OBJECT, "PropertyChange", what, [0, 0], any));
            };
            if was.name != n.name {
                say("accessible-name", n.name.as_str().into());
            }
            if was.about != n.about {
                say("accessible-description", n.about.as_str().into());
            }
            if was.role != n.role {
                say("accessible-role", (n.role as u32).into());
            }
            for (s, word) in State::WORDS {
                if !held(*s) && was.state.has(*s) != n.state.has(*s) {
                    out.push(turn(n.id, word, n.state.has(*s)));
                }
            }
            if let (Some(a), Some(b)) = (&was.text, &n.text) {
                typed(n.id, a, b, out);
            }
            if was.value != n.value && !n.moves {
                let v = n.value.as_str().into();
                out.push(event(
                    n.id,
                    OBJECT,
                    "AttributesChanged",
                    "valuetext",
                    [0, 0],
                    v,
                ));
            }
            if let Some(x) = n.number.as_ref().filter(|_| ![left, came].contains(&Some(n.id)) && !n.moves) {
                if was.value != n.value || was.number.as_ref().map(|x| x.now) != Some(x.now) {
                    let now = x.now.into();
                    late.push(event(
                        n.id,
                        OBJECT,
                        "PropertyChange",
                        "accessible-value",
                        [0, 0],
                        now,
                    ));
                }
            }
        }
        if n.selects() {
            let on = |t: &Tree, i: usize| -> Vec<Id> {
                let all = t.nodes[i].children.iter().map(|c| &t.nodes[*c]);
                all.filter(|c| c.state.has(State::SELECTED))
                    .map(|c| c.id)
                    .collect()
            };
            let now = new.find(n.id).map(|i| on(new, i));
            let before = old.find(n.id).map(|i| on(old, i));
            if was.is_some() && now != before {
                out.push(event(
                    n.id,
                    OBJECT,
                    "SelectionChanged",
                    "",
                    [0, 0],
                    0.into(),
                ));
            }
        }
    }
    let of = |t: &Tree, s: State| {
        let all = t.nodes.iter().filter(move |n| n.state.has(s));
        all.map(|n| (n.id, n.name.clone())).collect::<Vec<_>>()
    };
    let (was, now) = (of(old, State::ACTIVE), of(new, State::ACTIVE));
    let window = |id: Id, what: &str, name: &str| event(id, WINDOW, what, "", [0, 0], name.into());
    for (id, name) in was.iter().filter(|w| !now.iter().any(|n| n.0 == w.0)) {
        if new.find(*id).is_some() {
            out.push(turn(*id, "active", false));
            out.push(window(*id, "Deactivate", name));
        }
    }
    for (id, name) in now.iter().filter(|n| !was.iter().any(|w| w.0 == n.0)) {
        out.push(window(*id, "Activate", name));
        out.push(turn(*id, "active", true));
    }
    let (was, now) = (of(old, State::FOCUSED), of(new, State::FOCUSED));
    if was.first().map(|x| x.0) != now.first().map(|x| x.0) {
        for (id, _) in was.iter().filter(|x| new.find(x.0).is_some()) {
            out.push(turn(*id, "focused", false));
        }
        for (id, _) in now {
            let i = new.find(id).unwrap();
            let p = &new.nodes[new.nodes[i].parent];
            if p.selects() {
                let c = ours(id);
                let at = index(new, i);
                out.push(event(
                    p.id,
                    OBJECT,
                    "ActiveDescendantChanged",
                    "",
                    [at, 0],
                    c,
                ));
            }
            out.push(turn(id, "focused", true));
        }
    }
    out.extend(late);
    out
}
/// Children that went and came. Only the topmost of each are told.
fn families(old: &Tree, new: &Tree, ours: &dyn Fn(Id) -> Arg, out: &mut Vec<Message>) {
    // A long list tells its parts when it is asked.
    let quiet = |n: &Node| n.state.has(State::MANAGES);
    let ids = |t: &Tree, i: usize| -> Vec<Id> {
        let all = t.nodes[i].children.iter();
        all.map(|c| t.nodes[*c].id).collect()
    };
    let mut say = |p: Id, what: &str, at: usize, c: Id| {
        let two = [at as i32, 0];
        out.push(event(p, OBJECT, "ChildrenChanged", what, two, ours(c)));
    };
    for (i, n) in new.nodes.iter().enumerate() {
        let Some(j) = old.find(n.id) else { continue };
        if quiet(n) || quiet(&old.nodes[j]) {
            continue;
        }
        let (was, now) = (ids(old, j), ids(new, i));
        if was == now {
            continue;
        }
        let (a, b): (HashSet<Id>, HashSet<Id>) =
            (was.iter().copied().collect(), now.iter().copied().collect());
        let stay = |all: &[Id]| -> Vec<Id> {
            let both = |c: &&Id| a.contains(c) && b.contains(c);
            all.iter().filter(both).copied().collect()
        };
        // In another order they all go and come again.
        let mixed = stay(&was) != stay(&now);
        for (k, c) in was.iter().enumerate().rev() {
            if mixed || !b.contains(c) {
                say(n.id, "remove", k, *c);
            }
        }
        for (k, c) in now.iter().enumerate() {
            if mixed || !a.contains(c) {
                say(n.id, "add", k, *c);
            }
        }
    }
    // Whoever kept a copy of these lets go of it.
    for n in old.nodes.iter().filter(|n| new.find(n.id).is_none()) {
        out.push(
            Message::signal(CACHE, "org.a11y.atspi.Cache", "RemoveAccessible").with([ours(n.id)]),
        );
    }
}
fn typed(id: Id, a: &Text, b: &Text, out: &mut Vec<Message>) {
    if a.text != b.text {
        let (x, y): (Vec<char>, Vec<char>) = (a.text.chars().collect(), b.text.chars().collect());
        let same = x.iter().zip(&y).take_while(|(p, q)| p == q).count();
        let most = x.len().min(y.len()) - same;
        let tail = x.iter().rev().zip(y.iter().rev());
        let tail = tail.take(most).take_while(|(p, q)| p == q).count();
        let mut say = |what: &str, of: &[char]| {
            if !of.is_empty() {
                let two = [same as i32, of.len() as i32];
                let of: String = of.iter().collect();
                out.push(event(id, OBJECT, "TextChanged", what, two, of.into()));
            }
        };
        say("delete", &x[same..x.len() - tail]);
        say("insert", &y[same..y.len() - tail]);
    }
    if a.caret != b.caret {
        let two = [b.caret as i32, 0];
        out.push(event(id, OBJECT, "TextCaretMoved", "", two, 0.into()));
    }
    if marked(a) != marked(b) {
        out.push(event(
            id,
            OBJECT,
            "TextSelectionChanged",
            "",
            [0, 0],
            0.into(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tree::mark;
    use super::*;

    fn tree() -> Tree {
        let mut t = Tree::new("Test");
        let mut f = Node::new(mark("window"), Role::Frame, "Song");
        f.state |= State::ACTIVE;
        f.area = Some([100, 50, 800, 600]);
        let f = t.add(0, f);
        let mut s = Node::new(mark("cutoff"), Role::Slider, "Cutoff");
        s.state |= State::FOCUSABLE | State::FOCUSED;
        s.value = "1.20 kilohertz".into();
        s.number = Some(Number {
            low: 30.,
            high: 20000.,
            step: 10.,
            now: 1200.,
        });
        s.acts = vec![Act::Up, Act::Down];
        s.area = Some([110, 70, 200, 20]);
        t.add(f, s);
        let list = t.add(f, Node::new(mark("list"), Role::List, "Results"));
        for i in 0..4 {
            let mut n = Node::new(
                mark(&format!("row {i}")),
                Role::ListItem,
                format!("Row {i}"),
            );
            n.state |= State::SELECTABLE;
            n.state.put(State::SELECTED, i == 1);
            t.add(list, n);
        }
        let mut g = Node::new(mark("table"), Role::Table, "Zones");
        g.grid = Some([2, 2]);
        let g = t.add(f, g);
        for (name, role, at) in [
            ("Zone", Role::ColumnHead, [0, 0]),
            ("Lowest key", Role::ColumnHead, [0, 1]),
            ("Zone 1", Role::RowHead, [1, 0]),
            ("C 2", Role::Cell, [1, 1]),
        ] {
            let mut n = Node::new(mark(name), role, name);
            n.cell = Some(at);
            t.add(g, n);
        }
        let mut e = Node::new(mark("entry"), Role::Entry, "Search");
        e.text = Some(Text {
            text: "two words".into(),
            caret: 9,
            marked: false,
        });
        t.add(f, e);
        t
    }
    fn home() -> Home {
        Home {
            name: ":1.7".into(),
            desktop: (":1.0".into(), HOME.into()),
            number: 3,
        }
    }
    fn ask(of: &str, face: &str, member: &str, with: Vec<Arg>) -> Done {
        let face = format!("org.a11y.atspi.{face}");
        let m = Message::call(":1.7", &path(mark(of)), &face, member).with(with);
        answer(&tree(), &home(), &m)
    }
    fn body(d: Done) -> Vec<Arg> {
        match d {
            Done::Say(m) => m.body,
            d => panic!("{d:?}"),
        }
    }
    #[test]
    fn every_call_that_is_told_of_is_answered_with_what_it_promises() {
        let t = tree();
        for n in &t.nodes {
            for (face, props, calls) in faces(n) {
                for c in *calls {
                    let mut c = c.split(':');
                    let mut part = || c.next().unwrap();
                    let (name, takes, gives) = (part(), part(), part());
                    let with = takes.chars().map(|c| match c {
                        'i' => 0.into(),
                        'u' => 0u32.into(),
                        'b' => false.into(),
                        's' => "x".into(),
                        c => panic!("{c}"),
                    });
                    let m = Message::call("", &path(n.id), face, name).with(with);
                    match answer(&t, &home(), &m) {
                        Done::Say(a) => {
                            let mut of = String::new();
                            a.body.iter().for_each(|a| a.sign(&mut of));
                            assert_eq!(of, gives, "{face} {name}: {a:?}");
                        }
                        Done::Ask(id, _) => assert_eq!((id, gives), (n.id, "b"), "{name}"),
                        d => panic!("{d:?}"),
                    }
                }
                let all =
                    Message::call("", &path(n.id), PROPERTIES, "GetAll").with([(*face).into()]);
                assert_eq!(
                    body(answer(&t, &home(), &all))[0].items().len(),
                    props.len()
                );
                for p in *props {
                    let (name, kind) = p.split_once(':').unwrap();
                    let get = Message::call("", &path(n.id), PROPERTIES, "Get");
                    let get = get.with([(*face).into(), name.into()]);
                    let Arg::Any(v) = &body(answer(&t, &home(), &get))[0] else {
                        panic!("{p}")
                    };
                    let mut of = String::new();
                    v.sign(&mut of);
                    assert_eq!(of, kind, "{p}");
                }
            }
            assert!(describe(&t, t.find(n.id).unwrap()).ends_with("</interface></node>"));
        }
    }
    #[test]
    fn places_text_and_selection_are_told_as_the_protocol_wants_them() {
        let places = |k: i64| {
            body(ask(
                "cutoff",
                "Component",
                "GetExtents",
                vec![Arg::U32(k as u32)],
            ))
        };
        assert_eq!(places(0)[0].items()[..2], [Arg::I32(110), Arg::I32(70)]);
        assert_eq!(places(1)[0].items()[..2], [Arg::I32(10), Arg::I32(20)]);
        let at = |i: i32, k: u32| {
            body(ask(
                "entry",
                "Text",
                "GetStringAtOffset",
                vec![i.into(), k.into()],
            ))
        };
        assert_eq!(at(5, 1), ["words".into(), Arg::I32(4), Arg::I32(9)]);
        assert_eq!(at(1, 1), ["two ".into(), Arg::I32(0), Arg::I32(4)]);
        assert_eq!(at(0, 0), ["t".into(), Arg::I32(0), Arg::I32(1)]);
        assert_eq!(at(2, 3), ["two words".into(), Arg::I32(0), Arg::I32(9)]);
        assert_eq!(at(9, 1), ["".into(), Arg::I32(9), Arg::I32(9)]);
        assert_eq!(stretch("a b", 9, Unit::Word, -1), (2, 3));
        assert_eq!(stretch("a b", 0, Unit::Word, -1), (0, 0));
        assert_eq!(stretch("", 0, Unit::Letter, 0), (0, 0));
        let got = body(ask("list", "Selection", "GetSelectedChild", vec![0.into()]));
        assert_eq!(got[0].items()[1], Arg::Path(path(mark("row 1"))));
        let far = ask("list", "Selection", "SelectChild", vec![4.into()]);
        assert_eq!(body(far), [Arg::Bool(false)]);
        let near = ask("list", "Selection", "SelectChild", vec![3.into()]);
        assert_eq!(near, Done::Ask(mark("list"), Deed::Pick(3)));
    }
    #[test]
    fn a_table_is_walked_by_rows_and_columns_with_its_heads() {
        let whole = |k: i32| Arg::I32(k);
        let to = |d: Vec<Arg>| d[0].items().get(1).cloned();
        let at = |r: i32, c: i32| {
            to(body(ask("table", "Table", "GetAccessibleAt", vec![whole(r), whole(c)])))
        };
        assert_eq!(at(1, 1), Some(Arg::Path(path(mark("C 2")))));
        assert_eq!(at(5, 1), Some(Arg::Path(NOBODY.into())));
        let index = body(ask("table", "Table", "GetIndexAt", vec![whole(1), whole(0)]));
        assert_eq!(index, [Arg::I32(2)]);
        let row = body(ask("table", "Table", "GetRowAtIndex", vec![whole(3)]));
        assert_eq!(row, [Arg::I32(1)]);
        let name = body(ask("table", "Table", "GetColumnDescription", vec![whole(1)]));
        assert_eq!(name, ["Lowest key".into()]);
        for (call, name) in [("GetRowHeaderCells", "Zone 1"), ("GetColumnHeaderCells", "Lowest key")] {
            let all = body(ask("C 2", "TableCell", call, vec![]));
            assert_eq!(all[0].items()[0].items()[1], Arg::Path(path(mark(name))));
        }
        let t = tree();
        let get = Message::call("", &path(mark("C 2")), PROPERTIES, "Get");
        let get = get.with(["org.a11y.atspi.TableCell".into(), "Position".into()]);
        let place = Arg::any(Arg::Group(vec![whole(1), whole(1)]));
        assert_eq!(body(answer(&t, &home(), &get)), [place]);
    }
    /// Events in short: member, detail, first number and what it is about.
    fn short(all: &[Message], t: &Tree) -> Vec<String> {
        let all = all.iter().filter(|m| m.member != "RemoveAccessible");
        all.map(|m| {
            let n = id_of(&m.path).and_then(|id| t.find(id)).unwrap();
            format!(
                "{} {} {} {}",
                t.nodes[n].name,
                m.member,
                m.text(0),
                m.whole(1)
            )
        })
        .collect()
    }
    #[test]
    fn only_what_has_changed_is_told_and_the_focus_comes_last() {
        let old = tree();
        assert!(events(Some(&old), &old.clone(), ":1.7").is_empty());
        let first = events(None, &old, ":1.7");
        assert_eq!(
            short(&first, &old),
            [
                "Song Activate  0",
                "Song StateChanged active 1",
                "Cutoff StateChanged focused 1"
            ]
        );
        let mut new = old.clone();
        let i = new.find(mark("cutoff")).unwrap();
        new.nodes[i].value = "1.3 kilohertz".into();
        new.nodes[i].number.as_mut().unwrap().now = 1300.;
        let told = events(Some(&old), &new, ":1.7");
        assert_eq!(
            short(&told, &new),
            [
                "Cutoff AttributesChanged valuetext 0",
                "Cutoff PropertyChange accessible-value 0"
            ]
        );
        assert_eq!(told[1].arg(3), Some(&Arg::any(1300.)));
        // The second row goes, and the focus moves to the third.
        let mut new = Tree::new("Test");
        for n in &old.nodes[1..] {
            if n.id == mark("row 1") {
                continue;
            }
            let mut n = n.clone();
            n.children.clear();
            n.state.put(State::FOCUSED, n.id == mark("row 2"));
            n.state.put(State::SELECTED, n.id == mark("row 2"));
            let p = new.find(old.nodes[n.parent].id).unwrap();
            new.add(p, n);
        }
        assert_eq!(
            short(&events(Some(&old), &new, ":1.7"), &new),
            [
                "Results ChildrenChanged remove 1",
                "Results SelectionChanged  0",
                "Row 2 StateChanged selected 1",
                "Cutoff StateChanged focused 0",
                "Results ActiveDescendantChanged  1",
                "Row 2 StateChanged focused 1"
            ]
        );
    }
    #[test]
    fn typing_is_told_letter_by_letter() {
        let says = |a: &str, b: &str| {
            let text = |s: &str| Text {
                text: s.into(),
                caret: s.chars().count(),
                marked: false,
            };
            let mut out = vec![];
            typed(1, &text(a), &text(b), &mut out);
            out.iter()
                .map(|m| {
                    let of = m.arg(3).and_then(Arg::text).unwrap_or_default();
                    format!("{} {} {} {of}", m.member, m.text(0), m.whole(1))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            says("cü", "cüt"),
            ["TextChanged insert 2 t", "TextCaretMoved  3 "]
        );
        assert_eq!(
            says("aab", "ab"),
            ["TextChanged delete 1 a", "TextCaretMoved  2 "]
        );
        assert_eq!(
            says("old", "new"),
            ["TextChanged delete 0 old", "TextChanged insert 0 new"]
        );
    }
}
