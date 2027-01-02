// SPDX-License-Identifier: GPL-3.0-or-later
//! The manual and the key reference as files, in plain text and as web pages
//! that need nothing else, and languages that are read from a folder.
//! What is written says nothing about the computer or its user.
use super::{
    article::{keys, plain},
    pictures, search,
    text::{Book, Span},
    *,
};
use crate::studio::commands::registry;
use std::fs;

/// Folders with texts, by name. Anything that is no plain name is left out.
pub fn languages(folder: &Path) -> Vec<String> {
    let mut all: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && n.chars().count() <= 40)
        .collect();
    all.sort();
    all.truncate(40);
    all
}
/// The texts of a language: every file of the folder that ends in `.txt`.
pub fn read(folder: &Path) -> Result<Book> {
    let mut files: Vec<PathBuf> = fs::read_dir(folder)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    files.sort();
    ensure!(!files.is_empty(), "there are no text files in it");
    let mut texts = vec![];
    for p in files.iter().take(200) {
        ensure!(p.metadata()?.len() <= 8 << 20, "a file is too large");
        let name = p.file_stem().unwrap_or_default().to_string_lossy();
        texts.push((name.into_owned(), fs::read_to_string(p)?));
    }
    Ok(Book::read(
        texts.iter().map(|(n, t)| (n.as_str(), t.as_str())),
    ))
}

fn escape(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}
/// A line of text folded at spaces.
fn wrap(out: &mut String, text: &str, first: &str, rest: &str) {
    const WIDE: usize = 78;
    let mut line = first.to_string();
    let mut empty = true;
    for word in text.split_whitespace() {
        let long = line.chars().count() + word.chars().count() + usize::from(!empty) > WIDE;
        if long && !empty {
            out.push_str(line.trim_end());
            out.push('\n');
            line = rest.into();
            empty = true;
        }
        if !empty {
            line.push(' ');
        }
        line.push_str(word);
        empty = false;
    }
    out.push_str(line.trim_end());
    out.push('\n');
}
const STYLE: &str = "body{font:16px/1.5 sans-serif;max-width:46em;margin:2em auto;padding:0 1em;\
color:#222;background:#fff}h1,h2,h3{line-height:1.2}h2{border-top:1px solid #bbb;padding-top:1em}\
section{margin:0 0 2em}dt{font-weight:bold;margin-top:.7em}dd{margin:0 0 0 1.5em}\
.range,.kind{color:#666}kbd{border:1px solid #999;border-radius:3px;padding:0 .3em;font-size:.9em}\
table{border-collapse:collapse;width:100%}td,th{text-align:left;vertical-align:top;\
padding:.25em .8em .25em 0;border-bottom:1px solid #ddd}\
@media(prefers-color-scheme:dark){body{color:#ddd;background:#1c1c1c}a{color:#8bf}\
.range,.kind{color:#aaa}td,th{border-color:#444}h2{border-color:#555}}";

