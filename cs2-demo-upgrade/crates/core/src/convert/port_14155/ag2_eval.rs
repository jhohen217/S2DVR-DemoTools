use super::ag2_compile::{EventSpan, NO_POSE, PoseArena, PoseOp, compile_recipe};
use super::ag2_expr::apply_easing;
use super::ag2_symbols::{Ag2Inputs, Ag2Output, Ag2Symbols, FiredParticle};
use super::recipe::{AimCsParams, BlendKind, BoneMaskDag};
use crate::assets::ag2::{
	Ag2Bundle, Blend1DRangeDef, ClipDef, EasingOp, LayerBlendMode, NodeDef, SymbolId, SyncEventDef, TimedEventOp,
};
use anyhow::{Result, bail, ensure};

pub(super) const MAX_EVAL_DEPTH: u8 = 64;

#[derive(Clone, Copy, Debug)]
enum StartOffset {
	None,
	Normalized(f32),
	MatchSyncIndex {
		sync_idx: usize,
		progress: f32,
		target_sync_id: Option<SymbolId>,
	},
	MatchTimeOrSyncId {
		time_norm: f32,
		progress: f32,
		sync_id: SymbolId,
	},
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SyncSnapshot {
	sync_idx: usize,
	pub(super) sync_id: SymbolId,
	progress: f32,
}

#[derive(Clone)]
struct EvalPose {
	op: u32,
	pub(super) duration: f32,
	time_norm: f32,
	pub(super) is_looping: bool,
	avg_linear_velocity: f32,
	pub(super) sync: Option<SyncSnapshot>,
	events: EventSpan,
	layer_weight: Option<f32>,
	layer_bone_mask: Option<BoneMaskDag>,
}

impl EvalPose {
	fn none() -> Self {
		Self {
			op: NO_POSE,
			duration: 0.0,
			time_norm: 0.0,
			is_looping: false,
			avg_linear_velocity: 0.0,
			sync: None,
			events: EventSpan::default(),
			layer_weight: None,
			layer_bone_mask: None,
		}
	}

	fn zero_pose(arena: &mut PoseArena) -> Self {
		Self {
			op: arena.push(PoseOp::ZeroPose),
			..Self::none()
		}
	}
}

#[derive(Clone, Default)]
pub(super) struct ClipRuntime {
	last_eval_epoch: u64,
	time_sec: f32,
}

#[derive(Clone, Default)]
pub(super) struct BlendRuntime {
	last_eval_epoch: u64,
	time_norm: f32,
}

#[derive(Clone, Default)]
pub(super) struct EaseRuntime {
	pub(super) last_eval_epoch: u64,
	pub(super) from: f32,
	pub(super) to: f32,
	pub(super) cur: f32,
	pub(super) elapsed: f32,
}

#[derive(Clone, Default)]
pub(super) struct SpringRuntime {
	pub(super) last_eval_epoch: u64,
	pub(super) value: f32,
	pub(super) velocity: f32,
}

#[derive(Clone, Default)]
pub(super) struct CachedFloatRuntime {
	pub(super) last_eval_epoch: u64,
	pub(super) value: f32,
}

#[derive(Clone, Default)]
pub(super) struct AimCsRuntime {
	last_eval_epoch: u64,
	hand_ik: f32,
	action_t: f32,
}

#[derive(Clone, Default)]
pub(super) struct StateRuntime {
	pub(super) last_eval_epoch: u64,
	pub(super) elapsed_time: f32,
	actual_elapsed_time: f32,
	pub(super) duration: f32,
	time_norm: f32,
	pub(super) is_looping: bool,
	pub(super) sync: Option<SyncSnapshot>,
	pub(super) active_events: Vec<SymbolId>,
}

#[derive(Clone, Copy)]
struct ActiveTransition {
	from_state: usize,
	elapsed: f32,
	duration: f32,
	easing: EasingOp,
}

#[derive(Clone, Copy, Default)]
pub(super) struct SmRuntime {
	last_eval_epoch: u64,
	active_state: usize,
	transition: Option<ActiveTransition>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct LatchedIndexRuntime {
	last_eval_epoch: u64,
	selected: usize,
}

#[derive(Clone)]
pub(super) enum NodeRuntime {
	Clip(ClipRuntime),
	Blend(BlendRuntime),
	Ease(EaseRuntime),
	Spring(SpringRuntime),
	CachedFloat(CachedFloatRuntime),
	LatchedIndex(LatchedIndexRuntime),
	AimCs(AimCsRuntime),
	State(StateRuntime),
	StateMachine(SmRuntime),
}

pub(super) struct GraphRuntime {
	pub(super) last_step_epoch: u64,
	slots: Vec<u32>,
	nodes: Vec<NodeRuntime>,
	pub(super) prev_graph_events: Vec<SymbolId>,
}

impl GraphRuntime {
	fn new(node_count: usize) -> Self {
		Self {
			last_step_epoch: 0,
			slots: vec![u32::MAX; node_count],
			nodes: Vec::new(),
			prev_graph_events: Vec::new(),
		}
	}

	pub(super) fn node_mut(&mut self, node_idx: u16, init: impl FnOnce() -> NodeRuntime) -> &mut NodeRuntime {
		let slot = &mut self.slots[usize::from(node_idx)];
		if *slot == u32::MAX {
			*slot = self.nodes.len() as u32;
			self.nodes.push(init());
		}
		&mut self.nodes[*slot as usize]
	}

	pub(super) fn state_ref(&self, node_idx: u16) -> Option<&StateRuntime> {
		let slot = *self.slots.get(usize::from(node_idx))?;
		if slot == u32::MAX {
			return None;
		}
		match self.nodes.get(slot as usize)? {
			NodeRuntime::State(st) => Some(st),
			_ => None,
		}
	}
}

pub(super) struct Ag2Instance {
	graphs: Vec<Option<GraphRuntime>>,
	arena: PoseArena,
	pub(super) epoch: u64,
}

impl Ag2Instance {
	pub(super) fn new(bundle: &Ag2Bundle) -> Self {
		Self {
			graphs: (0..bundle.graphs.len()).map(|_| None).collect(),
			arena: PoseArena::default(),
			epoch: 0,
		}
	}

	pub(super) fn reset(&mut self) {
		for slot in &mut self.graphs {
			*slot = None;
		}
		self.epoch = 0;
	}

	pub(super) fn step(
		&mut self,
		bundle: &Ag2Bundle,
		syms: &Ag2Symbols,
		inputs: &Ag2Inputs,
		dt: f32,
	) -> Result<Ag2Output> {
		ensure!(!bundle.graphs.is_empty(), "AG2 bundle has no graphs");
		self.epoch = self.epoch.wrapping_add(1).max(1);
		let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };

		self.arena.ops.clear();
		self.arena.particles.clear();
		self.arena.events.clear();
		let env = EvalEnv {
			bundle,
			syms,
			inputs,
			epoch: self.epoch,
			dt,
		};
		let mut rt = EvalRt {
			graphs: &mut self.graphs,
			arena: &mut self.arena,
		};

		let root_pose = env.eval_graph(&mut rt, 0, StartOffset::None, 0)?;
		let (recipe, particles) = compile_recipe(&self.arena, root_pose.op);
		Ok(Ag2Output { recipe, particles })
	}
}

#[inline]
pub(super) fn is_fresh(last_epoch: u64, cur_epoch: u64) -> bool {
	last_epoch == 0 || last_epoch + 1 != cur_epoch
}

pub(super) struct EvalEnv<'a> {
	pub(super) bundle: &'a Ag2Bundle,
	pub(super) syms: &'a Ag2Symbols,
	pub(super) inputs: &'a Ag2Inputs,
	pub(super) epoch: u64,
	pub(super) dt: f32,
}

pub(super) struct EvalRt<'a> {
	pub(super) graphs: &'a mut [Option<GraphRuntime>],
	arena: &'a mut PoseArena,
}

