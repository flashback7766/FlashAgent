//! Tool-call paths: `~` is expanded here because a tool call has no shell.
//! Both the tools and the permission layer resolve paths through this module,
//! so a path cannot be checked in one place and opened in another. `~user` is
//! left as a literal name.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn next_tmp_path(parent: &Path, name: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id()))
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

fn is_separator(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// `~user/...` and a bare `~` without a home are returned unchanged.
pub fn expand_home(raw: &str) -> Cow<'_, str> {
    match home() {
        Some(home) => expand_home_in(raw, &home),
        None => Cow::Borrowed(raw),
    }
}

fn expand_home_in<'a>(raw: &'a str, home: &Path) -> Cow<'a, str> {
    let Some(rest) = raw.strip_prefix('~') else { return Cow::Borrowed(raw) };
    let home = home.to_string_lossy();
    let home = home.trim_end_matches(is_separator);
    match rest.chars().next() {
        None => Cow::Owned(home.to_string()),
        Some(c) if is_separator(c) => Cow::Owned(format!("{home}{rest}")),
        Some(_) => Cow::Borrowed(raw),
    }
}

pub fn resolve_path(root: &Path, raw: &str) -> PathBuf {
    let raw = expand_home(raw);
    let path = Path::new(raw.as_ref());
    if path.is_absolute() { path.to_path_buf() } else { root.join(path) }
}

/// Returns true when `exe` looks like a `cargo test` harness binary rather than
/// a normal installed or `cargo run` executable.
///
/// Older Cargo layouts put test binaries under `.../deps/<crate>-<16hex>`, while
/// newer `build-dir` layouts place them under `.../build/<crate>/<16hex>/out/<crate>-<16hex>`.
fn is_test_binary_path(exe: &Path) -> bool {
    let s = exe.to_string_lossy();
    if s.contains("/deps/") || s.contains("\\deps\\") {
        return true;
    }
    let in_build_out = (s.contains("/build/") && s.contains("/out/"))
        || (s.contains("\\build\\") && s.contains("\\out\\"));
    let stem = exe.file_stem().and_then(|n| n.to_str()).unwrap_or("");
    let has_cargo_hash_suffix = stem
        .rsplit_once('-')
        .is_some_and(|(prefix, suffix)| {
            !prefix.is_empty()
                && suffix.len() == 16
                && suffix.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        });
    has_cargo_hash_suffix && (in_build_out || s.contains("/target/") || s.contains("\\target\\"))
}

/// True when the current process is a unit/integration test runner and must
/// never read or overwrite the user's real `~/.flashagent/*` files.
pub fn is_test_runner() -> bool {
    if cfg!(test) || std::env::var_os("CARGO_TARGET_TMPDIR").is_some() {
        return true;
    }
    std::env::current_exe().is_ok_and(|exe| is_test_binary_path(&exe))
}

/// Writes a file with its mode set at creation, never widened afterwards: the
/// config and sessions hold API keys, and a file that is briefly world-readable
/// has already leaked to every other account on the machine.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    #[cfg(unix)]
    let mut options = {
        use std::os::unix::fs::OpenOptionsExt;
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true).mode(0o600).custom_flags(libc::O_NOFOLLOW);
        o
    };
    #[cfg(not(unix))]
    let mut options = std::fs::OpenOptions::new();
    let mut f = options.write(true).create(true).truncate(true).open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // `mode(0o600)` only applies on creation; tighten existing files too.
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(bytes)?;
    f.sync_all()
}

/// Writes through a temporary beside the final path and renames it into
/// place, so a crash or a full disk leaves the previous file instead of half
/// of the new one. An existing file keeps its mode.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = next_tmp_path(parent, name);
    write_atomic_via(path, parent, &tmp, bytes, false, None)
}

/// Like [`write_atomic`], using an explicit temporary path and optional file mode
/// (Unix permission bits or non-Unix readonly flag).
pub(crate) fn write_atomic_to(path: &Path, tmp: &Path, bytes: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    write_atomic_via(path, parent, tmp, bytes, false, mode)
}

/// Like [`write_atomic`], with an explicit file mode set on the temporary file
/// before renaming it into place.
pub(crate) fn write_atomic_mode(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = next_tmp_path(parent, name);
    write_atomic_via(path, parent, &tmp, bytes, false, Some(mode))
}

