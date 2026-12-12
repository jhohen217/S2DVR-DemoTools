mod common;
mod ref_14089;
mod ref_14155;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

use crate::ref_14089::run_14089;
use crate::ref_14155::run_14155;

#[derive(Debug, Parser)]
#[command(name = "extract-ref", about = "Extract demo-derived reference snapshots into data/")]
struct Cli {
	#[command(subcommand)]
	command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
	#[command(name = "14089")]
	Ref14089 {
		/// multiple inputs are verified for invariance
		#[arg(required = true, value_name = "DEMO")]
		demos: Vec<PathBuf>,
		#[arg(short, long, default_value = "data/14089_reference.json")]
		output: PathBuf,
	},
	#[command(name = "14155")]
	Ref14155 {
		/// at least 2 are required for cross-demo invariance
		#[arg(required = true, value_name = "DEMO")]
		demos: Vec<PathBuf>,
		#[arg(
			long,
			required = true,
			value_name = "DEMO",
			help = "Reference demo from 1.41.3.0 - 1.41.4.1 range"
		)]
		prev_demo: PathBuf,
		#[arg(short, long, default_value = "data/14155_target.json")]
		output: PathBuf,
	},
}

fn main() -> Result<()> {
	let cli = Cli::parse();
	match cli.command {
		Command::Ref14089 { demos, output } => run_14089(&demos, &output),
		Command::Ref14155 {
			demos,
			prev_demo,
			output,
		} => run_14155(&demos, &prev_demo, &output),
	}
}