impl<'a> EvalRt<'a> {
	pub(super) fn ensure_graph(&mut self, bundle: &Ag2Bundle, graph_idx: usize, epoch: u64) -> &mut GraphRuntime {
		let node_count = bundle.graphs[graph_idx].nodes.len();
		let slot = self.graphs[graph_idx].get_or_insert_with(|| GraphRuntime::new(node_count));
		if slot.last_step_epoch != epoch && is_fresh(slot.last_step_epoch, epoch) {
			slot.prev_graph_events.clear();
		}
		slot
	}
}

#[derive(Clone, Copy)]
struct EvalMods {
	time_scale: f32,
	exiting: bool,
	start_offset: StartOffset,
	sync_pos: Option<f32>,
}

impl<'a> EvalEnv<'a> {
	fn eval_graph(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		start_offset: StartOffset,
		depth: u8,
	) -> Result<EvalPose> {
		ensure!(depth < MAX_EVAL_DEPTH, "AG2 evaluation depth exceeded {MAX_EVAL_DEPTH}");
		rt.ensure_graph(self.bundle, graph_idx, self.epoch);
		let root_node_idx = self.bundle.graphs[graph_idx].root_node_idx;
		let mods = EvalMods {
			time_scale: 1.0,
			exiting: false,
			start_offset,
			sync_pos: None,
		};
		let pose = self.eval_pose(rt, graph_idx, root_node_idx, mods, depth + 1)?;
		let event_slice = rt.arena.event_slice(pose.events);
		let node_count = self.bundle.graphs[graph_idx].nodes.len();
		let g = rt.graphs[graph_idx].get_or_insert_with(|| GraphRuntime::new(node_count));
		g.last_step_epoch = self.epoch;
		g.prev_graph_events.clear();
		g.prev_graph_events.extend_from_slice(event_slice);
		Ok(pose)
	}

