use super::ag2_eval::{
	CachedFloatRuntime, EaseRuntime, EvalEnv, EvalRt, MAX_EVAL_DEPTH, NodeRuntime, SpringRuntime, is_fresh, quantize_u8,
};
use super::recipe::BoneMaskDag;
use crate::assets::ag2::{
	CachedValueMode, ControlParamBind, EasingOp, FloatComparison, FloatCurveDef, IdComparison as Ag2IdComparison,
	NodeDef, SymbolId, TangentMode, TimeConditionOp,
};
use anyhow::{Result, bail, ensure};

impl<'a> EvalEnv<'a> {
	pub(super) fn eval_bool(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		exiting: bool,
		depth: u8,
	) -> Result<bool> {
		ensure!(depth < MAX_EVAL_DEPTH, "AG2 evaluation depth exceeded {MAX_EVAL_DEPTH}");
		let graph = &self.bundle.graphs[graph_idx];
		match &graph.nodes[usize::from(node_idx)] {
			NodeDef::ControlParameterBool => {
				let bind = graph.control_param_binds[usize::from(node_idx)];
				match bind {
					ControlParamBind::ParentControlParam(idx) => Ok(self.inputs.get_bool(idx)),
					ControlParamBind::ParentVirtualParam(idx) => {
						let vnode = self.bundle.graphs[0].virtual_param_node_indices[usize::from(idx)];
						self.eval_bool(rt, 0, vnode, false, depth + 1)
					}
				}
			}
			NodeDef::Not { input } => Ok(!self.eval_bool(rt, graph_idx, *input, exiting, depth + 1)?),
			NodeDef::And { conditions } => {
				for &cond in conditions {
					if !self.eval_bool(rt, graph_idx, cond, exiting, depth + 1)? {
						return Ok(false);
					}
				}
				Ok(true)
			}
			NodeDef::Or { conditions } => {
				for &cond in conditions {
					if self.eval_bool(rt, graph_idx, cond, exiting, depth + 1)? {
						return Ok(true);
					}
				}
				Ok(false)
			}
			NodeDef::FloatComparison {
				input,
				comparand,
				comparison,
				epsilon,
				comparison_value,
			} => {
				let a = self.eval_float(rt, graph_idx, *input, exiting, depth + 1)?;
				let b = match comparand {
					Some(c) => self.eval_float(rt, graph_idx, *c, exiting, depth + 1)?,
					None => *comparison_value,
				};
				Ok(match comparison {
					FloatComparison::GreaterThanEqual => a >= b,
					FloatComparison::LessThanEqual => a <= b,
					FloatComparison::LessThan => a < b,
					FloatComparison::GreaterThan => a > b,
					FloatComparison::NearEqual => libm::fabsf(a - b) <= *epsilon,
				})
			}
			NodeDef::FloatRangeComparison {
				min,
				max,
				input,
				inclusive,
			} => {
				let v = self.eval_float(rt, graph_idx, *input, exiting, depth + 1)?;
				Ok(if *inclusive {
					v >= *min && v <= *max
				} else {
					v > *min && v < *max
				})
			}
			NodeDef::IdComparison { input, comparison, ids } => {
				let val = self.eval_id(rt, graph_idx, *input, depth + 1)?;
				let matched = ids.contains(&val);
				Ok(match comparison {
					Ag2IdComparison::Matches => matched,
					Ag2IdComparison::DoesntMatch => !matched,
				})
			}
			NodeDef::StateCompletedCondition {
				source_state,
				transition_duration_override,
				transition_duration,
			} => {
				let dur_limit = match transition_duration_override {
					Some(n) => self.eval_float(rt, graph_idx, *n, exiting, depth + 1)?,
					None => *transition_duration,
				}
				.max(0.0);
				let Some(st) = rt.graphs[graph_idx].as_ref().and_then(|g| g.state_ref(*source_state)) else {
					return Ok(false);
				};
				if st.duration <= 0.0 {
					Ok(st.elapsed_time >= dur_limit)
				} else {
					let remaining = (st.duration - st.elapsed_time).max(0.0);
					Ok(remaining <= dur_limit)
				}
			}
			NodeDef::TimeCondition {
				source_state,
				input,
				comparand,
				operator,
			} => {
				let limit = match input {
					Some(n) => self.eval_float(rt, graph_idx, *n, exiting, depth + 1)?,
					None => *comparand,
				};
				let elapsed = rt.graphs[graph_idx]
					.as_ref()
					.and_then(|g| g.state_ref(*source_state))
					.map_or(0.0, |st| st.elapsed_time);
				Ok(match operator {
					TimeConditionOp::GreaterThan => elapsed > limit,
					TimeConditionOp::LessThanEqual => elapsed <= limit,
				})
			}
			NodeDef::GraphEventCondition {
				source_state,
				conditions,
			} => {
				let events = self.event_slice(rt, graph_idx, *source_state);
				Ok(conditions.iter().any(|c| events.contains(&c.event_id)))
			}
			NodeDef::IdEventCondition {
				source_state,
				event_ids,
			} => {
				let events = self.event_slice(rt, graph_idx, *source_state);
				Ok(event_ids.iter().any(|id| events.contains(id)))
			}
			other => bail!("AG2 node {node_idx} in graph {graph_idx} is not a bool node: {other:?}"),
		}
	}

