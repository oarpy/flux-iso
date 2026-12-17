use std::process::ExitCode;

use flux_iso::cli::{self, Command};
use flux_iso::run;

fn main() -> ExitCode {
    match cli::parse(std::env::args().skip(1)) {
        Ok(Command::Help) => println!("{}", cli::USAGE),
        Ok(Command::Version) => println!("flux-iso {}", env!("CARGO_PKG_VERSION")),
        Ok(Command::Run(options)) => return run::run(options),
        Err(message) => {
            eprintln!("flux-iso: {message}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