	fn eval_pose(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		mods: EvalMods,
		depth: u8,
	) -> Result<EvalPose> {
		ensure!(depth < MAX_EVAL_DEPTH, "AG2 evaluation depth exceeded {MAX_EVAL_DEPTH}");
		let graph = &self.bundle.graphs[graph_idx];
		match &graph.nodes[usize::from(node_idx)] {
			NodeDef::ZeroPose => Ok(EvalPose::zero_pose(rt.arena)),
			NodeDef::Clip { .. } => self.eval_clip(rt, graph_idx, node_idx, mods, depth),
			NodeDef::AnimationPose {
				pose_time,
				clip,
				input_time_remap_min,
				input_time_remap_max,
				user_specified_time,
				use_frames_as_input,
			} => {
				let clip_def = &self.bundle.clips[usize::from(*clip)];
				let raw = match pose_time {
					Some(pt) => self.eval_float(rt, graph_idx, *pt, mods.exiting, depth + 1)?,
					None => *user_specified_time,
				};
				let time_norm = if *use_frames_as_input {
					let denom = clip_def.num_frames.saturating_sub(1).max(1) as f32;
					(raw / denom).clamp(0.0, 1.0)
				} else if pose_time.is_some()
					&& *input_time_remap_min < *input_time_remap_max
					&& libm::fabsf(*input_time_remap_min) < 1e30
					&& libm::fabsf(*input_time_remap_max) < 1e30
				{
					((raw - *input_time_remap_min) / (*input_time_remap_max - *input_time_remap_min)).clamp(0.0, 1.0)
				} else {
					raw.clamp(0.0, 1.0)
				};
				let op = rt.arena.push(PoseOp::Sample {
					resource_idx: clip_def.resource_idx,
					time_norm,
					particle_start: 0,
					particle_len: 0,
				});
				Ok(EvalPose {
					op,
					duration: 0.0,
					time_norm,
					is_looping: false,
					avg_linear_velocity: clip_def.avg_linear_velocity,
					sync: None,
					events: EventSpan::default(),
					layer_weight: None,
					layer_bone_mask: None,
				})
			}
			NodeDef::DurationScale {
				child,
				input,
				default_input,
			} => {
				let desired_dur = match input {
					Some(n) => self.eval_float(rt, graph_idx, *n, mods.exiting, depth + 1)?,
					None => *default_input,
				}
				.max(0.0);
				let natural_dur = self.peek_duration(rt, graph_idx, *child, depth + 1);
				let scale = if desired_dur > 1e-6 && natural_dur > 1e-6 {
					natural_dur / desired_dur
				} else {
					1.0
				};
				let mut child_mods = mods;
				child_mods.time_scale *= scale;
				let mut pose = self.eval_pose(rt, graph_idx, *child, child_mods, depth + 1)?;
				if desired_dur > 0.0 {
					pose.duration = desired_dur;
				}
				Ok(pose)
			}
			NodeDef::Selector { options, conditions } | NodeDef::ClipSelector { options, conditions } => {
				let (reuse, prev_selected) = {
					let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
					let NodeRuntime::LatchedIndex(li) =
						g.node_mut(node_idx, || NodeRuntime::LatchedIndex(LatchedIndexRuntime::default()))
					else {
						unreachable!();
					};
					let reuse = li.last_eval_epoch == self.epoch || !is_fresh(li.last_eval_epoch, self.epoch);
					(reuse, li.selected)
				};
				let selected = if reuse {
					prev_selected
				} else {
					let mut picked = usize::MAX;
					for (i, &cond) in conditions.iter().enumerate() {
						if self.eval_bool(rt, graph_idx, cond, mods.exiting, depth + 1)? {
							picked = i;
							break;
						}
					}
					picked
				};
				let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
				let NodeRuntime::LatchedIndex(li) =
					g.node_mut(node_idx, || NodeRuntime::LatchedIndex(LatchedIndexRuntime::default()))
				else {
					unreachable!();
				};
				li.last_eval_epoch = self.epoch;
				li.selected = selected;
				if selected < options.len() {
					self.eval_pose(rt, graph_idx, options[selected], mods, depth + 1)
				} else {
					Ok(EvalPose::none())
				}
			}
			NodeDef::ParameterizedClipSelector {
				options,
				option_weights,
				parameter,
				ignore_invalid_options,
				has_weights_set,
			} => {
				if options.is_empty() {
					return Ok(EvalPose::none());
				}
				let (reuse, prev_selected) = {
					let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
					let NodeRuntime::LatchedIndex(li) =
						g.node_mut(node_idx, || NodeRuntime::LatchedIndex(LatchedIndexRuntime::default()))
					else {
						unreachable!();
					};
					let reuse = li.last_eval_epoch == self.epoch || !is_fresh(li.last_eval_epoch, self.epoch);
					(reuse, li.selected)
				};
				let idx = if reuse {
					prev_selected.min(options.len() - 1)
				} else {
					let param = self.eval_float(rt, graph_idx, *parameter, mods.exiting, depth + 1)?;
					select_parameterized_option(
						&graph.nodes,
						options,
						option_weights,
						param,
						*has_weights_set,
						*ignore_invalid_options,
					)
				};
				let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
				let NodeRuntime::LatchedIndex(li) =
					g.node_mut(node_idx, || NodeRuntime::LatchedIndex(LatchedIndexRuntime::default()))
				else {
					unreachable!();
				};
				li.last_eval_epoch = self.epoch;
				li.selected = idx;
				self.eval_pose(rt, graph_idx, options[idx], mods, depth + 1)
			}
			NodeDef::Blend1D { .. } => self.eval_blend_1d(rt, graph_idx, node_idx, mods, depth),
			NodeDef::Blend2D { .. } => self.eval_blend_2d(rt, graph_idx, node_idx, mods, depth),
			NodeDef::StateMachine { .. } => self.eval_state_machine(rt, graph_idx, node_idx, mods, depth),
			NodeDef::State { .. } => self.eval_state(rt, graph_idx, node_idx, mods, depth),
			NodeDef::LayerBlend { base, layers } => {
				let mut acc = self.eval_pose(rt, graph_idx, *base, mods, depth + 1)?;
				for layer in layers {
					let layer_mods = EvalMods {
						time_scale: if layer.is_synchronized { mods.time_scale } else { 1.0 },
						exiting: mods.exiting,
						start_offset: StartOffset::None,
						sync_pos: if layer.is_synchronized { mods.sync_pos } else { None },
					};
					let layer_pose = self.eval_pose(rt, graph_idx, layer.input, layer_mods, depth + 1)?;
					let w = match layer.weight {
						Some(w_node) => self.eval_float(rt, graph_idx, w_node, mods.exiting, depth + 1)?,
						None if layer.is_state_machine_layer => layer_pose.layer_weight.unwrap_or(1.0),
						None => 1.0,
					}
					.clamp(0.0, 1.0);
					let w_u8 = quantize_u8(w);
					if w_u8 == 0 || layer_pose.op == NO_POSE {
						if !layer.ignore_events {
							acc.events = rt.arena.merge_event_spans(acc.events, layer_pose.events);
						}
						continue;
					}
					if acc.op == NO_POSE {
						let mut next = layer_pose;
						if !layer.ignore_events {
							acc.events = rt.arena.merge_event_spans(acc.events, next.events);
						}
						next.events = acc.events;
						acc = next;
						continue;
					}
					let mask = match layer.bone_mask {
						Some(m_node) => Some(self.eval_bone_mask(rt, graph_idx, m_node, mods.exiting, depth + 1)?),
						None if layer.is_state_machine_layer => layer_pose.layer_bone_mask.clone(),
						None => None,
					};
					let kind = match layer.blend_mode {
						LayerBlendMode::ModelSpace => BlendKind::ModelSpace,
						LayerBlendMode::Additive => BlendKind::Additive,
						LayerBlendMode::Overlay => BlendKind::Overlay,
					};
					acc.op = rt.arena.push(PoseOp::Blend {
						kind,
						base: acc.op,
						target: layer_pose.op,
						weight: w_u8,
						mask,
					});
					if !layer.ignore_events {
						acc.events = rt.arena.merge_event_spans(acc.events, layer_pose.events);
					}
				}
				Ok(acc)
			}
			NodeDef::ReferencedGraph {
				referenced_graph,
				fallback,
			} => {
				let target_idx = usize::from(*referenced_graph);
				if target_idx < self.bundle.graphs.len() {
					self.eval_graph(rt, target_idx, mods.start_offset, depth + 1)
				} else if let Some(fb) = fallback {
					self.eval_pose(rt, graph_idx, *fb, mods, depth + 1)
				} else {
					Ok(EvalPose::none())
				}
			}
			NodeDef::FootIk { child } => {
				// `ik_left_foot` and `ik_right_foot` remain unset, so FootIK acts as a passthrough.
				self.eval_pose(rt, graph_idx, *child, mods, depth + 1)
			}
			NodeDef::SnapWeapon {
				child,
				flashed_amount,
				weapon_category,
				weapon_type,
			} => {
				let mut child_pose = self.eval_pose(rt, graph_idx, *child, mods, depth + 1)?;
				let flashed = self.eval_float(rt, graph_idx, *flashed_amount, mods.exiting, depth + 1)?;
				let cat = self.eval_id(rt, graph_idx, *weapon_category, depth + 1)?;
				let wtype = self.eval_id(rt, graph_idx, *weapon_type, depth + 1)?;
				let is_knife = cat == self.syms.weapon_category_knife || self.syms.is_knife_type(wtype);
				let mode = if wtype == self.syms.weapon_molotov {
					2
				} else if is_knife
					|| flashed > 0.0
					|| rt
						.arena
						.event_contains(child_pose.events, self.syms.wpn_disable_hand_ik)
				{
					0
				} else {
					1
				};
				if child_pose.op != NO_POSE {
					child_pose.op = rt.arena.push(PoseOp::SnapWeapon {
						src: child_pose.op,
						mode,
					});
				}
				Ok(child_pose)
			}
			NodeDef::AimCs {
				child,
				vertical_angle,
				horizontal_angle,
				weapon_category,
				weapon_type,
				weapon_action,
				weapon_drop,
				is_defusing,
				crouch_weight,
				hand_ik_blend_in_time,
				action_blend_time,
				planting_blend_time,
			} => {
				let mut child_pose = self.eval_pose(rt, graph_idx, *child, mods, depth + 1)?;
				let pitch_deg = self
					.eval_float(rt, graph_idx, *vertical_angle, mods.exiting, depth + 1)?
					.clamp(-90.0, 90.0);
				let yaw_deg = self
					.eval_float(rt, graph_idx, *horizontal_angle, mods.exiting, depth + 1)?
					.clamp(-90.0, 90.0);
				let cat_sym = self.eval_id(rt, graph_idx, *weapon_category, depth + 1)?;
				let type_sym = self.eval_id(rt, graph_idx, *weapon_type, depth + 1)?;
				let action_sym = self.eval_id(rt, graph_idx, *weapon_action, depth + 1)?;
				let drop_raw = self.eval_float(rt, graph_idx, *weapon_drop, mods.exiting, depth + 1)?;
				let defusing = self.eval_bool(rt, graph_idx, *is_defusing, mods.exiting, depth + 1)?;
				let crouch = self.eval_float(rt, graph_idx, *crouch_weight, mods.exiting, depth + 1)?;

				let disable_hand_ik = rt
					.arena
					.event_contains(child_pose.events, self.syms.wpn_disable_hand_ik)
					|| defusing;
				let hand_ik_target = if disable_hand_ik { 0.0 } else { 1.0 };

				let action_ending = rt
					.arena
					.event_contains(child_pose.events, self.syms.wpn_ik_action_ending);
				let is_idle_action = action_sym == self.syms.empty || action_sym == self.syms.action_idle;
				let action_target = if is_idle_action || action_ending { 0.0 } else { 1.0 };
				let action_dur = if action_sym == self.syms.action_c4_plant {
					*planting_blend_time
				} else {
					*action_blend_time
				};

				let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
				let NodeRuntime::AimCs(aim) = g.node_mut(node_idx, || NodeRuntime::AimCs(AimCsRuntime::default()))
				else {
					unreachable!();
				};

				if is_fresh(aim.last_eval_epoch, self.epoch) {
					aim.hand_ik = hand_ik_target;
					aim.action_t = action_target;
				} else {
					if hand_ik_target == 0.0 || *hand_ik_blend_in_time <= 1e-6 {
						aim.hand_ik = hand_ik_target;
					} else {
						aim.hand_ik = (aim.hand_ik + self.dt / *hand_ik_blend_in_time).min(1.0);
					}
					if action_dur <= 1e-6 {
						aim.action_t = action_target;
					} else if action_target >= 1.0 {
						aim.action_t = (aim.action_t + self.dt / action_dur).min(1.0);
					} else {
						aim.action_t = (aim.action_t - self.dt / action_dur).max(0.0);
					}
				}
				aim.last_eval_epoch = self.epoch;

				let x = aim.action_t;
				let smooth_action = if x < 0.5 {
					2.0 * x * x
				} else {
					1.0 - 2.0 * (1.0 - x) * (1.0 - x)
				};
				let weapon_drop = if defusing {
					255
				} else {
					quantize_u8((drop_raw.clamp(-1.0, 1.0) + 1.0) * 0.5)
				};
				let (weapon_category, weapon_subtype) = self.syms.aim_cs_weapon_codes(cat_sym, type_sym);
				let params = AimCsParams {
					yaw_deg,
					pitch_deg,
					hand_ik_weight: quantize_u8(aim.hand_ik),
					action_blend_weight: quantize_u8(smooth_action),
					crouch_weight: quantize_u8(crouch),
					weapon_drop,
					weapon_category,
					weapon_subtype,
				};
				if child_pose.op != NO_POSE {
					child_pose.op = rt.arena.push(PoseOp::AimCs {
						src: child_pose.op,
						params,
					});
				}
				Ok(child_pose)
			}
			other => bail!("AG2 node {node_idx} in graph {graph_idx} is not a pose node: {other:?}"),
		}
	}

