//! The `polyacc` command. Its code is the library's `polyacc::cli`, so that a binary built with
//! other backends (`polyacc::cli::main_with`) has the same commands.

fn main() -> std::process::ExitCode {
    polyacc::cli::main_with(vec![])
}