	fn event_slice<'r>(&self, rt: &'r EvalRt<'_>, graph_idx: usize, source_state: Option<u16>) -> &'r [SymbolId] {
		let Some(g) = rt.graphs[graph_idx].as_ref() else {
			return &[];
		};
		match source_state {
			Some(state_node) => g
				.state_ref(state_node)
				.filter(|st| st.last_eval_epoch == self.epoch || !is_fresh(st.last_eval_epoch, self.epoch))
				.map_or(&[], |st| st.active_events.as_slice()),
			None => {
				if g.last_step_epoch == self.epoch || !is_fresh(g.last_step_epoch, self.epoch) {
					g.prev_graph_events.as_slice()
				} else {
					&[]
				}
			}
		}
	}

	pub(super) fn eval_float(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		exiting: bool,
		depth: u8,
	) -> Result<f32> {
		ensure!(depth < MAX_EVAL_DEPTH, "AG2 evaluation depth exceeded {MAX_EVAL_DEPTH}");
		let graph = &self.bundle.graphs[graph_idx];
		match &graph.nodes[usize::from(node_idx)] {
			NodeDef::ConstFloat { value } => Ok(*value),
			NodeDef::ControlParameterFloat => {
				let bind = graph.control_param_binds[usize::from(node_idx)];
				match bind {
					ControlParamBind::ParentControlParam(idx) => Ok(self.inputs.get_float(idx)),
					ControlParamBind::ParentVirtualParam(idx) => {
						let vnode = self.bundle.graphs[0].virtual_param_node_indices[usize::from(idx)];
						self.eval_float(rt, 0, vnode, false, depth + 1)
					}
				}
			}
			NodeDef::FloatRemap {
				input,
				input_begin,
				input_end,
				output_begin,
				output_end,
			} => {
				let v = self.eval_float(rt, graph_idx, *input, exiting, depth + 1)?;
				let span = *input_end - *input_begin;
				let t = if libm::fabsf(span) < 1e-6 {
					0.0
				} else {
					((v - *input_begin) / span).clamp(0.0, 1.0)
				};
				Ok(*output_begin + (*output_end - *output_begin) * t)
			}
			NodeDef::FloatSwitch {
				switch_node,
				true_node,
				false_node,
			} => {
				if self.eval_bool(rt, graph_idx, *switch_node, exiting, depth + 1)? {
					self.eval_float(rt, graph_idx, *true_node, exiting, depth + 1)
				} else {
					self.eval_float(rt, graph_idx, *false_node, exiting, depth + 1)
				}
			}
			NodeDef::FloatCurve { input, curve } => {
				let x = self.eval_float(rt, graph_idx, *input, exiting, depth + 1)?;
				Ok(eval_float_curve(curve, x))
			}
			NodeDef::IdToFloat {
				input,
				default_value,
				ids,
				values,
			} => {
				let id = self.eval_id(rt, graph_idx, *input, depth + 1)?;
				Ok(ids
					.iter()
					.position(|&candidate| candidate == id)
					.and_then(|i| values.get(i).copied())
					.unwrap_or(*default_value))
			}
			NodeDef::FloatEase {
				ease_time,
				start_value,
				input,
				easing_op,
				use_start_value,
			} => {
				if let NodeRuntime::Ease(ease) = rt
					.ensure_graph(self.bundle, graph_idx, self.epoch)
					.node_mut(node_idx, || NodeRuntime::Ease(EaseRuntime::default()))
					&& ease.last_eval_epoch == self.epoch
				{
					return Ok(ease.cur);
				}

				let target = self.eval_float(rt, graph_idx, *input, exiting, depth + 1)?;
				let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
				let NodeRuntime::Ease(ease) = g.node_mut(node_idx, || NodeRuntime::Ease(EaseRuntime::default())) else {
					unreachable!();
				};

				if is_fresh(ease.last_eval_epoch, self.epoch) {
					if *use_start_value && *ease_time > 1e-6 {
						ease.from = *start_value;
						ease.to = target;
						ease.elapsed = self.dt.min(*ease_time);
						let t = (ease.elapsed / *ease_time).clamp(0.0, 1.0);
						ease.cur = ease.from + (ease.to - ease.from) * apply_easing(*easing_op, t);
					} else {
						ease.from = target;
						ease.to = target;
						ease.elapsed = *ease_time;
						ease.cur = target;
					}
				} else {
					if libm::fabsf(target - ease.to) > 1e-6 {
						ease.from = ease.cur;
						ease.to = target;
						ease.elapsed = 0.0;
					}
					if *ease_time <= 1e-6 {
						ease.cur = ease.to;
						ease.elapsed = 0.0;
					} else {
						ease.elapsed = (ease.elapsed + self.dt).min(*ease_time);
						let t = (ease.elapsed / *ease_time).clamp(0.0, 1.0);
						ease.cur = ease.from + (ease.to - ease.from) * apply_easing(*easing_op, t);
					}
				}
				ease.last_eval_epoch = self.epoch;
				Ok(ease.cur)
			}
			NodeDef::FloatSpring {
				start_value,
				hertz,
				damping_ratio,
				input,
				use_start_value,
			} => {
				if let NodeRuntime::Spring(sp) = rt
					.ensure_graph(self.bundle, graph_idx, self.epoch)
					.node_mut(node_idx, || NodeRuntime::Spring(SpringRuntime::default()))
					&& sp.last_eval_epoch == self.epoch
				{
					return Ok(sp.value);
				}

				let target = self.eval_float(rt, graph_idx, *input, exiting, depth + 1)?;
				let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
				let NodeRuntime::Spring(sp) = g.node_mut(node_idx, || NodeRuntime::Spring(SpringRuntime::default()))
				else {
					unreachable!();
				};

				if is_fresh(sp.last_eval_epoch, self.epoch) {
					sp.value = if *use_start_value { *start_value } else { target };
					sp.velocity = 0.0;
				}
				step_damped_spring(&mut sp.value, &mut sp.velocity, target, *hertz, *damping_ratio, self.dt);
				sp.last_eval_epoch = self.epoch;
				Ok(sp.value)
			}
			NodeDef::CachedFloat { input, mode } => {
				let (fresh, already_evaled, cached_val) = {
					let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
					let NodeRuntime::CachedFloat(cf) =
						g.node_mut(node_idx, || NodeRuntime::CachedFloat(CachedFloatRuntime::default()))
					else {
						unreachable!();
					};
					(
						is_fresh(cf.last_eval_epoch, self.epoch),
						cf.last_eval_epoch == self.epoch,
						cf.value,
					)
				};
				if already_evaled {
					return Ok(cached_val);
				}

				let out = match mode {
					CachedValueMode::OnEntry => {
						if fresh {
							self.eval_float(rt, graph_idx, *input, exiting, depth + 1)?
						} else {
							cached_val
						}
					}
					CachedValueMode::OnExit => {
						if !fresh && exiting {
							cached_val
						} else {
							self.eval_float(rt, graph_idx, *input, exiting, depth + 1)?
						}
					}
				};
				let g = rt.ensure_graph(self.bundle, graph_idx, self.epoch);
				let NodeRuntime::CachedFloat(cf) =
					g.node_mut(node_idx, || NodeRuntime::CachedFloat(CachedFloatRuntime::default()))
				else {
					unreachable!();
				};
				cf.value = out;
				cf.last_eval_epoch = self.epoch;
				Ok(out)
			}
			other => bail!("AG2 node {node_idx} in graph {graph_idx} is not a float node: {other:?}"),
		}
	}

