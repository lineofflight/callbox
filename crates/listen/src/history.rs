//! The last few dictations, so words that could not be typed are not lost
//! and one can be copied again. Each is kept as its time and its text, in
//! a file only you can read, until newer ones push it out; `history =
//! false` keeps none.

use anyhow::{Context, Result};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many dictations are kept.
pub const KEPT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub text: String,
}

/// The dictations kept in `path`, newest first.
pub fn load(path: &Path) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = text
        .lines()
        .filter_map(|line| {
            let (at, text) = line.split_once('\t')?;
            Some(Entry {
                at: at.parse().ok()?,
                text: text.to_string(),
            })
        })
        .collect();
    entries.reverse();
    entries
}

/// Keep `text` as the newest dictation, dropping the oldest beyond `KEPT`.
pub fn add(path: &Path, text: &str) -> Result<()> {
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // One line each: a dictation never types a newline, and a tab would
    // end the time.
    let text: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
        .collect();
    let mut entries = load(path);
    entries.insert(0, Entry { at, text });
    entries.truncate(KEPT);
    let lines: String = entries
        .iter()
        .rev()
        .map(|e| format!("{}\t{}\n", e.at, e.text))
        .collect();
    write_private(path, &lines)
}

/// Forget every dictation.
pub fn clear(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Write `text` to `path` readable by you alone, replacing it whole.
fn write_private(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().context("the history file has no directory")?;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    let part = path.with_extension("part");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&part)?, text.as_bytes())?;
    std::fs::rename(&part, path)?;
    Ok(())
}

/// How long ago `at` was, briefly: "just now", "4 min ago", "2 h ago",
/// "3 days ago".
pub fn ago(at: u64, now: u64) -> String {
    let secs = now.saturating_sub(at);
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86400 => format!("{} h ago", secs / 3600),
        _ => match secs / 86400 {
            1 => "1 day ago".into(),
            days => format!("{days} days ago"),
        },
    }
}

/// Put `text` on the clipboard.
pub fn copy(text: &str) -> Result<()> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    #[cfg(target_os = "macos")]
    let (candidates, input): (&[(&str, &[&str])], Vec<u8>) =
        (&[("pbcopy", &[])], text.as_bytes().to_vec());
    #[cfg(target_os = "linux")]
    let (candidates, input): (&[(&str, &[&str])], Vec<u8>) = (
        &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"])],
        text.as_bytes().to_vec(),
    );
    // clip reads UTF-16 when the text starts with its byte order mark.
    #[cfg(windows)]
    let (candidates, input): (&[(&str, &[&str])], Vec<u8>) = (
        &[("clip", &[])],
        [0xFF, 0xFE]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect(),
    );
    for (program, args) in candidates {
        let Ok(mut child) = Command::new(program)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        child.stdin.take().unwrap().write_all(&input)?;
        if child.wait()?.success() {
            return Ok(());
        }
    }
    anyhow::bail!("no clipboard command worked")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_comes_first_and_only_the_last_few_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.txt");
        for i in 0..KEPT + 3 {
            add(&path, &format!("dictation {i}")).unwrap();
        }
        let entries = load(&path);
        assert_eq!(entries.len(), KEPT);
        assert_eq!(entries[0].text, format!("dictation {}", KEPT + 2));
        assert_eq!(entries[KEPT - 1].text, "dictation 3");
    }

    #[test]
    fn a_tab_or_newline_cannot_break_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.txt");
        add(&path, "one\ttwo\nthree").unwrap();
        assert_eq!(load(&path)[0].text, "one two three");
    }

    #[cfg(unix)]
    #[test]
    fn only_you_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("history.txt");
        add(&path, "secret").unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }

    #[test]
    fn clearing_forgets_everything_and_is_fine_twice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.txt");
        add(&path, "gone").unwrap();
        clear(&path).unwrap();
        clear(&path).unwrap();
        assert!(load(&path).is_empty());
    }

    #[test]
    fn ages_read_briefly() {
        assert_eq!(ago(100, 130), "just now");
        assert_eq!(ago(0, 4 * 60), "4 min ago");
        assert_eq!(ago(0, 2 * 3600), "2 h ago");
        assert_eq!(ago(0, 86400), "1 day ago");
        assert_eq!(ago(0, 3 * 86400), "3 days ago");
    }
}
