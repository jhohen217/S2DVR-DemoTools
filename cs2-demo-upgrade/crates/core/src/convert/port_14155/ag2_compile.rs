use super::ag2_symbols::FiredParticle;
use super::recipe::{AimCsParams, BlendKind, BoneMaskDag, MAX_RECIPE_TASKS, PoseRecipe, PoseTask};
use crate::assets::ag2::SymbolId;

pub(super) const NO_POSE: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub(super) enum PoseOp {
	ZeroPose,
	Sample {
		resource_idx: u16,
		time_norm: f32,
		particle_start: u32,
		particle_len: u16,
	},
	Blend {
		kind: BlendKind,
		base: u32,
		target: u32,
		weight: u8,
		mask: Option<BoneMaskDag>,
	},
	SnapWeapon {
		src: u32,
		mode: u8,
	},
	AimCs {
		src: u32,
		params: AimCsParams,
	},
}

#[derive(Clone, Copy, Default)]
pub(super) struct EventSpan {
	pub(super) start: u32,
	pub(super) len: u16,
}

#[derive(Default)]
pub(super) struct PoseArena {
	pub(super) ops: Vec<PoseOp>,
	pub(super) particles: Vec<FiredParticle>,
	pub(super) events: Vec<SymbolId>,
}

impl PoseArena {
	pub(super) fn push(&mut self, op: PoseOp) -> u32 {
		let idx = self.ops.len() as u32;
		self.ops.push(op);
		idx
	}

	#[inline]
	pub(super) fn event_slice(&self, span: EventSpan) -> &[SymbolId] {
		let start = span.start as usize;
		&self.events[start..start + usize::from(span.len)]
	}

	#[inline]
	pub(super) fn event_contains(&self, span: EventSpan, sym: SymbolId) -> bool {
		self.event_slice(span).contains(&sym)
	}

	#[inline]
	fn prepare_event_append(&mut self, base: EventSpan) -> usize {
		let base_start = base.start as usize;
		let base_end = base_start + usize::from(base.len);
		if base_end == self.events.len() {
			base_start
		} else {
			let s = self.events.len();
			self.events.extend_from_within(base_start..base_end);
			s
		}
	}

	#[inline]
	fn finish_event_span(&self, start: usize) -> EventSpan {
		EventSpan {
			start: start as u32,
			len: (self.events.len() - start) as u16,
		}
	}

	#[inline]
	pub(super) fn push_events_unique(&mut self, base: EventSpan, extra: &[SymbolId]) -> EventSpan {
		if extra.is_empty() {
			return base;
		}
		if base.len == 0 {
			let start = self.events.len();
			for &sym in extra {
				if !self.events[start..].contains(&sym) {
					self.events.push(sym);
				}
			}
			return self.finish_event_span(start);
		}
		let base_start = base.start as usize;
		let base_end = base_start + usize::from(base.len);
		if extra.iter().all(|sym| self.events[base_start..base_end].contains(sym)) {
			return base;
		}
		let start = self.prepare_event_append(base);
		for &sym in extra {
			if !self.events[start..].contains(&sym) {
				self.events.push(sym);
			}
		}
		self.finish_event_span(start)
	}

	#[inline]
	pub(super) fn merge_event_spans(&mut self, a: EventSpan, b: EventSpan) -> EventSpan {
		if b.len == 0 {
			return a;
		}
		if a.len == 0 {
			return b;
		}
		let a_start = a.start as usize;
		let a_end = a_start + usize::from(a.len);
		let b_start = b.start as usize;
		let b_end = b_start + usize::from(b.len);
		if (b_start..b_end).all(|i| self.events[a_start..a_end].contains(&self.events[i])) {
			return a;
		}
		let start = self.prepare_event_append(a);
		for i in b_start..b_end {
			let sym = self.events[i];
			if !self.events[start..].contains(&sym) {
				self.events.push(sym);
			}
		}
		self.finish_event_span(start)
	}
}