	fn eval_clip(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		mods: EvalMods,
		depth: u8,
	) -> Result<EvalPose> {
		let NodeDef::Clip {
			play_in_reverse,
			reset_time,
			allow_looping,
			clip,
			graph_events,
			speed_multiplier,
		} = &self.bundle.graphs[graph_idx].nodes[usize::from(node_idx)]
		else {
			bail!("expected Clip node at {node_idx} in graph {graph_idx}");
		};
		let Some(clip_idx) = *clip else {
			return Ok(EvalPose::none());
		};
		let reverse = match *play_in_reverse {
			Some(n) => self.eval_bool(rt, graph_idx, n, mods.exiting, depth + 1)?,
			None => false,
		};
		let reset_now = if mods.exiting {
			false
		} else {
			match *reset_time {
				Some(n) => self.eval_bool(rt, graph_idx, n, mods.exiting, depth + 1)?,
				None => false,
			}
		};
		let allow_looping = *allow_looping;
		let speed_multiplier = *speed_multiplier;

		let clip_def = &self.bundle.clips[usize::from(clip_idx)];
		let weapon_is_silenced = self.inputs.get_bool(self.syms.ctrl.weapon_is_silenced);

		let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
		let NodeRuntime::Clip(c) = g.node_mut(node_idx, || NodeRuntime::Clip(ClipRuntime::default())) else {
			unreachable!();
		};
		let fresh = is_fresh(c.last_eval_epoch, self.epoch);

		let dur = clip_def.duration.max(0.0);
		let mut started_or_reset = false;
		if fresh {
			c.time_sec = if dur > 0.0 {
				resolve_start_time_sec(clip_def, mods.start_offset, reverse)
			} else {
				0.0
			};
			started_or_reset = true;
		} else if reset_now {
			c.time_sec = if reverse { dur } else { 0.0 };
			started_or_reset = true;
		}

		let prev_time = c.time_sec;
		let dir = if reverse { -1.0 } else { 1.0 };
		let eff_dt = self.dt * speed_multiplier * mods.time_scale * dir;
		let mut wrapped = false;
		let (new_time, time_norm) = if dur <= 1e-6 {
			(0.0, 0.0)
		} else if let Some(sync_norm) = mods.sync_pos {
			let clamped = sync_norm.clamp(0.0, 1.0);
			let nt = clamped * dur;
			if !fresh && nt + 1e-4 < prev_time {
				wrapped = true;
			}
			(nt, clamped)
		} else if allow_looping {
			let raw = prev_time + eff_dt;
			if raw >= dur || raw < 0.0 {
				wrapped = true;
			}
			let mut m = libm::fmodf(raw, dur);
			if m < 0.0 {
				m += dur;
			}
			(m, (m / dur).clamp(0.0, 1.0))
		} else {
			let clamped = (prev_time + eff_dt).clamp(0.0, dur);
			(clamped, (clamped / dur).clamp(0.0, 1.0))
		};
		c.time_sec = new_time;
		c.last_eval_epoch = self.epoch;

		let prev_norm = if dur <= 1e-6 {
			0.0
		} else {
			(prev_time / dur).clamp(0.0, 1.0)
		};

		let mut events = rt.arena.push_events_unique(EventSpan::default(), graph_events);
		for ev in &clip_def.id_events {
			let active = if ev.duration > 0.0 {
				let end = ev.start + ev.duration;
				if end <= 1.0 {
					time_norm >= ev.start && time_norm <= end
				} else {
					time_norm >= ev.start || time_norm <= (end - 1.0)
				}
			} else {
				event_crossed(prev_norm, time_norm, ev.start, started_or_reset, wrapped)
			};
			if active {
				events = rt.arena.push_events_unique(events, &[ev.id]);
			}
		}

		let sync = find_sync_snapshot(&clip_def.sync_events, time_norm);

		let particle_start = rt.arena.particles.len() as u32;
		for pev in &clip_def.particle_events {
			if pev.particle_system_id == 0 {
				continue;
			}
			if pev.tags == self.syms.muzzleflash_silenced && !weapon_is_silenced {
				continue;
			}
			if pev.tags == self.syms.muzzleflash_unsilenced && weapon_is_silenced {
				continue;
			}
			if event_crossed(prev_norm, time_norm, pev.start, started_or_reset, wrapped) {
				rt.arena.particles.push(FiredParticle {
					particle_system_id: pev.particle_system_id,
					event_type: pev.event_type,
					config: pev.config,
					attachment_point_0: pev.attachment_point_0,
				});
			}
		}
		let particle_len = (rt.arena.particles.len() as u32 - particle_start) as u16;
		let op = rt.arena.push(PoseOp::Sample {
			resource_idx: clip_def.resource_idx,
			time_norm,
			particle_start,
			particle_len,
		});
		Ok(EvalPose {
			op,
			duration: if libm::fabsf(speed_multiplier) > 1e-6 {
				dur / libm::fabsf(speed_multiplier)
			} else {
				dur
			},
			time_norm,
			is_looping: allow_looping,
			avg_linear_velocity: clip_def.avg_linear_velocity,
			sync,
			events,
			layer_weight: None,
			layer_bone_mask: None,
		})
	}

	fn peek_duration(&self, rt: &mut EvalRt<'_>, graph_idx: usize, node_idx: u16, depth: u8) -> f32 {
		if depth >= MAX_EVAL_DEPTH {
			return 0.0;
		}
		match &self.bundle.graphs[graph_idx].nodes[usize::from(node_idx)] {
			NodeDef::Clip {
				clip: Some(c),
				speed_multiplier,
				..
			} => {
				let dur = self.bundle.clips[usize::from(*c)].duration;
				let spd = libm::fabsf(*speed_multiplier);
				if spd > 1e-6 { dur / spd } else { dur }
			}
			NodeDef::DurationScale {
				child,
				input: None,
				default_input,
			} => {
				if *default_input > 1e-6 {
					*default_input
				} else {
					self.peek_duration(rt, graph_idx, *child, depth + 1)
				}
			}
			NodeDef::Blend1D { sources, .. } | NodeDef::Blend2D { sources, .. } => {
				let mut sum = 0.0;
				let mut count = 0usize;
				for &src in sources {
					let d = self.peek_duration(rt, graph_idx, src, depth + 1);
					if d > 1e-6 {
						sum += d;
						count += 1;
					}
				}
				if count > 0 { sum / count as f32 } else { 0.0 }
			}
			NodeDef::Selector { options, .. }
			| NodeDef::ClipSelector { options, .. }
			| NodeDef::ParameterizedClipSelector { options, .. } => {
				let latched = rt.graphs[graph_idx]
					.as_ref()
					.and_then(|g| {
						let slot = *g.slots.get(usize::from(node_idx))?;
						if slot == u32::MAX {
							return None;
						}
						match g.nodes.get(slot as usize)? {
							NodeRuntime::LatchedIndex(li) => Some(li.selected),
							_ => None,
						}
					})
					.filter(|&i| i < options.len())
					.unwrap_or(0);
				options
					.get(latched)
					.map_or(0.0, |&opt| self.peek_duration(rt, graph_idx, opt, depth + 1))
			}
			_ => 0.0,
		}
	}

	fn advance_blend_clock(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		blended_dur: f32,
		allow_looping: bool,
		mods: EvalMods,
	) -> f32 {
		let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
		let NodeRuntime::Blend(br) = g.node_mut(node_idx, || NodeRuntime::Blend(BlendRuntime::default())) else {
			unreachable!();
		};
		if br.last_eval_epoch == self.epoch {
			return br.time_norm;
		}
		if let Some(sync_norm) = mods.sync_pos {
			br.time_norm = sync_norm.clamp(0.0, 1.0);
			br.last_eval_epoch = self.epoch;
			return br.time_norm;
		}
		if is_fresh(br.last_eval_epoch, self.epoch) {
			br.time_norm = match mods.start_offset {
				StartOffset::Normalized(t) | StartOffset::MatchTimeOrSyncId { time_norm: t, .. } => t.clamp(0.0, 1.0),
				StartOffset::MatchSyncIndex { progress, .. } => progress.clamp(0.0, 1.0),
				StartOffset::None => 0.0,
			};
		}
		if blended_dur > 1e-6 {
			let raw = br.time_norm + (self.dt * mods.time_scale) / blended_dur;
			br.time_norm = if allow_looping {
				let mut m = libm::fmodf(raw, 1.0);
				if m < 0.0 {
					m += 1.0;
				}
				m
			} else {
				raw.clamp(0.0, 1.0)
			};
		}
		br.last_eval_epoch = self.epoch;
		br.time_norm
	}

