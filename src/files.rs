//! Writing output files and making temporary directories, safely where others can write too.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A name that others cannot easily guess and that this process does not use twice. It need not be
/// a secret: what is made under it is made exclusively, so a name taken is only tried again.
fn unique() -> String {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    format!("{:x}-{:x}-{:x}", std::process::id(), t & 0xFFFF_FFFF_FFFF, COUNT.fetch_add(1, Ordering::Relaxed))
}

/// Write a file that polypact names (its output in a directory): a new file in the same directory
/// is renamed over the target. A symbolic link there is replaced, not followed, and a reader sees
/// either the old contents or the new ones.
pub fn write(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let old = fs::symlink_metadata(path).ok();
    if old.as_ref().is_some_and(|m| !m.is_file() && !m.file_type().is_symlink()) {
        return Err(io::Error::other("it exists and is not a file"));
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let (tmp, mut f) = loop {
        let tmp = dir.join(format!(".polypact-{}.tmp", unique()));
        // Fails if anything has that name, a dangling link included
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => break (tmp, f),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let r = (|| {
        f.write_all(contents.as_ref())?;
        if let Some(m) = old.filter(|m| m.is_file()) {
            f.set_permissions(m.permissions())?;
        }
        drop(f);
        fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// Write a file that the user names (`polypact fmt spec.polypact`, `polypact ir -o file`): a symbolic
/// link stays, and the file it leads to is replaced as by `write`. What is not a plain file
/// (`/dev/stdout`, a pipe) is written to.
pub fn write_named(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => write(&fs::canonicalize(path)?, contents),
        Ok(_) => fs::write(path, contents),
        Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(path).is_err() => write(path, contents),
        Err(e) => Err(e),
    }
}

/// Make a new directory `<prefix>-<unique>` for temporary files, which only this user can enter.
pub fn temp_dir(prefix: &str) -> io::Result<PathBuf> {
    let mut b = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    loop {
        let dir = std::env::temp_dir().join(format!("{}-{}", prefix, unique()));
        match b.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn links_and_modes() {
        let dir = temp_dir("polypact-files-test").unwrap();
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        let (victim, link) = (dir.join("victim"), dir.join("link"));
        fs::write(&victim, "old").unwrap();
        fs::set_permissions(&victim, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&victim, &link).unwrap();
        // Output replaces the link
        write(&link, "new").unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "old");
        assert_eq!(fs::read_to_string(&link).unwrap(), "new");
        assert!(fs::symlink_metadata(&link).unwrap().is_file());
        // A file the user names is changed where the link leads, and keeps its mode
        fs::remove_file(&link).unwrap();
        symlink(&victim, &link).unwrap();
        write_named(&link, "new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "new");
        assert_eq!(fs::metadata(&victim).unwrap().permissions().mode() & 0o777, 0o640);
        // A dangling link is not a way to create a file elsewhere
        fs::remove_file(&victim).unwrap();
        assert!(write_named(&link, "x").is_err());
        assert!(write(&dir, "x").is_err());
        write_named(Path::new("/dev/null"), "x").unwrap();
        // No temporary file is left behind
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
