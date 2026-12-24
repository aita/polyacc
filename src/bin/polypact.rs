//! The `polypact` command. Its code is the library's `polypact::cli`, so that a binary built with
//! other backends (`polypact::cli::main_with`) has the same commands.

fn main() -> std::process::ExitCode {
    polypact::cli::main_with(vec![])
}
