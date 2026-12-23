//! Helpers shared by the integration tests.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// The extension module `_polyacc_speedups` built with Cython (`polyacc build --cython`), once per test
/// run: the path of the built file, or None if Cython, setuptools or a C compiler is missing.
pub fn speedups() -> Option<PathBuf> {
    static BUILT: OnceLock<Option<PathBuf>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let ok = Command::new("python3").args(["-c", "import Cython.Build.Cythonize, setuptools"]).output().is_ok_and(|o| o.status.success());
            if !ok || !Command::new("cc").arg("--version").output().is_ok_and(|o| o.status.success()) {
                eprintln!("Cython, setuptools or cc not found; skipping the runs with speedups");
                return None;
            }
            let dir = std::env::temp_dir().join(format!("polyacc-speedups-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let pyx = polyacc::backend::python::generate_speedups();
            std::fs::write(dir.join(&pyx.path), &pyx.contents).unwrap();
            let r = Command::new("python3").args(["-m", "Cython.Build.Cythonize", "-i", "-3", "-q", &pyx.path]).current_dir(&dir).output().unwrap();
            assert!(r.status.success(), "cythonize {}:\n{}{}", pyx.path, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
            let built = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).find(|p| {
                let name = p.file_name().unwrap().to_string_lossy();
                name.starts_with("_polyacc_speedups.") && (name.ends_with(".so") || name.ends_with(".pyd"))
            });
            Some(built.expect("cythonize wrote no extension module"))
        })
        .clone()
}
