// Most of the compiler is still type definitions from the design document;
// nothing calls them until the M0 vertical slice is wired up.
#![allow(dead_code)]

mod check;
mod codegen;
mod front;
mod link;
mod mir;
mod types;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Hercynite — an ahead-of-time compiler for RBS-typed Ruby.
#[derive(Parser)]
#[command(
    name = "hercynite",
    version,
    about = "Hercynite — an ahead-of-time compiler for RBS-typed Ruby"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Type-check, compile with Cranelift, and link an executable.
    Build {
        /// Entry point (defaults to the manifest's `entry`).
        entry: Option<PathBuf>,
        /// Output path.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Optimize for speed instead of build time.
        #[arg(long)]
        release: bool,
    },
    /// Build, then run the executable.
    Run {
        entry: Option<PathBuf>,
        /// Arguments passed to the program.
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Type-check only (no code generation or linking).
    Check { entry: Option<PathBuf> },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let name = match cli.command {
        Command::Build { .. } => "build",
        Command::Run { .. } => "run",
        Command::Check { .. } => "check",
    };
    eprintln!("hercynite {name}: not implemented yet (see the roadmap, M0)");
    ExitCode::from(2)
}
