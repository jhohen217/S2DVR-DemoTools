use serde::Serialize;
use std::io::{self, Write as _};

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(crate) enum Event<'a> {
	Start {
		input: &'a str,
		output: &'a str,
	},
	Progress {
		input: &'a str,
		stage: &'static str,
		done: usize,
		total: usize,
	},
	Done {
		input: &'a str,
		output: &'a str,
		patch_from: String,
		patch_to: String,
		bytes_in: u64,
		bytes_out: u64,
		elapsed_ms: u64,
		warnings: Vec<String>,
	},
	Error {
		#[serde(skip_serializing_if = "Option::is_none")]
		input: Option<&'a str>,
		message: String,
	},
}

pub(crate) fn emit(event: &Event<'_>) {
	let mut stdout = io::stdout().lock();
	let _ = serde_json::to_writer(&mut stdout, event);
	let _ = stdout.write_all(b"\n");
	let _ = stdout.flush();
}
