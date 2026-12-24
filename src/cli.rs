//! The command line, as a library: `main_with(backends)` runs the polypact CLI with the backends
//! added as targets (`polypact build -t <name>`, `polypact conformance --target <name>`), so a
//! third-party backend ships as its own binary with every polypact command.
//!
//! ```no_run
//! # struct MyBackend;
//! # impl polypact::plugin::Backend for MyBackend {
//! #     fn name(&self) -> &str { "mine" }
//! #     fn generate(&self, _: &polypact::ir::Ir, _: &polypact::plugin::Options) -> Result<polypact::plugin::Generated, Vec<polypact::plugin::Problem>> { unimplemented!() }
//! # }
//! fn main() -> std::process::ExitCode {
//!     polypact::cli::main_with(vec![Box::new(MyBackend)])
//! }
//! ```

// The code is in `src/main.rs`, which was the binary before the CLI moved into the library; it
// keeps that file name so that changes made to it on other branches still apply.
#[path = "main.rs"]
mod commands;

pub use commands::{main_with, run_with};
