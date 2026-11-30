//! A project's directory, as a `[projects."<dir>"]` entry of the config
//! file names it: say reads an entry for the voice of the agents working
//! there, and listen for the vocabulary of what is dictated there. What
//! an entry holds is each part's to read; which directory it names, and
//! which entry a directory falls under, is here.

use std::path::{Path, PathBuf};

/// What a `\` in double quotes comes to in TOML, where a Windows path
/// written by hand has one: `[projects."C:\Users\me"]`.
pub const ESCAPE: &str =
    r"inside double quotes \ starts an escape, so put the path in single quotes or write it with /";

/// The directory a project key names: `~` or `~/…` under `home`, or an
/// absolute path; or why it names none.
pub fn expand(dir: &str, home: Option<&Path>) -> Result<PathBuf, &'static str> {
    expand_on(cfg!(windows), dir, home)
}

/// As `expand`, as Windows has it when `windows`: `\` separates there as
/// `/` does, and a control character is what `\t` or `\n` in double
/// quotes made of a path.
pub fn expand_on(windows: bool, dir: &str, home: Option<&Path>) -> Result<PathBuf, &'static str> {
    let separates = |c| c == '/' || (windows && c == '\\');
    if windows && dir.contains(char::is_control) {
        return Err(ESCAPE);
    }
    match dir.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(separates) => {
            let home = home.ok_or("no home directory to expand ~ against")?;
            Ok(home.join(rest.trim_start_matches(separates)))
        }
        _ if Path::new(dir).is_absolute() => Ok(PathBuf::from(dir)),
        _ if windows => Err(r"expected a directory starting with a drive, such as C:\, or with ~\"),
        _ => Err("expected a directory starting with / or ~/"),
    }
}

/// `path` canonicalised, or as it is when that fails. Blocks on the file
/// system.
pub fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Of `entries`, each a project's directory and what stands for it, the
/// one whose directory is the longest that `dir` is or is under, compared
/// component by component: its nearest. Both sides canonical already;
/// touches nothing but memory.
pub fn nearest<P: AsRef<Path>, T>(
    entries: impl IntoIterator<Item = (P, T)>,
    dir: &Path,
) -> Option<T> {
    entries
        .into_iter()
        .filter(|(path, _)| dir.starts_with(path.as_ref()))
        .max_by_key(|(path, _)| path.as_ref().components().count())
        .map(|(_, entry)| entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_directory_falls_under_its_nearest_entry() {
        let entries = [("/code", 1), ("/code/app", 2), ("/code/app/tool", 3)];
        let under = |dir: &str| nearest(entries, Path::new(dir));
        assert_eq!(under("/code/app/tool/src"), Some(3));
        assert_eq!(under("/code/app"), Some(2));
        assert_eq!(under("/code/app/docs"), Some(2));
        assert_eq!(under("/code/other"), Some(1));
        assert_eq!(under("/elsewhere"), None);
        assert_eq!(
            under("/code/application"),
            Some(1),
            "by component, not letters"
        );
    }

    #[test]
    fn a_key_names_a_directory_from_root_or_home() {
        let home = Some(Path::new("/Users/me"));
        assert_eq!(
            expand_on(false, "~/code/app", home),
            Ok(PathBuf::from("/Users/me/code/app"))
        );
        assert_eq!(expand_on(false, "~", home), Ok(PathBuf::from("/Users/me")));
        assert!(expand_on(false, "code/app", home).is_err());
        assert!(expand_on(false, "~me/code", home).is_err());
        assert!(expand_on(false, "~/code", None).is_err());
    }
}