	pub(super) fn eval_id(&self, rt: &mut EvalRt<'_>, graph_idx: usize, node_idx: u16, depth: u8) -> Result<SymbolId> {
		ensure!(depth < MAX_EVAL_DEPTH, "AG2 evaluation depth exceeded {MAX_EVAL_DEPTH}");
		let graph = &self.bundle.graphs[graph_idx];
		match &graph.nodes[usize::from(node_idx)] {
			NodeDef::ConstId { value } => Ok(*value),
			NodeDef::ControlParameterId => {
				let bind = graph.control_param_binds[usize::from(node_idx)];
				match bind {
					ControlParamBind::ParentControlParam(idx) => Ok(self.inputs.get_id(idx, self.syms.empty)),
					ControlParamBind::ParentVirtualParam(idx) => {
						let vnode = self.bundle.graphs[0].virtual_param_node_indices[usize::from(idx)];
						self.eval_id(rt, 0, vnode, depth + 1)
					}
				}
			}
			NodeDef::CurrentSyncEventId { source_state } => Ok(rt.graphs[graph_idx]
				.as_ref()
				.and_then(|g| g.state_ref(*source_state))
				.and_then(|st| st.sync)
				.map_or(self.syms.empty, |s| s.sync_id)),
			other => bail!("AG2 node {node_idx} in graph {graph_idx} is not an id node: {other:?}"),
		}
	}