	fn eval_blend_1d(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		mods: EvalMods,
		depth: u8,
	) -> Result<EvalPose> {
		let NodeDef::Blend1D {
			sources,
			input_param,
			allow_looping,
			blend_ranges,
			param_min,
			param_max,
		} = &self.bundle.graphs[graph_idx].nodes[usize::from(node_idx)]
		else {
			bail!("expected Blend1D node at {node_idx} in graph {graph_idx}");
		};
		if sources.is_empty() {
			return Ok(EvalPose::none());
		}
		let raw = self.eval_float(rt, graph_idx, *input_param, mods.exiting, depth + 1)?;
		let param = raw.clamp(*param_min, *param_max);

		let (src0, src1, w, w_u8) = match pick_blend1d_range(blend_ranges, param) {
			Some(range) => {
				let span = range.max - range.min;
				let w = if libm::fabsf(span) < 1e-6 {
					0.0
				} else {
					((param - range.min) / span).clamp(0.0, 1.0)
				};
				(
					sources[usize::from(range.input_idx_0)],
					sources[usize::from(range.input_idx_1)],
					w,
					quantize_u8(w),
				)
			}
			None => (sources[0], sources[0], 0.0, 0),
		};

		if w_u8 == 0 || src0 == src1 {
			let d0 = self.peek_duration(rt, graph_idx, src0, depth + 1);
			let pos = self.advance_blend_clock(rt, graph_idx, node_idx, d0, *allow_looping, mods);
			let child_mods = EvalMods {
				time_scale: 1.0,
				exiting: mods.exiting,
				start_offset: StartOffset::None,
				sync_pos: (d0 > 1e-6).then_some(pos),
			};
			let mut pose = self.eval_pose(rt, graph_idx, src0, child_mods, depth + 1)?;
			pose.is_looping |= *allow_looping;
			return Ok(pose);
		}
		if w_u8 == 255 {
			let d1 = self.peek_duration(rt, graph_idx, src1, depth + 1);
			let pos = self.advance_blend_clock(rt, graph_idx, node_idx, d1, *allow_looping, mods);
			let child_mods = EvalMods {
				time_scale: 1.0,
				exiting: mods.exiting,
				start_offset: StartOffset::None,
				sync_pos: (d1 > 1e-6).then_some(pos),
			};
			let mut pose = self.eval_pose(rt, graph_idx, src1, child_mods, depth + 1)?;
			pose.is_looping |= *allow_looping;
			return Ok(pose);
		}

		let d0 = self.peek_duration(rt, graph_idx, src0, depth + 1);
		let d1 = self.peek_duration(rt, graph_idx, src1, depth + 1);
		let blended_dur = if d0 > 1e-6 && d1 > 1e-6 {
			d0 + (d1 - d0) * w
		} else {
			d0.max(d1)
		};
		let pos = self.advance_blend_clock(rt, graph_idx, node_idx, blended_dur, *allow_looping, mods);
		let child_mods = EvalMods {
			time_scale: 1.0,
			exiting: mods.exiting,
			start_offset: StartOffset::None,
			sync_pos: (blended_dur > 1e-6).then_some(pos),
		};
		let p0 = self.eval_pose(rt, graph_idx, src0, child_mods, depth + 1)?;
		let p1 = self.eval_pose(rt, graph_idx, src1, child_mods, depth + 1)?;
		let op = match (p0.op == NO_POSE, p1.op == NO_POSE) {
			(true, true) => NO_POSE,
			(true, false) => p1.op,
			(false, true) => p0.op,
			(false, false) => rt.arena.push(PoseOp::Blend {
				kind: BlendKind::Blend,
				base: p0.op,
				target: p1.op,
				weight: w_u8,
				mask: None,
			}),
		};
		let events = rt.arena.merge_event_spans(p0.events, p1.events);
		let dominant = if w < 0.5 { p0.sync } else { p1.sync };
		Ok(EvalPose {
			op,
			duration: if blended_dur > 1e-6 {
				blended_dur
			} else {
				p0.duration + (p1.duration - p0.duration) * w
			},
			time_norm: pos,
			is_looping: *allow_looping || p0.is_looping || p1.is_looping,
			avg_linear_velocity: p0.avg_linear_velocity + (p1.avg_linear_velocity - p0.avg_linear_velocity) * w,
			sync: dominant,
			events,
			layer_weight: None,
			layer_bone_mask: None,
		})
	}

	fn eval_blend_2d(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		mods: EvalMods,
		depth: u8,
	) -> Result<EvalPose> {
		let NodeDef::Blend2D {
			sources,
			values,
			indices,
			hull_indices,
			input_param_0,
			input_param_1,
			allow_looping,
		} = &self.bundle.graphs[graph_idx].nodes[usize::from(node_idx)]
		else {
			bail!("expected Blend2D node at {node_idx} in graph {graph_idx}");
		};
		if sources.is_empty() {
			return Ok(EvalPose::none());
		}
		let x = self.eval_float(rt, graph_idx, *input_param_0, mods.exiting, depth + 1)?;
		let y = self.eval_float(rt, graph_idx, *input_param_1, mods.exiting, depth + 1)?;
		let (samples, sample_count) = blend_2d_weights([x, y], values, indices, hull_indices);

		let mut kept = [(0u16, 0.0f32); 3];
		let mut kept_len = 0usize;
		for &(src_idx, w) in &samples[..sample_count] {
			if quantize_u8(w) > 0 {
				kept[kept_len] = (src_idx, w);
				kept_len += 1;
			}
		}
		if kept_len == 0 {
			kept[0] = (0, 1.0);
			kept_len = 1;
		}
		let kept = &kept[..kept_len];

		let mut durs = [0.0f32; 3];
		let mut sum_w = 0.0f32;
		let mut all_pos = true;
		let mut max_dur = 0.0f32;
		for (i, &(src_idx, w)) in kept.iter().enumerate() {
			let d = self.peek_duration(rt, graph_idx, sources[usize::from(src_idx)], depth + 1);
			durs[i] = d;
			sum_w += w;
			if d <= 1e-6 {
				all_pos = false;
			}
			max_dur = max_dur.max(d);
		}
		let blended_dur = if sum_w > 1e-6 && all_pos {
			kept.iter().enumerate().map(|(i, &(_, w))| w * durs[i]).sum::<f32>() / sum_w
		} else {
			max_dur
		};
		let pos = self.advance_blend_clock(rt, graph_idx, node_idx, blended_dur, *allow_looping, mods);
		let child_mods = EvalMods {
			time_scale: 1.0,
			exiting: mods.exiting,
			start_offset: StartOffset::None,
			sync_pos: (blended_dur > 1e-6).then_some(pos),
		};

		if kept.len() == 1 {
			let mut pose = self.eval_pose(rt, graph_idx, sources[usize::from(kept[0].0)], child_mods, depth + 1)?;
			pose.is_looping |= *allow_looping;
			return Ok(pose);
		}

		let mut active: [Option<(EvalPose, f32)>; 3] = [None, None, None];
		let mut active_len = 0usize;
		let mut total_w = 0.0f32;
		for &(src_idx, w) in kept {
			let pose = self.eval_pose(rt, graph_idx, sources[usize::from(src_idx)], child_mods, depth + 1)?;
			if pose.op != NO_POSE {
				active[active_len] = Some((pose, w));
				active_len += 1;
				total_w += w;
			}
		}
		if active_len == 0 {
			return Ok(EvalPose::none());
		}

		let (mut acc, first_w) = active[0].take().unwrap();
		let mut acc_w = first_w;
		let mut dom_w = first_w;
		let mut dom_sync = acc.sync;
		let mut dur_sum = acc.duration * first_w;
		let mut vel_sum = acc.avg_linear_velocity * first_w;
		let mut any_loop = *allow_looping || acc.is_looping;

		for slot in &mut active[1..active_len] {
			let (pose, w) = slot.take().unwrap();
			acc_w += w;
			let blend_w = quantize_u8((w / acc_w).clamp(0.0, 1.0));
			if blend_w > 0 {
				acc.op = rt.arena.push(PoseOp::Blend {
					kind: BlendKind::Blend,
					base: acc.op,
					target: pose.op,
					weight: blend_w,
					mask: None,
				});
				acc.events = rt.arena.merge_event_spans(acc.events, pose.events);
			}
			if w > dom_w {
				dom_w = w;
				dom_sync = pose.sync;
			}
			dur_sum += pose.duration * w;
			vel_sum += pose.avg_linear_velocity * w;
			any_loop |= pose.is_looping;
		}
		let inv = if total_w > 1e-6 { 1.0 / total_w } else { 1.0 };
		acc.duration = if blended_dur > 1e-6 { blended_dur } else { dur_sum * inv };
		acc.time_norm = pos;
		acc.avg_linear_velocity = vel_sum * inv;
		acc.sync = dom_sync;
		acc.is_looping = any_loop;
		Ok(acc)
	}

