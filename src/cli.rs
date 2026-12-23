//! The command line, as a library: `main_with(backends)` runs the polyacc CLI with the backends
//! added as targets (`polyacc build -t <name>`, `polyacc conformance --target <name>`), so a
//! third-party backend ships as its own binary with every polyacc command.
//!
//! ```no_run
//! # struct MyBackend;
//! # impl polyacc::plugin::Backend for MyBackend {
//! #     fn name(&self) -> &str { "mine" }
//! #     fn generate(&self, _: &polyacc::ir::Ir, _: &polyacc::plugin::Options) -> Result<polyacc::plugin::Generated, Vec<polyacc::plugin::Problem>> { unimplemented!() }
//! # }
//! fn main() -> std::process::ExitCode {
//!     polyacc::cli::main_with(vec![Box::new(MyBackend)])
//! }
//! ```

// The code is in `src/main.rs`, which was the binary before the CLI moved into the library; it
// keeps that file name so that changes made to it on other branches still apply.
#[path = "main.rs"]
mod commands;

pub use commands::{main_with, run_with};
