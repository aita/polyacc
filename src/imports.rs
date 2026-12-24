//! `import "file.polypact"`: the declarations of another file, in place of the `import`.
//!
//! The files are read here and their declarations put together before elaboration, which sees one
//! spec. The offsets of an imported file's spans start where the file before it ended (see
//! `SourceFile::at`), so a span tells which file it is in.

use crate::ast::{Decl, Name, Spec};
use crate::diag::{Diagnostic, Diagnostics};
use crate::span::{SourceFile, Span};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// An imported file
pub struct File {
    /// What messages call it
    pub name: String,
    /// What it is, however it was written: a file is imported once
    pub id: String,
    pub src: String,
}

/// Where imported files come from
pub trait Files: Sync {
    /// The file that `path`, written in an `import` of the file named `from`, stands for
    fn read(&self, from: &str, path: &str) -> Result<File, String>;

    /// The `File::id` of the main file, if an import can name it
    fn main_id(&self) -> Option<String> {
        None
    }
}

/// No files: every import is an error
pub struct NoFiles;

impl Files for NoFiles {
    fn read(&self, _: &str, _: &str) -> Result<File, String> {
        Err("imports are not available here".into())
    }
}

/// The files of a directory and those below it. An `import` names a file relative to the file it
/// is in, and cannot leave the directory, neither with `..` nor through a symbolic link: a spec
/// that is not trusted could otherwise show a line of any file in an error message.
pub struct Disk {
    main: PathBuf,
    root: PathBuf,
}

impl Disk {
    /// For the main file `main`: its directory, or `root`
    pub fn new(main: &str, root: Option<&str>) -> Disk {
        let main = PathBuf::from(main);
        let dir = main.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Disk { root: root.map_or(dir.to_path_buf(), PathBuf::from), main }
    }
}

/// `a/./b/../c` as `a/c`
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if matches!(out.components().next_back(), Some(Component::Normal(_))) => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

impl Files for Disk {
    fn read(&self, from: &str, path: &str) -> Result<File, String> {
        if Path::new(path).has_root() || Path::new(path).is_absolute() {
            return Err("the path must be relative to the file it is written in".into());
        }
        let at = normalize(&Path::new(from).parent().unwrap_or(Path::new("")).join(path));
        let outside = || Err(format!("it is outside of `{}` (`--import-root <dir>` allows files from another directory)", self.root.display()));
        let root = std::fs::canonicalize(&self.root).map_err(|e| format!("cannot read {}: {}", self.root.display(), e))?;
        // Before looking at the file: whether one exists elsewhere is not to be told either
        let dir = std::path::absolute(&at).map(|p| normalize(&p)).map_err(|e| e.to_string())?;
        let lexical = std::path::absolute(&self.root).map(|p| normalize(&p)).map_err(|e| e.to_string())?;
        if !dir.starts_with(&lexical) && !dir.starts_with(&root) {
            return outside();
        }
        let real = std::fs::canonicalize(&at).map_err(|e| format!("cannot read {}: {}", at.display(), e))?;
        if !real.starts_with(&root) {
            return outside();
        }
        // Not a pipe or a device, which may never end
        if !real.is_file() {
            return Err(format!("{} is not a file", at.display()));
        }
        let src = std::fs::read_to_string(&real).map_err(|e| format!("cannot read {}: {}", at.display(), e))?;
        Ok(File { name: at.display().to_string(), id: real.display().to_string(), src })
    }

    fn main_id(&self) -> Option<String> {
        std::fs::canonicalize(&self.main).ok().map(|p| p.display().to_string())
    }
}

/// More files than this in a spec are an error
const MAX_FILES: usize = 1000;

struct Loader<'a> {
    files: &'a dyn Files,
    diags: &'a mut Diagnostics,
    parts: Vec<SourceFile>,
    seen: HashSet<String>,
    order: Vec<Span>,
    /// The offset of the next file
    base: usize,
}

/// Parses the main file and those it imports, into one spec (None after a syntax error in the
/// main file's head).
pub fn load(name: &str, src: &str, files: &dyn Files, diags: &mut Diagnostics) -> (SourceFile, Option<Spec>) {
    let toks = crate::lexer::lex(src, diags);
    let spec = crate::parser::parse(toks, diags);
    let mut main = SourceFile::new(name, src);
    let Some(mut spec) = spec else { return (main, None) };
    if spec.decls.iter().any(|d| matches!(d, Decl::Import(_))) {
        let mut l = Loader { files, diags, parts: vec![], seen: files.main_id().into_iter().collect(), order: vec![], base: src.len() + 1 };
        let mut decls = Vec::new();
        l.add(name, Span::new(0, src.len() + 1), std::mem::take(&mut spec.decls), &mut decls);
        spec.decls = decls;
        spec.order = l.order;
        main.add_parts(l.parts);
    }
    (main, Some(spec))
}