	fn eval_state_machine(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		mods: EvalMods,
		depth: u8,
	) -> Result<EvalPose> {
		let NodeDef::StateMachine {
			states,
			default_state_idx,
		} = &self.bundle.graphs[graph_idx].nodes[usize::from(node_idx)]
		else {
			bail!("expected StateMachine node at {node_idx} in graph {graph_idx}");
		};
		if states.is_empty() {
			return Ok(EvalPose::none());
		}

		let (fresh, mut sm) = {
			let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
			let NodeRuntime::StateMachine(sm) =
				g.node_mut(node_idx, || NodeRuntime::StateMachine(SmRuntime::default()))
			else {
				unreachable!();
			};
			(is_fresh(sm.last_eval_epoch, self.epoch), *sm)
		};

		let mut entering_state = false;
		let mut entered_start_offset = mods.start_offset;

		if fresh {
			let mut chosen = usize::from(*default_state_idx).min(states.len() - 1);
			for (idx, st) in states.iter().enumerate() {
				if let Some(cond) = st.entry_condition
					&& self.eval_bool(rt, graph_idx, cond, mods.exiting, depth + 1)?
				{
					chosen = idx;
					break;
				}
			}
			sm.active_state = chosen;
			sm.transition = None;
			entering_state = true;
		} else {
			if let Some(mut tr) = sm.transition {
				tr.elapsed += self.dt;
				if tr.elapsed >= tr.duration {
					sm.transition = None;
				} else {
					sm.transition = Some(tr);
				}
			}

			let active_def = &states[sm.active_state];
			let mut fired_tr = None;
			for tr_def in &active_def.transitions {
				if self.eval_bool(rt, graph_idx, tr_def.condition, mods.exiting, depth + 1)? {
					fired_tr = Some(tr_def);
					break;
				}
			}

			if let Some(tr_def) = fired_tr {
				let target_idx = usize::from(tr_def.target_state_idx);
				let NodeDef::Transition {
					duration_override,
					time_offset_override,
					duration,
					time_offset,
					transition_options_flags,
					target_sync_id,
					blend_weight_easing,
					..
				} = &self.bundle.graphs[graph_idx].nodes[usize::from(tr_def.transition_node)]
				else {
					bail!(
						"expected Transition node at {}, graph {graph_idx}",
						tr_def.transition_node
					);
				};

				let mut dur = match duration_override {
					Some(n) => self.eval_float(rt, graph_idx, *n, mods.exiting, depth + 1)?,
					None => *duration,
				}
				.max(0.0);

				let src_node = active_def.state_node;
				let src_snap = rt.graphs[graph_idx]
					.as_ref()
					.and_then(|g| g.state_ref(src_node))
					.map(|st| (st.duration, st.elapsed_time, st.time_norm, st.is_looping, st.sync));

				// Flag 4 = ClampDuration: clamp transition duration to remaining time of non-looping source state.
				if (*transition_options_flags & 4) != 0
					&& let Some((snap_dur, snap_elapsed, _, snap_loop, _)) = src_snap
					&& snap_dur > 0.0
					&& !snap_loop
				{
					dur = dur.min((snap_dur - snap_elapsed).max(0.0));
				}

				let sync_id_override = match target_sync_id {
					Some(n) => Some(self.eval_id(rt, graph_idx, *n, depth + 1)?),
					None => None,
				};
				let time_off = match time_offset_override {
					Some(n) => self.eval_float(rt, graph_idx, *n, mods.exiting, depth + 1)?,
					None => *time_offset,
				};

				// Flags 40 (8|32) = MatchSyncEventIndex, 88 (8|16|64) = MatchSourceTime | MatchSyncEventID.
				entered_start_offset = if (*transition_options_flags & 8) != 0
					&& let Some((_, _, snap_time_norm, _, snap_sync)) = src_snap
				{
					if (*transition_options_flags & 16) != 0 {
						let sync_id =
							sync_id_override.unwrap_or_else(|| snap_sync.map_or(self.syms.empty, |s| s.sync_id));
						StartOffset::MatchTimeOrSyncId {
							time_norm: snap_time_norm,
							progress: snap_sync.map_or(0.0, |s| s.progress),
							sync_id,
						}
					} else if let Some(s) = snap_sync {
						StartOffset::MatchSyncIndex {
							sync_idx: s.sync_idx,
							progress: s.progress,
							target_sync_id: sync_id_override,
						}
					} else {
						StartOffset::Normalized(snap_time_norm)
					}
				} else if time_off > 0.0 {
					StartOffset::Normalized(time_off)
				} else {
					StartOffset::None
				};

				let prev_state = sm.active_state;
				sm.active_state = target_idx;
				entering_state = true;
				if dur > 1e-6 && prev_state != target_idx {
					sm.transition = Some(ActiveTransition {
						from_state: prev_state,
						elapsed: self.dt.min(dur),
						duration: dur,
						easing: *blend_weight_easing,
					});
				} else {
					sm.transition = None;
				}
			}
		}

		let target_node = states[sm.active_state].state_node;
		let target_mods = EvalMods {
			time_scale: mods.time_scale,
			exiting: mods.exiting,
			start_offset: if entering_state {
				entered_start_offset
			} else {
				StartOffset::None
			},
			sync_pos: None,
		};
		let mut to_pose =
			self.eval_state_with_entry(rt, graph_idx, target_node, target_mods, entering_state, depth + 1)?;

		if let Some(tr) = sm.transition {
			let raw_t = if tr.duration <= 1e-6 {
				1.0
			} else {
				(tr.elapsed / tr.duration).clamp(0.0, 1.0)
			};
			let alpha = apply_easing(tr.easing, raw_t).clamp(0.0, 1.0);
			let w_u8 = quantize_u8(alpha);
			if w_u8 < 255 {
				let from_node = states[tr.from_state].state_node;
				let from_mods = EvalMods {
					time_scale: mods.time_scale,
					exiting: true,
					start_offset: StartOffset::None,
					sync_pos: None,
				};
				let from_pose = self.eval_state_with_entry(rt, graph_idx, from_node, from_mods, false, depth + 1)?;
				if let NodeDef::State { exit_events, .. } = &self.bundle.graphs[graph_idx].nodes[usize::from(from_node)]
				{
					to_pose.events = rt.arena.push_events_unique(to_pose.events, exit_events);
				}
				to_pose.events = rt.arena.merge_event_spans(to_pose.events, from_pose.events);

				let from_off = self.is_off_state(graph_idx, from_node) || from_pose.op == NO_POSE;
				let to_off = self.is_off_state(graph_idx, target_node) || to_pose.op == NO_POSE;

				match (from_off, to_off) {
					(false, false) => {
						if w_u8 > 0 {
							to_pose.op = rt.arena.push(PoseOp::Blend {
								kind: BlendKind::Blend,
								base: from_pose.op,
								target: to_pose.op,
								weight: w_u8,
								mask: None,
							});
						} else {
							to_pose.op = from_pose.op;
						}
						if from_pose.layer_weight.is_some() || to_pose.layer_weight.is_some() {
							let wf = from_pose.layer_weight.unwrap_or(1.0);
							let wt = to_pose.layer_weight.unwrap_or(1.0);
							to_pose.layer_weight = Some(wf + (wt - wf) * alpha);
						}
						to_pose.layer_bone_mask =
							blend_optional_masks(from_pose.layer_bone_mask, to_pose.layer_bone_mask, w_u8);
					}
					(true, false) => {
						let wt = to_pose.layer_weight.unwrap_or(1.0);
						to_pose.layer_weight = Some(wt * alpha);
					}
					(false, true) => {
						let wf = from_pose.layer_weight.unwrap_or(1.0);
						to_pose.op = from_pose.op;
						to_pose.layer_weight = Some(wf * (1.0 - alpha));
						to_pose.layer_bone_mask = from_pose.layer_bone_mask;
					}
					(true, true) => {
						to_pose.layer_weight = Some(0.0);
					}
				}
			}
			if tr.elapsed >= tr.duration {
				sm.transition = None;
			}
		}

		sm.last_eval_epoch = self.epoch;
		let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
		*g.node_mut(node_idx, || NodeRuntime::StateMachine(SmRuntime::default())) = NodeRuntime::StateMachine(sm);
		Ok(to_pose)
	}