fn write_atomic_via(
    path: &Path,
    parent: &Path,
    tmp: &Path,
    bytes: &[u8],
    private: bool,
    explicit_mode: Option<u32>,
) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if private || explicit_mode.is_some() {
            options.mode(0o600);
        }
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let wrote = options
        .open(tmp)
        .and_then(|mut f| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(m) = explicit_mode {
                    f.set_permissions(std::fs::Permissions::from_mode(m & 0o7777))?;
                } else if private {
                    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
                }
            }
            #[cfg(not(unix))]
            if let Some(m) = explicit_mode {
                let mut perms = f.metadata()?.permissions();
                perms.set_readonly(m != 0);
                f.set_permissions(perms)?;
            }
            f.write_all(bytes)?;
            f.sync_all()
        })
        .and_then(|()| {
            if !private && explicit_mode.is_none() {
                // A rename makes a new file; without this an executable bit or a
                // deliberately private note would be lost on every save.
                if let Ok(meta) = std::fs::metadata(path) {
                    let _ = std::fs::set_permissions(tmp, meta.permissions());
                }
            }
            std::fs::rename(tmp, path)
        });
    if let Err(e) = wrote {
        let _ = std::fs::remove_file(tmp);
        return Err(e);
    }
    sync_dir(parent);
    Ok(())
}

#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) {
    if let Ok(f) = std::fs::File::open(dir) {
        let _ = f.sync_all();
    }
}

#[cfg(not(unix))]
pub(crate) fn sync_dir(_dir: &Path) {}

/// The same rename-into-place as [`write_atomic`], with the file private at
/// creation (0600 on Unix). Memory lives under the home directory and may
/// hold what the user told the model about themselves; it is not for every
/// account on the machine to read.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = next_tmp_path(parent, name);
    write_atomic_via(path, parent, &tmp, bytes, true, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leading_tilde_becomes_the_home_folder() {
        let home = Path::new("/home/ada");
        assert_eq!(expand_home_in("~", home), "/home/ada");
        assert_eq!(expand_home_in("~/notes.txt", home), "/home/ada/notes.txt");
        assert_eq!(expand_home_in("~/FlashAgent/src/main.rs", home), "/home/ada/FlashAgent/src/main.rs");
    }

    #[test]
    fn a_trailing_separator_on_the_home_folder_is_not_doubled() {
        assert_eq!(expand_home_in("~/notes.txt", Path::new("/home/ada/")), "/home/ada/notes.txt");
    }

    #[test]
    fn everything_else_is_left_exactly_as_written() {
        let home = Path::new("/home/ada");
        for raw in ["notes.txt", "/etc/hosts", "./~", "~other/notes.txt", "~snapshot.txt", ""] {
            assert_eq!(expand_home_in(raw, home), raw, "{raw} was rewritten");
        }
    }

    #[test]
    fn a_resolved_path_is_relative_to_the_project_unless_it_says_otherwise() {
        let root = Path::new("/work/project");
        assert_eq!(resolve_path(root, "src/main.rs"), Path::new("/work/project/src/main.rs"));
        // Windows only calls a path absolute once it names a drive.
        let absolute = if cfg!(windows) { r"C:\Windows\hosts" } else { "/etc/hosts" };
        assert_eq!(resolve_path(root, absolute), Path::new(absolute));
        if let Some(home) = home() {
            assert_eq!(resolve_path(root, "~/notes.txt"), home.join("notes.txt"));
        }
    }

    #[test]
    fn an_atomic_write_keeps_the_previous_file_when_it_cannot_finish() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("MEMORY.md");
        std::fs::write(&path, "the text that was already there").unwrap();
        // A directory where the temporary file would go makes the write fail,
        // as a full disk or a read-only folder would.
        let blocker = dir.path().join(".MEMORY.md.blocker.tmp");
        std::fs::create_dir(&blocker).unwrap();

        assert!(write_atomic_via(&path, dir.path(), &blocker, b"the new text", false, None).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "the text that was already there");
    }

    #[cfg(unix)]
    #[test]
    fn an_atomic_write_keeps_the_mode_of_the_file_it_replaces() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.sh");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();

        write_atomic(&path, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o755);
    }

    #[test]
    fn a_private_write_is_readable_only_by_its_owner() {
        let dir = std::env::temp_dir().join(format!("fa-write-private-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        write_private(&path, b"{\"api_key\":\"secret\"}").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"api_key\":\"secret\"}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "the file was readable by others");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_binary_path_detects_both_deps_and_build_out_layouts() {
        assert!(is_test_binary_path(Path::new(
            "/home/user/repo/target/debug/deps/flashagent_tui-eefb6e9c898ec360"
        )));
        assert!(is_test_binary_path(Path::new(
            "/home/user/repo/target/debug/build/flashagent-tui/eefb6e9c898ec360/out/flashagent_tui-eefb6e9c898ec360"
        )));
        assert!(is_test_binary_path(Path::new(
            r"C:\repo\target\debug\build\flashagent-tui\eefb6e9c898ec360\out\flashagent_tui-eefb6e9c898ec360.exe"
        )));
        assert!(!is_test_binary_path(Path::new("/home/user/.local/bin/flashagent")));
        assert!(!is_test_binary_path(Path::new("/home/user/repo/target/release/flashagent")));
        assert!(!is_test_binary_path(Path::new("/home/user/repo/target/debug/flashagent")));
    }
}
