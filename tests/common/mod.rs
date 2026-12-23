//! Helpers shared by the integration tests.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

/// The version of Python and Cython, or None if Cython, setuptools or a C compiler is missing
fn toolchain() -> Option<&'static str> {
    static FOUND: OnceLock<Option<String>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let r = Command::new("python3").args(["-c", "import Cython, Cython.Build.Cythonize, setuptools, sys; print(sys.version, Cython.__version__)"]).output();
            match r {
                Ok(o) if o.status.success() && Command::new("cc").arg("--version").output().is_ok_and(|o| o.status.success()) => {
                    Some(String::from_utf8_lossy(&o.stdout).to_string())
                }
                _ => {
                    eprintln!("Cython, setuptools or cc not found; skipping the runs with the compiled extension");
                    None
                }
            }
        })
        .as_deref()
}

/// The extension module of a spec (`polyacc build --cython`), built with Cython: the path of the built
/// file, or None if a tool is missing. A build takes seconds (half a minute for the C and C++ grammars), so it
/// is kept in the target directory and shared by the tests, for as long as the generated source and the
/// tools are the same.
pub fn extension(spec: &Path) -> Option<PathBuf> {
    static BUILT: OnceLock<Mutex<HashMap<PathBuf, Arc<OnceLock<PathBuf>>>>> = OnceLock::new();
    let tools = toolchain()?;
    let src = std::fs::read_to_string(spec).unwrap();
    let pyx = polyacc::compile_python_cython(&spec.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let mut h = DefaultHasher::new();
    (tools, &pyx.contents).hash(&mut h);
    let module = pyx.path.trim_end_matches(".pyx").to_string();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-{:016x}", module, h.finish()));
    let cell = BUILT.get_or_init(Default::default).lock().unwrap().entry(dir.clone()).or_default().clone();
    let find = |dir: &Path| {
        std::fs::read_dir(dir).ok()?.map(|e| e.unwrap().path()).find(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.starts_with(&format!("{}.", module)) && (name.ends_with(".so") || name.ends_with(".pyd"))
        })
    };
    let built = cell.get_or_init(|| {
        if let Some(so) = find(&dir) {
            return so;
        }
        // Drop the builds of older versions
        for e in std::fs::read_dir(env!("CARGO_TARGET_TMPDIR")).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if name.strip_prefix(&format!("{}-", module)).is_some_and(|x| x.len() == 16) {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
        // Built elsewhere and moved into place: another test program may be building the same
        let tmp = dir.with_extension(std::process::id().to_string());
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join(&pyx.path), &pyx.contents).unwrap();
        let r = Command::new("python3").args(["-m", "Cython.Build.Cythonize", "-i", "-3", "-q", &pyx.path]).env("CFLAGS", "-O1").current_dir(&tmp).output().unwrap();
        assert!(r.status.success(), "cythonize {}:\n{}{}", pyx.path, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        let _ = std::fs::rename(&tmp, &dir);
        let _ = std::fs::remove_dir_all(&tmp);
        find(&dir).expect("cythonize wrote no extension module")
    });
    Some(built.clone())
}

/// Put the extension of `spec` beside the module in `dir`, check that the module uses it, and compare
/// the API of its classes with that of the dataclasses (tests/python/test_typed.py). False if it cannot be built.
pub fn install_extension(spec: &Path, module: &str, dir: &Path) -> bool {
    let Some(so) = extension(spec) else { return false };
    std::fs::copy(&so, dir.join(so.file_name().unwrap())).unwrap();
    let check = format!("import {} as m; assert m._SPEEDUPS is not None, 'the extension is not loaded'", module);
    let r = Command::new("python3").args(["-W", "error", "-c", &check]).current_dir(dir).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/test_typed.py");
    let r = Command::new("python3").arg(api).arg(module).env("PYTHONPATH", dir).current_dir(dir).output().unwrap();
    assert!(r.status.success(), "the compiled classes of {} differ from the dataclasses:\n{}{}", module, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    true
}
