//! Read-only probing of the machine: files under a root prefix plus commands behind [`Runner`].

use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
use std::time::Duration;

pub mod disks;

pub trait Runner {
    /// Runs `program` and returns its stdout; a non-zero exit is an error.
    fn output(&self, program: &str, args: &[&str]) -> io::Result<String>;
    /// Whether the machine can reach the internet.
    fn online(&self) -> bool;
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn output(&self, program: &str, args: &[&str]) -> io::Result<String> {
        let out = Command::new(program).args(args).output()?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(io::Error::other(format!("{program} failed: {}", err.trim())));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn online(&self) -> bool {
        let Ok(mut addrs) = "archlinux.org:443".to_socket_addrs() else { return false };
        addrs.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
    }
}