impl Loader<'_> {
    /// Adds the declarations of one file, which has the offsets `at`, to `out`.
    fn add(&mut self, name: &str, at: Span, decls: Vec<Decl>, out: &mut Vec<Decl>) {
        let mut from = at.lo;
        for d in decls {
            match d {
                Decl::Import(path) => {
                    self.order.push(Span { lo: from, hi: path.span.lo });
                    from = path.span.lo;
                    self.import(name, &path, out);
                }
                d => out.push(d),
            }
        }
        self.order.push(Span { lo: from, hi: at.hi });
    }

    fn import(&mut self, from: &str, path: &Name, out: &mut Vec<Decl>) {
        let f = match self.files.read(from, &path.node) {
            Ok(f) => f,
            Err(e) => {
                self.diags.push(Diagnostic::error(path.span, format!("cannot import {:?}: {}", path.node, e)));
                return;
            }
        };
        // Once; so files may import each other
        if !self.seen.insert(f.id) {
            return;
        }
        if self.parts.len() == MAX_FILES || self.base + f.src.len() > u32::MAX as usize / 2 {
            self.diags.error(path.span, "too many files are imported, or too large ones");
            return;
        }
        let base = self.base;
        let at = Span::new(base, base + f.src.len() + 1);
        self.base = at.hi as usize;
        let mut own = Diagnostics::new();
        let mut toks = crate::lexer::lex(&f.src, &mut own);
        for t in &mut toks {
            t.span = t.span.shift(base);
        }
        for mut d in own.items {
            d.span = d.span.shift(base);
            self.diags.push(d);
        }
        let mut file = SourceFile::new(f.name.as_str(), f.src);
        file.set_base(base);
        self.parts.push(file);
        if let Some(spec) = crate::parser::parse_part(toks, self.diags) {
            // What makes the file a grammar of its own is not imported
            let decls = spec.decls.into_iter().filter(|d| !matches!(d, Decl::Glr(_) | Decl::Expect(..) | Decl::Repair(_) | Decl::Start(_) | Decl::Test(_))).collect();
            self.add(&f.name, at, decls, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized() {
        for (p, q) in [("a/./b/../c", "a/c"), ("../a", "../a"), ("a/../../b", "../b"), ("/a/../b", "/b")] {
            assert_eq!(normalize(Path::new(p)), Path::new(q));
        }
    }

    /// Only files of the root directory, however they are named
    #[cfg(unix)]
    #[test]
    fn stays_in_the_directory() {
        let dir = crate::files::temp_dir("polypact-import-test").unwrap();
        let root = dir.join("root");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(dir.join("secret"), "secret").unwrap();
        std::fs::write(root.join("a"), "a").unwrap();
        std::fs::write(root.join("sub/b"), "b").unwrap();
        std::os::unix::fs::symlink(dir.join("secret"), root.join("link")).unwrap();
        std::os::unix::fs::symlink("a", root.join("inner")).unwrap();
        let main = root.join("main").display().to_string();
        let disk = Disk::new(&main, None);
        let sub = root.join("sub/b").display().to_string();
        let read = |from: &str, p: &str| disk.read(from, p).map(|f| (f.name, f.src));
        let name = |p: &str| root.join(p).display().to_string();
        assert_eq!(read(&main, "a"), Ok((name("a"), "a".into())));
        assert_eq!(read(&main, "sub/b"), Ok((name("sub/b"), "b".into())));
        assert_eq!(read(&sub, "../a"), Ok((name("a"), "a".into())));
        assert_eq!(disk.read(&main, "inner").unwrap().id, disk.read(&sub, "../a").unwrap().id);
        for p in ["../secret", "link", "sub/../../secret", "../nothing"] {
            assert!(read(&main, p).unwrap_err().contains("outside of"), "{}", p);
        }
        assert!(read(&main, &dir.join("secret").display().to_string()).unwrap_err().contains("relative"));
        assert!(read(&main, "sub").unwrap_err().contains("not a file"));
        assert!(read(&main, "none").unwrap_err().contains("cannot read"));
        let wide = Disk::new(&main, Some(&dir.display().to_string()));
        assert_eq!(wide.read(&main, "../secret").unwrap().src, "secret");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
