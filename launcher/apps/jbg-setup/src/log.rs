//! A short log in `logs\setup.log`, without personal data or local paths.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// Replaces folders of this PC and the user's name.
pub fn redact(text: &str, places: &[(&Path, &str)]) -> String {
    let mut known: Vec<(String, String)> = places
        .iter()
        .map(|(path, name)| (path.to_string_lossy().into_owned(), format!("<{name}>")))
        .collect();
    for (var, name) in [
        ("LOCALAPPDATA", "<local>"),
        ("APPDATA", "<roaming>"),
        ("TEMP", "<temp>"),
        ("USERPROFILE", "<user>"),
        ("HOME", "<user>"),
        ("USERNAME", "<user>"),
        ("COMPUTERNAME", "<pc>"),
    ] {
        if let Ok(value) = std::env::var(var) {
            known.push((value, name.into()));
        }
    }
    known.retain(|(value, _)| value.chars().count() > 2);
    known.sort_by_key(|(value, _)| std::cmp::Reverse(value.len()));
    let mut out = text.to_owned();
    for (value, name) in known {
        for form in [value.replace('\\', "\\\\"), value.replace('\\', "/"), value] {
            out = replace(&out, &form, &name);
        }
    }
    hide_paths(&out)
}

/// Without regard to case, as Windows paths are.
fn replace(text: &str, what: &str, with: &str) -> String {
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let want: Vec<char> = what.chars().collect();
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars.len() - i >= want.len() && want.iter().zip(&chars[i..]).all(|(a, b)| same(*a, *b))
        {
            out.push_str(with);
            i += want.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Any path with a drive letter that is still there. It ends at a quote, a
/// bracket or the end of the line, because names can hold spaces.
fn hide_paths(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let starts = chars[i].is_ascii_alphabetic()
            && chars.get(i + 1) == Some(&':')
            && matches!(chars.get(i + 2), Some('\\' | '/'))
            && (i == 0 || !chars[i - 1].is_alphanumeric());
        if starts {
            out.push_str("<path>");
            while i < chars.len() && !matches!(chars[i], '"' | '\'' | '\n' | ')' | '<' | '>' | '|')
            {
                i += 1;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

pub struct Log {
    root: PathBuf,
    places: Vec<(PathBuf, &'static str)>,
}

impl Log {
    pub fn new(root: &Path, places: Vec<(PathBuf, &'static str)>) -> Self {
        Self {
            root: root.to_owned(),
            places,
        }
    }
    /// Does nothing if the log cannot be written; setup goes on without it.
    pub fn line(&self, text: &str) {
        let mut places: Vec<(&Path, &str)> = self.places.iter().map(|(p, n)| (&**p, *n)).collect();
        places.push((&self.root, "install"));
        let text = redact(text, &places);
        let Ok(path) = larp_launcher::inside(&self.root, Path::new("logs/setup.log")) else {
            return;
        };
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(path.parent().unwrap())?;
            if fs::metadata(&path).is_ok_and(|m| m.len() > 256 << 10) {
                fs::remove_file(&path)?;
            }
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            writeln!(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)?,
                "{time} {}",
                text.replace(['\r', '\n'], " ")
            )
        };
        let _ = write();
    }
}