	pub(super) fn eval_bone_mask(
		&self,
		rt: &mut EvalRt<'_>,
		graph_idx: usize,
		node_idx: u16,
		exiting: bool,
		depth: u8,
	) -> Result<BoneMaskDag> {
		ensure!(depth < MAX_EVAL_DEPTH, "AG2 evaluation depth exceeded {MAX_EVAL_DEPTH}");
		let graph = &self.bundle.graphs[graph_idx];
		match &graph.nodes[usize::from(node_idx)] {
			NodeDef::BoneMask { mask_idx } => BoneMaskDag::named(*mask_idx),
			NodeDef::ControlParameterTarget => {
				let bind = graph.control_param_binds[usize::from(node_idx)];
				if let ControlParamBind::ParentVirtualParam(idx) = bind {
					let vnode = self.bundle.graphs[0].virtual_param_node_indices[usize::from(idx)];
					self.eval_bone_mask(rt, 0, vnode, exiting, depth + 1)
				} else {
					Ok(BoneMaskDag::constant(255))
				}
			}
			NodeDef::BoneMaskBlend {
				source_mask,
				target_mask,
				blend_weight,
			} => {
				let a = self.eval_bone_mask(rt, graph_idx, *source_mask, exiting, depth + 1)?;
				let b = self.eval_bone_mask(rt, graph_idx, *target_mask, exiting, depth + 1)?;
				let w = self
					.eval_float(rt, graph_idx, *blend_weight, exiting, depth + 1)?
					.clamp(0.0, 1.0);
				BoneMaskDag::blend(&a, &b, quantize_u8(w))
			}
			NodeDef::BoneMaskSwitch {
				switch_node,
				true_node,
				false_node,
				..
			} => {
				let cond = self.eval_bool(rt, graph_idx, *switch_node, exiting, depth + 1)?;
				let desired_node = if cond { *true_node } else { *false_node };
				self.eval_bone_mask(rt, graph_idx, desired_node, exiting, depth + 1)
			}
			NodeDef::BoneMaskSelector {
				default_mask,
				param,
				mask_nodes,
				param_values,
				..
			} => {
				let val = self.eval_id(rt, graph_idx, *param, depth + 1)?;
				let desired_node = match param_values.iter().position(|&id| id == val) {
					Some(i) => mask_nodes[i],
					None => *default_mask,
				};
				self.eval_bone_mask(rt, graph_idx, desired_node, exiting, depth + 1)
			}
			other => bail!("AG2 node {node_idx} in graph {graph_idx} is not a bone mask node: {other:?}"),
		}
	}
}

pub(super) fn apply_easing(op: EasingOp, t: f32) -> f32 {
	let t = t.clamp(0.0, 1.0);
	match op {
		EasingOp::Linear => t,
		EasingOp::OutQuad => {
			let u = 1.0 - t;
			1.0 - u * u
		}
		EasingOp::OutQuart => {
			let u = 1.0 - t;
			let u2 = u * u;
			1.0 - u2 * u2
		}
		EasingOp::OutQuint => {
			let u = 1.0 - t;
			let u2 = u * u;
			1.0 - u2 * u2 * u
		}
		EasingOp::OutSine => libm::sinf(t * core::f32::consts::FRAC_PI_2),
		EasingOp::InOutSine => 0.5 * (1.0 - libm::cosf(t * core::f32::consts::PI)),
	}
}

