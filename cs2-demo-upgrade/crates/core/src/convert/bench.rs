#[cfg(feature = "bench-timings")]
use std::time::Instant;

#[cfg(feature = "bench-timings")]
#[derive(Clone, Copy, Default, Debug)]
pub struct StageTimings {
	pub total_ns: u64,
	pub decompress_ns: u64,
	pub packet_split_ns: u64,
	pub entity_decode_ns: u64,
	pub schema_map_ns: u64,
	pub ag2_eval_ns: u64,
	pub recipe_encode_ns: u64,
	pub entity_encode_ns: u64,
	pub packet_join_ns: u64,
}

#[cfg(not(feature = "bench-timings"))]
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct StageTimings {}

#[cfg(feature = "bench-timings")]
#[derive(Clone, Copy, Default, Debug)]
pub struct BenchTimings {
	pub setup_ns: u64,
	pub stage_14089: StageTimings,
	pub stage_14130: StageTimings,
	pub stage_14155: StageTimings,
	pub compress_ns: u64,
	pub disk_write_ns: u64,
	pub total_ns: u64,
}

#[cfg(feature = "bench-timings")]
impl BenchTimings {
	pub fn totals(&self) -> StageTimings {
		let mut sum = StageTimings::default();
		sum.add_assign(&self.stage_14089);
		sum.add_assign(&self.stage_14130);
		sum.add_assign(&self.stage_14155);
		sum
	}
}

#[cfg(feature = "bench-timings")]
#[derive(Clone, Copy)]
pub(crate) struct Timer(Instant);

#[cfg(not(feature = "bench-timings"))]
#[derive(Clone, Copy)]
pub(crate) struct Timer;

impl Timer {
	#[inline(always)]
	pub(crate) fn start() -> Self {
		#[cfg(feature = "bench-timings")]
		{
			Self(Instant::now())
		}
		#[cfg(not(feature = "bench-timings"))]
		{
			Self
		}
	}

	#[cfg(feature = "bench-timings")]
	#[inline(always)]
	pub(crate) fn elapsed_ns(self) -> u64 {
		self.0.elapsed().as_nanos() as u64
	}
}

macro_rules! stage_recorders {
	($($method:ident => $field:ident),* $(,)?) => {
		impl StageTimings {
			$(
				#[inline(always)]
				#[allow(unused_variables)]
				pub(crate) fn $method(&mut self, timer: Timer) {
					#[cfg(feature = "bench-timings")]
					{
						self.$field += timer.elapsed_ns();
					}
				}
			)*
		}
	};
}

stage_recorders! {
	add_total => total_ns,
	add_decompress => decompress_ns,
	add_packet_split => packet_split_ns,
	add_entity_decode => entity_decode_ns,
	add_schema_map => schema_map_ns,
	add_ag2_eval => ag2_eval_ns,
	add_recipe_encode => recipe_encode_ns,
	add_entity_encode => entity_encode_ns,
	add_packet_join => packet_join_ns,
}

impl StageTimings {
	#[cfg(not(target_arch = "wasm32"))]
	#[inline(always)]
	#[allow(unused_variables)]
	pub(crate) fn add_assign(&mut self, other: &Self) {
		#[cfg(feature = "bench-timings")]
		{
			self.total_ns += other.total_ns;
			self.decompress_ns += other.decompress_ns;
			self.packet_split_ns += other.packet_split_ns;
			self.entity_decode_ns += other.entity_decode_ns;
			self.schema_map_ns += other.schema_map_ns;
			self.ag2_eval_ns += other.ag2_eval_ns;
			self.recipe_encode_ns += other.recipe_encode_ns;
			self.entity_encode_ns += other.entity_encode_ns;
			self.packet_join_ns += other.packet_join_ns;
		}
	}
}