	fn is_off_state(&self, graph_idx: usize, state_node: u16) -> bool {
		matches!(
			self.bundle.graphs[graph_idx].nodes[usize::from(state_node)],
			NodeDef::State { is_off_state: true, .. }
		)
	}

	fn eval_state(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		mods: EvalMods,
		depth: u8,
	) -> Result<EvalPose> {
		let fresh = rt.graphs[graph_idx]
			.as_ref()
			.and_then(|g| g.state_ref(node_idx))
			.is_none_or(|st| is_fresh(st.last_eval_epoch, self.epoch));
		self.eval_state_with_entry(rt, graph_idx, node_idx, mods, fresh, depth)
	}

	fn eval_state_with_entry(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		mods: EvalMods,
		force_fresh: bool,
		depth: u8,
	) -> Result<EvalPose> {
		let NodeDef::State {
			child,
			entry_events,
			execute_events,
			exit_events: _,
			timed_remaining_events,
			timed_elapsed_events,
			layer_weight,
			layer_bone_mask,
			is_off_state,
			use_actual_elapsed_time,
		} = &self.bundle.graphs[graph_idx].nodes[usize::from(node_idx)]
		else {
			bail!("expected State node at {node_idx} in graph {graph_idx}");
		};

		let mut pose = match child {
			Some(c) if !is_off_state => self.eval_pose(rt, graph_idx, *c, mods, depth + 1)?,
			_ => EvalPose::none(),
		};

		let (prev_actual, fresh) = {
			let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
			let NodeRuntime::State(st) = g.node_mut(node_idx, || NodeRuntime::State(StateRuntime::default())) else {
				unreachable!();
			};
			let fresh = force_fresh || is_fresh(st.last_eval_epoch, self.epoch);
			(if fresh { 0.0 } else { st.actual_elapsed_time }, fresh)
		};

		let actual_elapsed = prev_actual + self.dt;
		let state_elapsed = if *use_actual_elapsed_time || pose.duration <= 0.0 || pose.is_looping {
			actual_elapsed
		} else {
			pose.time_norm * pose.duration
		};

		let mut events = EventSpan::default();
		if fresh {
			events = rt.arena.push_events_unique(events, entry_events);
		}
		events = rt.arena.push_events_unique(events, execute_events);
		events = rt.arena.merge_event_spans(events, pose.events);

		for tev in timed_elapsed_events {
			let matched = match tev.operator {
				TimedEventOp::LessThanEqual => state_elapsed <= tev.time_seconds,
				TimedEventOp::GreaterThanEqual => state_elapsed >= tev.time_seconds,
			};
			if matched {
				events = rt.arena.push_events_unique(events, &[tev.id]);
			}
		}
		let cycle_elapsed = if pose.duration > 0.0 {
			pose.time_norm * pose.duration
		} else {
			state_elapsed
		};
		let remaining = (pose.duration - cycle_elapsed).max(0.0);
		for tev in timed_remaining_events {
			let matched = match tev.operator {
				TimedEventOp::LessThanEqual => remaining <= tev.time_seconds,
				TimedEventOp::GreaterThanEqual => remaining >= tev.time_seconds,
			};
			if matched {
				events = rt.arena.push_events_unique(events, &[tev.id]);
			}
		}

		let lw = if *is_off_state || pose.op == NO_POSE {
			0.0
		} else {
			match layer_weight {
				Some(n) => self
					.eval_float(rt, graph_idx, *n, mods.exiting, depth + 1)?
					.clamp(0.0, 1.0),
				None => pose.layer_weight.unwrap_or(1.0),
			}
		};
		let lbm = if *is_off_state || pose.op == NO_POSE {
			None
		} else {
			match layer_bone_mask {
				Some(n) => Some(self.eval_bone_mask(rt, graph_idx, *n, mods.exiting, depth + 1)?),
				None => pose.layer_bone_mask,
			}
		};

		let event_slice = rt.arena.event_slice(events);
		let node_count = self.bundle.graphs[graph_idx].nodes.len();
		let g = rt.graphs[graph_idx].get_or_insert_with(|| GraphRuntime::new(node_count));
		let NodeRuntime::State(st) = g.node_mut(node_idx, || NodeRuntime::State(StateRuntime::default())) else {
			unreachable!();
		};
		st.last_eval_epoch = self.epoch;
		st.actual_elapsed_time = actual_elapsed;
		st.elapsed_time = state_elapsed;
		st.duration = pose.duration;
		st.time_norm = pose.time_norm;
		st.is_looping = pose.is_looping;
		st.sync = pose.sync;
		st.active_events.clear();
		st.active_events.extend_from_slice(event_slice);

		pose.events = events;
		pose.layer_weight = Some(lw);
		pose.layer_bone_mask = lbm;
		Ok(pose)
	}
}

pub(super) fn quantize_u8(v: f32) -> u8 {
	libm::roundf(v.clamp(0.0, 1.0) * 255.0) as u8
}

fn blend_masks_bounded(a: &BoneMaskDag, b: &BoneMaskDag, weight: u8) -> BoneMaskDag {
	BoneMaskDag::blend(a, b, weight).unwrap_or_else(|_| if weight >= 128 { b.clone() } else { a.clone() })
}

fn blend_optional_masks(a: Option<BoneMaskDag>, b: Option<BoneMaskDag>, weight: u8) -> Option<BoneMaskDag> {
	match (a, b) {
		(None, None) => None,
		(Some(ma), Some(mb)) => Some(blend_masks_bounded(&ma, &mb, weight)),
		(Some(ma), None) => Some(ma),
		(None, Some(mb)) => Some(mb),
	}
}

fn event_crossed(prev_norm: f32, new_norm: f32, ev_start: f32, started_or_reset: bool, wrapped: bool) -> bool {
	if started_or_reset {
		ev_start >= prev_norm && ev_start <= new_norm
	} else if wrapped {
		ev_start > prev_norm || ev_start <= new_norm
	} else {
		ev_start > prev_norm && ev_start <= new_norm
	}
}

