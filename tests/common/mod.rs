#![allow(dead_code)]

use flux_iso::probe::Runner;
use std::collections::HashMap;
use std::io;

/// Canned command output keyed by `"program arg1 arg2…"`.
pub struct FakeRunner {
    pub outputs: HashMap<String, String>,
    pub online: bool,
}

impl Runner for FakeRunner {
    fn output(&self, program: &str, args: &[&str]) -> io::Result<String> {
        let key = std::iter::once(program).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
        self.outputs
            .get(&key)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no fake output for `{key}`")))
    }

    fn online(&self) -> bool {
        self.online
    }
}

pub mod render;