fn page(title: &str, body: &str) -> String {
    let title = escape(title);
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n\
         <style>{STYLE}</style>\n</head>\n<body>\n<h1>{title}</h1>\n{body}</body>\n</html>\n"
    )
}
/// Every topic with its settings, keys and links, one after the other.
pub fn manual(texts: &Texts, map: &keymap::Keymap) -> (String, String) {
    let (mut txt, mut toc, mut html) = (String::new(), String::new(), String::new());
    let title = texts.word("manual");
    txt += &format!("{title}\n{}\n", "=".repeat(title.chars().count()));
    let rich = |all: &[Span]| -> String {
        let one = |s: &Span| match s {
            Span::Text(t) => escape(t),
            Span::Link(id, words) => format!("<a href=\"#{id}\">{}</a>", escape(words)),
            Span::Key(id) => {
                let key = article::key_name(texts, map, id);
                format!("<kbd>{}</kbd>", escape(&key))
            }
        };
        all.iter().map(one).collect()
    };
    let mut area = "";
    let topics = search::topics(texts);
    for t in &topics {
        if texts.area(&t.id) != area {
            if !area.is_empty() {
                toc += "</ul>\n";
            }
            area = texts.area(&t.id);
            let name = known(area).show().into_owned();
            txt += &format!(
                "\n\n{}\n{}\n",
                name.to_uppercase(),
                "-".repeat(name.chars().count())
            );
            html += &format!("<h2>{}</h2>\n", escape(&name));
            toc += &format!("<h3>{}</h3>\n<ul>\n", escape(&name));
        }
        let a = texts.article(&Place::topic(&t.id));
        let head = escape(&a.title);
        toc += &format!("<li><a href=\"#{}\">{head}</a></li>\n", t.id);
        html += &format!("<section id=\"{}\">\n<h3>{head}</h3>\n", t.id);
        txt += &format!("\n\n{}\n", a.title);
        for (_, piece) in &a.pieces {
            match piece {
                Piece::Text(all) => {
                    txt.push('\n');
                    wrap(&mut txt, &plain(texts, map, all), "", "");
                    html += &format!("<p>{}</p>\n", rich(all));
                }
                Piece::Item(all) => {
                    wrap(&mut txt, &plain(texts, map, all), "- ", "  ");
                    html += &format!("<ul><li>{}</li></ul>\n", rich(all));
                }
                Piece::Picture {
                    title,
                    values,
                    about,
                } => {
                    let line = format!("{title}: {}", plain(texts, map, about));
                    wrap(&mut txt, &line, "- ", "  ");
                    html += &format!(
                        "<dl><dt>{}</dt><dd>{}</dd><dd>{}</dd></dl>\n",
                        escape(title),
                        pictures::drawing(values),
                        rich(about)
                    );
                }
                Piece::Heading(h) => {
                    txt += &format!("\n{h}:\n");
                    html += &format!("<h4>{}</h4>\n", escape(h));
                }
                Piece::Setting { name, range, about } => {
                    let line = match range.is_empty() {
                        true => name.clone(),
                        false => format!("{name} ({range})"),
                    };
                    wrap(&mut txt, &line, "  ", "    ");
                    wrap(&mut txt, &plain(texts, map, about), "      ", "      ");
                    html += &format!("<dl><dt>{}</dt>", escape(name));
                    if !range.is_empty() {
                        html += &format!("<dd class=\"range\">{}</dd>", escape(range));
                    }
                    html += &format!("<dd>{}</dd></dl>\n", rich(about));
                }
                Piece::Command { at, about } => {
                    let c = &registry().list[*at];
                    row(&mut txt, &mut html, &c.name.text(), &keys(map, *at), about);
                }
                Piece::Control { control, at } => {
                    let of = |i: usize| registry().list[i].about.to_string();
                    let mut about = match (control.about(), at) {
                        ("", Some(i)) => of(*i),
                        (text, _) => say(text).to_string(),
                    };
                    if let Some(right) = control.right() {
                        about += &format!(". {right}");
                    }
                    let key = at.map(|i| keys(map, i)).unwrap_or_default();
                    let name = match control.named() {
                        true => say(control.label).to_string(),
                        false => texts.word("each"),
                    };
                    row(&mut txt, &mut html, &name, &key, &about);
                }
                Piece::Link(id) => {
                    let name = texts.title(id);
                    wrap(&mut txt, &name, "- ", "  ");
                    html += &format!(
                        "<ul><li><a href=\"#{id}\">{}</a></li></ul>\n",
                        escape(&name)
                    );
                }
            }
        }
        html += "</section>\n";
    }
    if !area.is_empty() {
        toc += "</ul>\n";
    }
    (txt, page(&title, &(toc + &html)))
}
fn row(txt: &mut String, html: &mut String, name: &str, key: &str, about: &str) {
    let line = match key.is_empty() {
        true => name.to_string(),
        false => format!("{name} [{key}]"),
    };
    wrap(txt, &line, "  ", "    ");
    wrap(txt, about, "      ", "      ");
    *html += &format!("<dl><dt>{}", escape(name));
    if !key.is_empty() {
        *html += &format!(" <kbd>{}</kbd>", escape(key));
    }
    *html += &format!("</dt><dd>{}</dd></dl>\n", escape(about));
}
/// Every action with its keys, by page and category.
pub fn reference(texts: &Texts, map: &keymap::Keymap) -> (String, String) {
    let title = texts.word("reference");
    let mut txt = format!("{title}\n{}\n", "=".repeat(title.chars().count()));
    let mut html = String::new();
    let mut open = false;
    for e in book::commands(map, "", None) {
        match e {
            Entry::Group(name) => {
                if open {
                    html += "</table>\n";
                }
                open = true;
                txt += &format!("\n\n{name}\n{}\n", "-".repeat(name.chars().count()));
                html += &format!("<h2>{}</h2>\n<table>\n", escape(&name));
            }
            Entry::Command(i) => {
                let c = &registry().list[i];
                let key = map.keys(i).iter().map(Chord::label);
                let key = key.collect::<Vec<_>>().join(", ");
                let cap = match key.is_empty() {
                    true => String::new(),
                    false => format!("<kbd>{}</kbd>", escape(&key)),
                };
                let shown = if key.is_empty() { "-".into() } else { key };
                txt.push('\n');
                wrap(&mut txt, &format!("{}: {shown}", c.name.text()), "", "    ");
                wrap(&mut txt, &c.about.text(), "    ", "    ");
                html += &format!(
                    "<tr><th>{}</th><td>{cap}</td><td>{}</td></tr>\n",
                    escape(&c.name.text()),
                    escape(&c.about.text())
                );
            }
            _ => {}
        }
    }
    if open {
        html += "</table>\n";
    }
    (txt, page(&title, &html))
}

/// The files, and what is in them.
pub const FILES: [&str; 4] = ["manual.txt", "manual.html", "keys.txt", "keys.html"];
impl Studio {
    pub(in crate::studio) fn help_ask_folder(&mut self) -> Result<()> {
        self.release()?;
        self.desk.help.manual = None;
        let folder = panels::folder("Skia").map(|f| f.join("Manual"));
        let text = folder.map_or(String::new(), |f| f.display().to_string());
        self.enter(
            entry::What::Manual,
            "Write the manual and the key reference to this folder",
            text,
            "Enter writes text and web pages, Esc cancels",
        );
        Ok(())
    }
    /// Write all four files. Those of an earlier time are replaced, and nothing
    /// else in the folder is touched.
    pub(in crate::studio) fn help_write(&mut self, text: &str) -> Result<()> {
        ensure!(!text.is_empty(), "Type a folder first");
        let folder = names::expand(text)?;
        ensure!(folder.is_absolute(), "Type the whole path of the folder");
        fs::create_dir_all(&folder).context("That folder cannot be made")?;
        let texts = &self.desk.help.texts;
        let (a, b) = manual(texts, &self.desk.map);
        let (c, d) = reference(texts, &self.desk.map);
        for (name, text) in FILES.iter().zip([a, b, c, d]) {
            session::swap_file(&folder.join(name), |file| {
                use std::io::Write;
                Ok(file.write_all(text.as_bytes())?)
            })?;
        }
        self.status = said!("Manual and keys written   •   {folder}", folder = folder.display());
        Ok(())
    }
}
