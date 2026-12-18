mod finding;
mod manifest;
mod reference;
mod rule;
mod workspace;
mod zone;

#[cfg(test)]
mod tests;

use std::{env, process::ExitCode};

use crate::workspace::Workspace;

fn main() -> ExitCode {
    let root = match env::current_dir() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("lint-boundaries: failed to resolve the current directory: {error}");
            return ExitCode::FAILURE;
        }
    };
    let findings = match Workspace::new(&root).scan() {
        Ok(findings) => findings,
        Err(error) => {
            eprintln!("lint-boundaries: {error:#}");
            return ExitCode::FAILURE;
        }
    };

    for finding in &findings {
        println!("{finding}");
    }
    if findings.is_empty() {
        println!("lint-boundaries: ok");
        ExitCode::SUCCESS
    } else {
        println!("lint-boundaries: {} violation(s). see docs/design.md §4.1", findings.len());
        ExitCode::FAILURE
    }
}
