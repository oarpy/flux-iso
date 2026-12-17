use std::path::Path;
use std::process::ExitCode;

use flux_iso::cli::{self, Command};
use flux_iso::mode;

fn main() -> ExitCode {
    match cli::parse(std::env::args().skip(1)) {
        Ok(Command::Help) => println!("{}", cli::USAGE),
        Ok(Command::Version) => println!("flux-iso {}", env!("CARGO_PKG_VERSION")),
        Ok(Command::Run(options)) => {
            let mode = mode::detect(options.dry_run, mode::current_euid(), Path::new("/run/archiso"));
            println!("{mode:?}");
        }
        Err(message) => {
            eprintln!("flux-iso: {message}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
