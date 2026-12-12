const PROGRESS_INTERVAL: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
	pub stage: &'static str,
	pub done: usize,
	pub total: usize,
}

pub(crate) fn emit(callback: &mut dyn FnMut(Progress), stage: &'static str, done: usize, total: usize) {
	if done.is_multiple_of(PROGRESS_INTERVAL) || done == total {
		callback(Progress { stage, done, total });
	}
}
