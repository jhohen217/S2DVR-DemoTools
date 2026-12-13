//! Experimental same-schema static light transplant. No game hooks are required for this operation.
use anyhow::{Context, Result};
use clap::Subcommand;
use std::{
    io::Write,
    path::{Path, PathBuf},
};
#[derive(Subcommand)]
pub(super) enum Command {
    Snapshot {
        demo: PathBuf,
        entity: i32,
        tick: i32,
        output: PathBuf,
    },
    Inject {
        target: PathBuf,
        donor: PathBuf,
        snapshot: PathBuf,
        output: PathBuf,
    },
}
fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)
        .with_context(|| format!("create {} (output must be new)", path.display()))?;
    Ok(())
}
pub(super) fn run(command: &Command) -> Result<()> {
    match command {
        Command::Snapshot {
            demo,
            entity,
            tick,
            output,
        } => {
            let value = crate::light_snapshot(&std::fs::read(demo)?, *entity, *tick)?;
            write_new(output, &serde_json::to_vec_pretty(&value)?)?;
        }
        Command::Inject {
            target,
            donor,
            snapshot,
            output,
        } => {
            let snapshot = serde_json::from_slice(&std::fs::read(snapshot)?)?;
            let (bytes, report) =
                crate::light_inject(&std::fs::read(target)?, &std::fs::read(donor)?, &snapshot)?;
            write_new(output, &bytes)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
    }
    Ok(())
}
