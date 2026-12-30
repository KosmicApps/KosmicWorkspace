//! Names for downloaded files.

use std::path::{Path, PathBuf};

/// Longest name, in bytes. File systems allow 255, and Chromium adds an ending while the
/// file is incomplete.
const LONGEST: usize = 200;

/// A plain file name from whatever a website suggested. Never a path, hidden or empty.
pub fn safe_name(suggested: &str) -> String {
    let last = suggested.rsplit(['/', '\\']).next().unwrap_or_default();
    // Invisible characters that reverse text can make a program look like a document.
    let odd = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
    let clean: String = last.chars().filter(|c| !odd(*c)).map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    let clean = clean.trim().trim_start_matches('.').trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        return "download".into();
    }
    let (stem, ending) = split(clean);
    let mut end = LONGEST.saturating_sub(ending.len()).min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ending}", &stem[..end])
}

/// Where to save `name` in `folder` without replacing anything: "a.pdf", "a (1).pdf"…
pub fn free_path(folder: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let (stem, ending) = split(name);
    let mut path = folder.join(name);
    let mut n = 0;
    while taken(&path) {
        n += 1;
        path = folder.join(format!("{stem} ({n}){ending}"));
    }
    path
}

/// The name and its ending, dot included. "a.tar.gz" ends in ".tar.gz".
fn split(name: &str) -> (&str, &str) {
    let short = |i: usize| i > 0 && name.len() - i <= 16;
    let Some(dot) = name.rfind('.').filter(|i| short(*i)) else { return (name, "") };
    let dot = if name[..dot].ends_with(".tar") && dot > 4 { dot - 4 } else { dot };
    name.split_at(dot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_only_names() {
        for (given, want) in [
            ("report.pdf", "report.pdf"),
            ("../../.bashrc", "bashrc"),
            ("/etc/passwd", "passwd"),
            ("C:\\x\\y.txt", "y.txt"),
            (".hidden", "hidden"),
            ("..", "download"),
            ("", "download"),
            ("a\nb\u{202e}fdp.sh", "abfdp.sh"),
            ("what?.txt ", "what_.txt"),
        ] {
            assert_eq!(safe_name(given), want, "{given:?}");
        }
        let long = safe_name(&format!("{}.pdf", "é".repeat(300)));
        assert!(long.len() <= LONGEST && long.ends_with("é.pdf"));
    }

    #[test]
    fn nothing_is_replaced() {
        let there = ["/d/a.pdf", "/d/a (1).pdf", "/d/b.tar.gz", "/d/c"];
        let free = |name| free_path(Path::new("/d"), name, |p| there.iter().any(|t| Path::new(t) == p));
        assert_eq!(free("a.pdf"), Path::new("/d/a (2).pdf"));
        assert_eq!(free("b.tar.gz"), Path::new("/d/b (1).tar.gz"));
        assert_eq!(free("c"), Path::new("/d/c (1)"));
        assert_eq!(free("new.txt"), Path::new("/d/new.txt"));
    }
}