pub(super) fn compile_recipe(arena: &PoseArena, root: u32) -> (Option<PoseRecipe>, Vec<FiredParticle>) {
	if root == NO_POSE {
		return (None, Vec::new());
	}
	let ops: std::borrow::Cow<'_, [PoseOp]> =
		if arena.ops.len() <= MAX_RECIPE_TASKS || count_tasks(&arena.ops, root) <= MAX_RECIPE_TASKS {
			std::borrow::Cow::Borrowed(&arena.ops)
		} else {
			let mut pruned = arena.ops.clone();
			while count_tasks(&pruned, root) > MAX_RECIPE_TASKS {
				let Some((blend_idx, keep_idx)) = find_weakest_blend(&pruned, root) else {
					break;
				};
				let replacement = pruned[keep_idx as usize].clone();
				pruned[blend_idx as usize] = replacement;
			}
			std::borrow::Cow::Owned(pruned)
		};

	let mut tasks = Vec::with_capacity(ops.len().min(MAX_RECIPE_TASKS));
	let mut particles = Vec::new();
	let mut inline_remap = [u8::MAX; MAX_RECIPE_TASKS + 1];
	let mut heap_remap = (ops.len() > inline_remap.len()).then(|| vec![u8::MAX; ops.len()]);
	let remap = match heap_remap.as_deref_mut() {
		Some(r) => r,
		None => &mut inline_remap[..ops.len()],
	};
	emit_op(&ops, &arena.particles, root, remap, &mut tasks, &mut particles);
	if tasks.is_empty() {
		return (None, particles);
	}
	(Some(PoseRecipe { tasks }), particles)
}

fn count_tasks(ops: &[PoseOp], node: u32) -> usize {
	let mut seen = vec![false; ops.len()];
	fn visit(ops: &[PoseOp], idx: u32, seen: &mut [bool]) -> usize {
		if seen[idx as usize] {
			return 0;
		}
		seen[idx as usize] = true;
		match ops[idx as usize] {
			PoseOp::ZeroPose | PoseOp::Sample { .. } => 1,
			PoseOp::SnapWeapon { src, .. } | PoseOp::AimCs { src, .. } => 1 + visit(ops, src, seen),
			PoseOp::Blend { base, target, .. } => 1 + visit(ops, base, seen) + visit(ops, target, seen),
		}
	}
	visit(ops, node, &mut seen)
}

fn find_weakest_blend(ops: &[PoseOp], root: u32) -> Option<(u32, u32)> {
	let mut best: Option<(u8, u32, u32)> = None;
	let mut stack = vec![root];
	let mut visited = vec![false; ops.len()];
	while let Some(idx) = stack.pop() {
		if visited[idx as usize] {
			continue;
		}
		visited[idx as usize] = true;
		match ops[idx as usize] {
			PoseOp::ZeroPose | PoseOp::Sample { .. } => {}
			PoseOp::SnapWeapon { src, .. } | PoseOp::AimCs { src, .. } => stack.push(src),
			PoseOp::Blend {
				kind,
				base,
				target,
				weight,
				..
			} => {
				let effective_min = if kind == BlendKind::Blend {
					weight.min(255 - weight)
				} else {
					weight
				};
				let keep = if kind == BlendKind::Blend && weight >= 128 {
					target
				} else {
					base
				};
				if best.as_ref().is_none_or(|(bw, ..)| effective_min < *bw) {
					best = Some((effective_min, idx, keep));
				}
				stack.push(base);
				stack.push(target);
			}
		}
	}
	best.map(|(_, b, k)| (b, k))
}

fn emit_op(
	ops: &[PoseOp],
	all_particles: &[FiredParticle],
	idx: u32,
	remap: &mut [u8],
	tasks: &mut Vec<PoseTask>,
	particles: &mut Vec<FiredParticle>,
) -> u8 {
	let existing = remap[idx as usize];
	if existing != u8::MAX {
		return existing;
	}
	let task = match &ops[idx as usize] {
		PoseOp::ZeroPose => PoseTask::ZeroPose,
		PoseOp::Sample {
			resource_idx,
			time_norm,
			particle_start,
			particle_len,
		} => {
			let start = *particle_start as usize;
			let end = start + usize::from(*particle_len);
			particles.extend_from_slice(&all_particles[start..end]);
			PoseTask::Sample {
				resource_idx: *resource_idx,
				time_norm: *time_norm,
			}
		}
		PoseOp::Blend {
			kind,
			base,
			target,
			weight,
			mask,
		} => {
			let base_task = emit_op(ops, all_particles, *base, remap, tasks, particles);
			let target_task = emit_op(ops, all_particles, *target, remap, tasks, particles);
			PoseTask::Blend {
				kind: *kind,
				base: base_task,
				target: target_task,
				weight: *weight,
				mask: mask.clone(),
			}
		}
		PoseOp::SnapWeapon { src, mode } => {
			let src_task = emit_op(ops, all_particles, *src, remap, tasks, particles);
			PoseTask::SnapWeapon {
				src: src_task,
				mode: *mode,
			}
		}
		PoseOp::AimCs { src, params } => {
			let src_task = emit_op(ops, all_particles, *src, remap, tasks, particles);
			PoseTask::AimCs {
				src: src_task,
				params: *params,
			}
		}
	};
	let out_idx = tasks.len() as u8;
	tasks.push(task);
	remap[idx as usize] = out_idx;
	out_idx
}