fn find_sync_snapshot(sync_events: &[SyncEventDef], time_norm: f32) -> Option<SyncSnapshot> {
	if sync_events.is_empty() {
		return None;
	}
	for (idx, ev) in sync_events.iter().enumerate() {
		let end = ev.start + ev.duration;
		let inside = if end <= 1.0 {
			time_norm >= ev.start && time_norm <= end
		} else {
			time_norm >= ev.start || time_norm <= (end - 1.0)
		};
		if inside {
			let rel = if time_norm >= ev.start {
				time_norm - ev.start
			} else {
				time_norm + 1.0 - ev.start
			};
			let progress = if ev.duration > 1e-6 {
				(rel / ev.duration).clamp(0.0, 1.0)
			} else {
				0.0
			};
			return Some(SyncSnapshot {
				sync_idx: idx,
				sync_id: ev.id,
				progress,
			});
		}
	}
	let last = sync_events.len() - 1;
	Some(SyncSnapshot {
		sync_idx: last,
		sync_id: sync_events[last].id,
		progress: 0.0,
	})
}

fn resolve_start_time_sec(clip: &ClipDef, offset: StartOffset, reverse: bool) -> f32 {
	let dur = clip.duration.max(0.0);
	let norm = match offset {
		StartOffset::None => return if reverse { dur } else { 0.0 },
		StartOffset::Normalized(t) => t.clamp(0.0, 1.0),
		StartOffset::MatchSyncIndex {
			sync_idx,
			progress,
			target_sync_id,
		} => {
			let ev = target_sync_id
				.and_then(|id| clip.sync_events.iter().find(|e| e.id == id))
				.or_else(|| clip.sync_events.get(sync_idx))
				.or_else(|| clip.sync_events.first());
			ev.map_or(0.0, |e| {
				libm::fmodf(e.start + progress.clamp(0.0, 1.0) * e.duration, 1.0)
			})
		}
		StartOffset::MatchTimeOrSyncId {
			time_norm,
			progress,
			sync_id,
		} => {
			if let Some(ev) = clip.sync_events.iter().find(|e| e.id == sync_id) {
				libm::fmodf(ev.start + progress.clamp(0.0, 1.0) * ev.duration, 1.0)
			} else {
				time_norm.clamp(0.0, 1.0)
			}
		}
	};
	norm * dur
}

fn select_parameterized_option(
	nodes: &[NodeDef],
	options: &[u16],
	option_weights: &[f32],
	param: f32,
	has_weights_set: bool,
	ignore_invalid_options: bool,
) -> usize {
	let option_count = options.len();
	if option_count <= 1 {
		return 0;
	}
	let is_valid = |i: usize| -> bool {
		!ignore_invalid_options
			|| !matches!(
				nodes.get(usize::from(options[i])),
				Some(NodeDef::Clip { clip: None, .. })
			)
	};
	if !has_weights_set {
		if !ignore_invalid_options {
			return (libm::roundf(param) as isize).clamp(0, option_count as isize - 1) as usize;
		}
		let valid_count = (0..option_count).filter(|&i| is_valid(i)).count();
		if valid_count == 0 {
			return 0;
		}
		let t = param.clamp(0.0, 1.0);
		let target_nth = (libm::floorf(t * valid_count as f32) as usize).min(valid_count - 1);
		return (0..option_count).filter(|&i| is_valid(i)).nth(target_nth).unwrap_or(0);
	}
	let weight_of = |i: usize| -> f32 {
		if !is_valid(i) {
			0.0
		} else {
			option_weights.get(i).copied().unwrap_or(1.0).max(0.0)
		}
	};
	let total: f32 = (0..option_count).map(weight_of).sum();
	if total <= 1e-6 {
		return (0..option_count).find(|&i| is_valid(i)).unwrap_or(0);
	}
	let target = param.clamp(0.0, 1.0) * total;
	let mut acc = 0.0;
	let mut last_valid = 0;
	for i in 0..option_count {
		let w = weight_of(i);
		if w <= 0.0 {
			continue;
		}
		last_valid = i;
		acc += w;
		if target <= acc {
			return i;
		}
	}
	last_valid
}

fn pick_blend1d_range(ranges: &[Blend1DRangeDef], param: f32) -> Option<Blend1DRangeDef> {
	let mut best: Option<(f32, Blend1DRangeDef)> = None;
	for &r in ranges {
		if param >= r.min && param <= r.max {
			return Some(r);
		}
		let dist = if param < r.min { r.min - param } else { param - r.max };
		if best.as_ref().is_none_or(|(bd, _)| dist < *bd) {
			best = Some((dist, r));
		}
	}
	best.map(|(_, r)| r)
}

// Computes up to 3 normalized blend weights for query point `p` inside a 2D blendspace mesh:
// 1. Triangle lookup: tests each Delaunay triangle `(a, b, c)` using 2D barycentric coordinates
//    `(u, v, w)` via cross-product ratios (`det = (b-a) x (c-a)`); if inside (`>= -1e-4`), returns 3 weights.
// 2. Hull fallback: if `p` is outside all triangles, projects `p` onto each outer hull edge `(ia, ib)`,
//    picks the closest segment, and returns the 2 endpoint weights `(1 - t, t)`.
// 3. Point fallback: if no hull exists, snaps to the single nearest sample point with weight `1.0`.
fn blend_2d_weights(
	p: [f32; 2],
	values: &[[f32; 2]],
	indices: &[u16],
	hull_indices: &[u16],
) -> ([(u16, f32); 3], usize) {
	if values.is_empty() {
		return ([(0, 0.0); 3], 0);
	}
	for &tri in indices.as_chunks::<3>().0 {
		let a = values[usize::from(tri[0])];
		let b = values[usize::from(tri[1])];
		let c = values[usize::from(tri[2])];
		let v0 = [b[0] - a[0], b[1] - a[1]];
		let v1 = [c[0] - a[0], c[1] - a[1]];
		let v2 = [p[0] - a[0], p[1] - a[1]];
		let det = v0[0] * v1[1] - v1[0] * v0[1];
		if libm::fabsf(det) <= 1e-8 {
			continue;
		}
		let v = (v2[0] * v1[1] - v1[0] * v2[1]) / det;
		let w = (v0[0] * v2[1] - v2[0] * v0[1]) / det;
		let u = 1.0 - v - w;
		if u >= -1e-4 && v >= -1e-4 && w >= -1e-4 {
			let u = u.max(0.0);
			let v = v.max(0.0);
			let w = w.max(0.0);
			let sum = u + v + w;
			let inv = if sum > 1e-6 { 1.0 / sum } else { 1.0 };
			return ([(tri[0], u * inv), (tri[1], v * inv), (tri[2], w * inv)], 3);
		}
	}

	if hull_indices.len() >= 2 {
		let mut best: Option<(f32, u16, u16, f32)> = None;
		for edge in hull_indices.windows(2) {
			let ia = edge[0];
			let ib = edge[1];
			let a = values[usize::from(ia)];
			let b = values[usize::from(ib)];
			let ab = [b[0] - a[0], b[1] - a[1]];
			let len2 = ab[0] * ab[0] + ab[1] * ab[1];
			let t = if len2 <= 1e-8 {
				0.0
			} else {
				(((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0)
			};
			let dx = p[0] - (a[0] + t * ab[0]);
			let dy = p[1] - (a[1] + t * ab[1]);
			let d2 = dx * dx + dy * dy;
			if best.as_ref().is_none_or(|(bd, ..)| d2 < *bd) {
				best = Some((d2, ia, ib, t));
			}
		}
		if let Some((_, ia, ib, t)) = best {
			if ia == ib {
				return ([(ia, 1.0), (0, 0.0), (0, 0.0)], 1);
			}
			return ([(ia, 1.0 - t), (ib, t), (0, 0.0)], 2);
		}
	}

	let mut nearest = (0u16, f32::INFINITY);
	for (i, &v) in values.iter().enumerate() {
		let d2 = (p[0] - v[0]) * (p[0] - v[0]) + (p[1] - v[1]) * (p[1] - v[1]);
		if d2 < nearest.1 {
			nearest = (i as u16, d2);
		}
	}
	([(nearest.0, 1.0), (0, 0.0), (0, 0.0)], 1)
}