// Evaluates a Valve `CPiecewiseCurve` (sorted `(x, y)` knots with per-side tangent modes):
// clamps `raw_x` to the curve domain, finds the enclosing segment `[k0, k1]`, then interpolates
// either linearly (when both sides are `Linear`) or with a cubic Hermite spline (`h00..h11`),
// clamping the result to `[domain_min[1], domain_max[1]]`.
fn eval_float_curve(curve: &FloatCurveDef, raw_x: f32) -> f32 {
	if curve.spline.is_empty() {
		return 0.0;
	}
	let x = raw_x.clamp(curve.domain_min[0], curve.domain_max[0]);
	let first = curve.spline[0];
	if x <= first.x {
		return first.y.clamp(curve.domain_min[1], curve.domain_max[1]);
	}
	let last = curve.spline[curve.spline.len() - 1];
	if x >= last.x {
		return last.y.clamp(curve.domain_min[1], curve.domain_max[1]);
	}
	let mut seg = 0usize;
	for i in 0..curve.spline.len() - 1 {
		if x <= curve.spline[i + 1].x {
			seg = i;
			break;
		}
	}
	let k0 = curve.spline[seg];
	let k1 = curve.spline[seg + 1];
	let dx = k1.x - k0.x;
	if dx <= 1e-6 {
		return k0.y.clamp(curve.domain_min[1], curve.domain_max[1]);
	}
	let u = ((x - k0.x) / dx).clamp(0.0, 1.0);
	let y = if k0.outgoing_tangent == TangentMode::Linear && k1.incoming_tangent == TangentMode::Linear {
		k0.y + (k1.y - k0.y) * u
	} else {
		let m0 = if k0.outgoing_tangent == TangentMode::Linear {
			k1.y - k0.y
		} else {
			k0.slope_outgoing * dx
		};
		let m1 = if k1.incoming_tangent == TangentMode::Linear {
			k1.y - k0.y
		} else {
			k1.slope_incoming * dx
		};
		let u2 = u * u;
		let u3 = u2 * u;
		let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
		let h10 = u3 - 2.0 * u2 + u;
		let h01 = -2.0 * u3 + 3.0 * u2;
		let h11 = u3 - u2;
		h00 * k0.y + h10 * m0 + h01 * k1.y + h11 * m1
	};
	y.clamp(curve.domain_min[1], curve.domain_max[1])
}

// Closed-form analytical step of a 1D damped harmonic oscillator (`y'' + 2*zeta*omega*y' + omega^2*y = 0`)
// toward `target`, where `omega = 2*pi*hertz` is the angular frequency and `zeta = damping_ratio`:
// - `zeta < 1`: underdamped (decaying oscillation at damped frequency `wd`)
// - `zeta ~= 1`: critically damped (fastest non-oscillating convergence)
// - `zeta > 1`: overdamped (two real exponential roots `r1, r2`)
fn step_damped_spring(value: &mut f32, velocity: &mut f32, target: f32, hertz: f32, damping_ratio: f32, dt: f32) {
	let omega = 2.0 * core::f32::consts::PI * hertz.max(0.0);
	if omega <= 1e-6 || dt <= 0.0 {
		return;
	}
	let zeta = damping_ratio.max(0.0);
	let y0 = *value - target;
	let v0 = *velocity;
	let (y1, v1) = if zeta < 1.0 - 1e-4 {
		let wd = omega * libm::sqrtf(1.0 - zeta * zeta);
		let decay = libm::expf(-zeta * omega * dt);
		let c1 = y0;
		let c2 = (v0 + zeta * omega * y0) / wd;
		let cos = libm::cosf(wd * dt);
		let sin = libm::sinf(wd * dt);
		(
			decay * (c1 * cos + c2 * sin),
			decay * ((c2 * wd - zeta * omega * c1) * cos - (c1 * wd + zeta * omega * c2) * sin),
		)
	} else if zeta <= 1.0 + 1e-4 {
		let decay = libm::expf(-omega * dt);
		let c1 = y0;
		let c2 = v0 + omega * y0;
		(decay * (c1 + c2 * dt), decay * (c2 - omega * (c1 + c2 * dt)))
	} else {
		let gamma = omega * libm::sqrtf(zeta * zeta - 1.0);
		let r1 = -omega * zeta + gamma;
		let r2 = -omega * zeta - gamma;
		let c1 = (v0 - r2 * y0) / (2.0 * gamma);
		let c2 = (r1 * y0 - v0) / (2.0 * gamma);
		let e1 = libm::expf(r1 * dt);
		let e2 = libm::expf(r2 * dt);
		(c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
	};
	*value = target + y1;
	*velocity = v1;
}
