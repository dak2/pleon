#![allow(dead_code)]

mod check;
mod codegen;
mod diag;
#[cfg(test)]
mod expect;
mod front;
mod link;
mod mir;
mod types;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(
    name = "pleon",
    version,
    about = "Pleon — an ahead-of-time compiler for RBS-typed Ruby"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Build {
        entry: Option<PathBuf>,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        release: bool,
    },
    Run {
        entry: Option<PathBuf>,
        #[arg(last = true)]
        args: Vec<String>,
    },
    Check {
        entry: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let name = match cli.command {
        Command::Build { .. } => "build",
        Command::Run { .. } => "run",
        Command::Check { .. } => "check",
    };
    eprintln!("pleon {name}: not implemented yet (see the roadmap, M0)");
    ExitCode::from(2)
}
