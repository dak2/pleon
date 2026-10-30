//! Glue-unit generation and linking.
//!
//! v1 relies on the system linker through `cc`. The linker is behind the
//! [`Linker`] trait so it can later be swapped for a bundled lld or a custom
//! incremental linker without touching the rest of the compiler.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Inputs to one link step.
#[derive(Debug, Clone)]
pub struct LinkJob {
    pub objects: Vec<PathBuf>,
    pub runtime: PathBuf,
    pub output: PathBuf,
}

pub trait Linker {
    fn link(&self, job: &LinkJob) -> io::Result<()>;
}

/// Links with whatever `cc` is on PATH (or `$CC`).
#[derive(Debug, Default)]
pub struct SystemCcLinker;

impl SystemCcLinker {
    fn cc() -> String {
        std::env::var("CC").unwrap_or_else(|_| "cc".to_string())
    }

    pub fn command(job: &LinkJob) -> Command {
        let mut cmd = Command::new(Self::cc());
        cmd.args(&job.objects)
            .arg(&job.runtime)
            .arg("-o")
            .arg(&job.output);
        if cfg!(target_os = "linux") {
            cmd.args(["-lm", "-lpthread", "-ldl"]);
        }
        cmd
    }
}

impl Linker for SystemCcLinker {
    fn link(&self, job: &LinkJob) -> io::Result<()> {
        let status = Self::command(job).status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("linker exited with {status}")))
        }
    }
}

/// Path of the glue unit's object file inside a build directory.
pub fn glue_object(build_dir: &Path) -> PathBuf {
    build_dir.join("glue.o")
}
