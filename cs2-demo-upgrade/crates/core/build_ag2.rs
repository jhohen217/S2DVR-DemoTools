use crate::build_ag2_types::{ClipEventJson, ClipJson, FloatCurveJson, GraphJson, NodeJson};
use crate::{
	AG2_14155, BONE_MASKS_14155, CLIPS_14155, GRAPHS_14155, read_json, write_bool, write_f32, write_node_idx,
	write_opt_u16, write_snappy, write_str, write_u8, write_u16, write_u32,
};
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

struct SymbolInterner {
	list: Vec<String>,
	map: HashMap<String, u16>,
}

impl SymbolInterner {
	fn new() -> Self {
		let mut map = HashMap::new();
		map.insert(String::new(), 0);
		Self {
			list: vec![String::new()],
			map,
		}
	}

	fn intern(&mut self, s: &str) -> Result<u16> {
		if let Some(&id) = self.map.get(s) {
			return Ok(id);
		}
		let id = u16::try_from(self.list.len()).context("AG2 symbol table exceeds u16")?;
		self.list.push(s.to_owned());
		self.map.insert(s.to_owned(), id);
		Ok(id)
	}
}

fn tangent_tag(s: &str) -> Result<u8> {
	match s {
		"CURVE_TANGENT_LINEAR" => Ok(0),
		"CURVE_TANGENT_FREE" => Ok(1),
		"CURVE_TANGENT_SPLINE" => Ok(2),
		other => bail!("unknown AG2 tangent mode {other:?}"),
	}
}

fn easing_tag(s: &str) -> Result<u8> {
	match s {
		"Linear" => Ok(0),
		"OutQuart" => Ok(1),
		"OutSine" => Ok(2),
		"OutQuint" => Ok(3),
		"OutQuad" => Ok(4),
		"InOutSine" => Ok(5),
		other => bail!("unknown AG2 easing op {other:?}"),
	}
}

fn write_float_curve(out: &mut Vec<u8>, curve: &FloatCurveJson) -> Result<()> {
	ensure!(
		curve.spline.len() == curve.tangents.len(),
		"AG2 float curve spline/tangents length mismatch"
	);
	write_f32(out, curve.domain_mins[0]);
	write_f32(out, curve.domain_mins[1]);
	write_f32(out, curve.domain_maxs[0]);
	write_f32(out, curve.domain_maxs[1]);
	write_u32(
		out,
		u32::try_from(curve.spline.len()).context("curve spline exceeds u32")?,
	);
	for (knot, tangent) in curve.spline.iter().zip(&curve.tangents) {
		write_f32(out, knot.x);
		write_f32(out, knot.y);
		write_f32(out, knot.slope_incoming);
		write_f32(out, knot.slope_outgoing);
		write_u8(out, tangent_tag(&tangent.incoming)?);
		write_u8(out, tangent_tag(&tangent.outgoing)?);
	}
	Ok(())
}

fn write_sym(out: &mut Vec<u8>, interner: &mut SymbolInterner, s: &str) -> Result<()> {
	write_u16(out, interner.intern(s)?);
	Ok(())
}

fn write_sym_list(out: &mut Vec<u8>, interner: &mut SymbolInterner, list: &[String]) -> Result<()> {
	write_u32(out, u32::try_from(list.len()).context("symbol list exceeds u32")?);
	for item in list {
		write_sym(out, interner, item)?;
	}
	Ok(())
}

fn write_node_idx_list(out: &mut Vec<u8>, list: &[i32], node_count: usize, ctx: &str) -> Result<()> {
	write_u32(out, u32::try_from(list.len()).context("node list exceeds u32")?);
	for &idx in list {
		write_node_idx(out, idx, node_count, ctx)?;
	}
	Ok(())
}

pub(crate) fn pack_14155_ag2(data_dir: &Path, out_dir: &Path, worldmodel_resources: &[String]) -> Result<()> {
	let bone_masks: Vec<String> = read_json(data_dir, BONE_MASKS_14155)?;
	let clips: BTreeMap<String, ClipJson> = read_json(data_dir, CLIPS_14155)?;
	let graphs: BTreeMap<String, GraphJson> = read_json(data_dir, GRAPHS_14155)?;

	let res_map: HashMap<&str, u16> = worldmodel_resources
		.iter()
		.enumerate()
		.map(|(i, s)| (s.as_str(), u16::try_from(i).expect("resource count exceeds u16")))
		.collect();
	let mask_map: HashMap<&str, u8> = bone_masks
		.iter()
		.enumerate()
		.map(|(i, s)| (s.as_str(), u8::try_from(i).expect("bone mask count exceeds u8")))
		.collect();

	const ROOT_GRAPH_KEY: &str = "animation/graphs/worldmodel/worldmodel.vnmgraph";
	let root_graph = graphs
		.get(ROOT_GRAPH_KEY)
		.with_context(|| format!("missing root graph {ROOT_GRAPH_KEY}"))?;

	let mut live_graph_names = Vec::with_capacity(1 + root_graph.referenced_graph_slots.len());
	live_graph_names.push(ROOT_GRAPH_KEY.to_owned());
	for (slot_idx, slot) in root_graph.referenced_graph_slots.iter().enumerate() {
		let target_name = root_graph.resources.get(slot.data_slot_idx).with_context(|| {
			format!(
				"root graph ref slot {slot_idx} dataSlotIdx {} out of range",
				slot.data_slot_idx
			)
		})?;
		ensure!(
			graphs.contains_key(target_name),
			"referenced graph {target_name:?} missing from {GRAPHS_14155}.json"
		);
		live_graph_names.push(target_name.clone());
	}

	// Collect all clips referenced by live graphs in deterministic worldmodelGraphResources order.
	let mut referenced_clips: BTreeMap<u16, &str> = BTreeMap::new();
	for gname in &live_graph_names {
		let g = &graphs[gname];
		for node in &g.nodes {
			let slot_idx = match node {
				NodeJson::Clip { data_slot_idx, .. } | NodeJson::AnimationPose { data_slot_idx, .. } => *data_slot_idx,
				_ => continue,
			};
			if slot_idx == -1 {
				continue;
			}
			let slot = usize::try_from(slot_idx)
				.with_context(|| format!("{gname} node {} invalid dataSlotIdx {slot_idx}", node.node_idx()))?;
			let clip_path = g
				.resources
				.get(slot)
				.with_context(|| format!("{gname} node {} dataSlotIdx {slot} out of range", node.node_idx()))?;
			let &resource_idx = res_map
				.get(clip_path.as_str())
				.with_context(|| format!("{gname}: clip {clip_path:?} missing from worldmodelGraphResources"))?;
			ensure!(
				clips.contains_key(clip_path),
				"{gname}: clip {clip_path:?} missing from {CLIPS_14155}.json"
			);
			referenced_clips.insert(resource_idx, clip_path.as_str());
		}
	}

	let clip_idx_by_path: HashMap<&str, u16> = referenced_clips
		.values()
		.enumerate()
		.map(|(i, &path)| (path, u16::try_from(i).expect("clip count exceeds u16")))
		.collect();

	let root_ctrl_map: HashMap<&str, u8> = root_graph
		.control_parameter_ids
		.iter()
		.enumerate()
		.map(|(i, s)| (s.as_str(), u8::try_from(i).expect("control param count exceeds u8")))
		.collect();
	let root_virt_map: HashMap<&str, u8> = root_graph
		.virtual_parameter_ids
		.iter()
		.enumerate()
		.map(|(i, s)| (s.as_str(), u8::try_from(i).expect("virtual param count exceeds u8")))
		.collect();

	let mut interner = SymbolInterner::new();
	let mut body = Vec::new();

	write_u32(&mut body, u32::try_from(bone_masks.len())?);
	for mask in &bone_masks {
		write_sym(&mut body, &mut interner, mask)?;
	}

	write_u32(&mut body, u32::try_from(referenced_clips.len())?);
	for (&resource_idx, &clip_path) in &referenced_clips {
		let clip = &clips[clip_path];
		write_u16(&mut body, resource_idx);
		write_u32(&mut body, clip.num_frames);
		write_f32(&mut body, clip.duration);
		write_f32(&mut body, clip.root_motion.avg_linear_velocity);

		write_u32(&mut body, u32::try_from(clip.sync_track.sync_events.len())?);
		for ev in &clip.sync_track.sync_events {
			write_sym(&mut body, &mut interner, &ev.id)?;
			write_f32(&mut body, ev.start_time.value);
			write_f32(&mut body, ev.duration.value);
		}

		let mut id_events = Vec::new();
		let mut particle_events = Vec::new();
		for ev in &clip.events {
			match ev {
				ClipEventJson::Id { .. } => id_events.push(ev),
				ClipEventJson::OrientationWarp {} | ClipEventJson::FloatCurve {} => {}
				ClipEventJson::Particle { .. } => particle_events.push(ev),
			}
		}

		write_u32(&mut body, u32::try_from(id_events.len())?);
		for ev in id_events {
			if let ClipEventJson::Id {
				start_time,
				duration,
				id,
			} = ev
			{
				write_sym(&mut body, &mut interner, id)?;
				write_f32(&mut body, start_time.value);
				write_f32(&mut body, duration.value);
			}
		}

		write_u32(&mut body, u32::try_from(particle_events.len())?);
		for ev in particle_events {
			if let ClipEventJson::Particle {
				start_time,
				relevance,
				event_type,
				target,
				particle_system,
				tags,
				attachment_point_0,
				config,
			} = ev
			{
				write_f32(&mut body, start_time.value);
				ensure!(
					relevance == "ClientAndServer",
					"unknown particle relevance {relevance:?}"
				);
				write_u8(
					&mut body,
					match event_type.as_str() {
						"Create_CFG" => 0,
						"Create" => 1,
						other => bail!("unknown particle type {other:?}"),
					},
				);
				ensure!(target == "Weapon", "unknown particle target {target:?}");
				write_sym(&mut body, &mut interner, particle_system)?;
				write_sym(&mut body, &mut interner, tags)?;
				write_sym(&mut body, &mut interner, attachment_point_0)?;
				write_sym(&mut body, &mut interner, config)?;
			}
		}
	}

	write_sym_list(&mut body, &mut interner, &root_graph.control_parameter_ids)?;

	write_u32(&mut body, u32::try_from(live_graph_names.len())?);
	for (graph_idx, gname) in live_graph_names.iter().enumerate() {
		let g = &graphs[gname];
		let node_count = g.nodes.len();
		ensure!(
			node_count < u16::MAX as usize,
			"graph {gname} exceeds u16 node index limit"
		);
		ensure!(
			g.control_parameter_ids.len() <= node_count,
			"graph {gname} control_parameter_ids length {} exceeds node count {node_count}",
			g.control_parameter_ids.len()
		);
		for (param_idx, param_node) in g.nodes[..g.control_parameter_ids.len()].iter().enumerate() {
			ensure!(
				matches!(
					param_node,
					NodeJson::ControlParameterBool { .. }
						| NodeJson::ControlParameterFloat { .. }
						| NodeJson::ControlParameterId { .. }
						| NodeJson::ControlParameterTarget { .. }
				),
				"graph {gname} node {param_idx} is not a control parameter"
			);
		}
		write_sym(&mut body, &mut interner, gname)?;
		write_node_idx(&mut body, g.root_node_idx, node_count, gname)?;

		write_u32(&mut body, u32::try_from(g.control_parameter_ids.len())?);
		for param_id in &g.control_parameter_ids {
			if let Some(&idx) = root_ctrl_map.get(param_id.as_str()) {
				write_u8(&mut body, 0);
				write_u8(&mut body, idx);
			} else if let Some(&idx) = root_virt_map.get(param_id.as_str()) {
				write_u8(&mut body, 1);
				write_u8(&mut body, idx);
			} else {
				bail!("graph {gname}: unmapped control parameter {param_id:?}");
			}
		}

		write_node_idx_list(
			&mut body,
			&g.virtual_parameter_node_indices,
			node_count,
			&format!("{gname}.virtualParameterNodeIndices"),
		)?;

		if graph_idx == 0 {
			for (slot_idx, slot) in g.referenced_graph_slots.iter().enumerate() {
				ensure!(
					matches!(
						g.nodes.get(usize::try_from(slot.node_idx).unwrap_or(usize::MAX)),
						Some(NodeJson::ReferencedGraph { referenced_graph_idx, .. }) if *referenced_graph_idx == slot_idx
					),
					"root graph slot {slot_idx} node {} mismatch",
					slot.node_idx
				);
			}
		} else {
			ensure!(
				g.referenced_graph_slots.is_empty(),
				"subgraph {gname} unexpectedly has referencedGraphSlots"
			);
		}

		write_u32(&mut body, u32::try_from(node_count)?);
		for (expected_idx, node) in g.nodes.iter().enumerate() {
			ensure!(
				node.node_idx() == expected_idx,
				"{gname} node at {expected_idx} has m_nNodeIdx {}",
				node.node_idx()
			);
			let ctx = format!("{gname}[{expected_idx}]");
			match node {
				NodeJson::AimCs {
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
					..
				} => {
					write_u8(&mut body, 0);
					for &i in &[
						*child,
						*vertical_angle,
						*horizontal_angle,
						*weapon_category,
						*weapon_type,
						*weapon_action,
						*weapon_drop,
						*is_defusing,
						*crouch_weight,
					] {
						write_node_idx(&mut body, i, node_count, &ctx)?;
					}
					write_f32(&mut body, *hand_ik_blend_in_time);
					write_f32(&mut body, *action_blend_time);
					write_f32(&mut body, *planting_blend_time);
				}
				NodeJson::And { conditions, .. } => {
					write_u8(&mut body, 1);
					write_node_idx_list(&mut body, conditions, node_count, &ctx)?;
				}
				NodeJson::AnimationPose {
					pose_time,
					data_slot_idx,
					input_time_remap_range,
					user_specified_time,
					use_frames_as_input,
					..
				} => {
					write_u8(&mut body, 2);
					write_opt_u16(&mut body, *pose_time, node_count, &ctx)?;
					let slot = usize::try_from(*data_slot_idx).context("AnimationPose negative slot")?;
					let clip_path = &g.resources[slot];
					write_u16(&mut body, clip_idx_by_path[clip_path.as_str()]);
					write_f32(&mut body, input_time_remap_range.min);
					write_f32(&mut body, input_time_remap_range.max);
					write_f32(&mut body, *user_specified_time);
					write_bool(&mut body, *use_frames_as_input);
				}
				NodeJson::Blend1D {
					sources,
					input_param,
					allow_looping,
					parameterization,
					..
				} => {
					write_u8(&mut body, 3);
					write_node_idx_list(&mut body, sources, node_count, &ctx)?;
					write_node_idx(&mut body, *input_param, node_count, &ctx)?;
					write_bool(&mut body, *allow_looping);
					write_u32(&mut body, u32::try_from(parameterization.blend_ranges.len())?);
					for r in &parameterization.blend_ranges {
						ensure!(
							r.input_idx_0 < sources.len() && r.input_idx_1 < sources.len(),
							"{ctx}: blend1d input_idx out of range"
						);
						write_u16(&mut body, u16::try_from(r.input_idx_0)?);
						write_u16(&mut body, u16::try_from(r.input_idx_1)?);
						write_f32(&mut body, r.value_range.min);
						write_f32(&mut body, r.value_range.max);
					}
					write_f32(&mut body, parameterization.parameter_range.min);
					write_f32(&mut body, parameterization.parameter_range.max);
				}
				NodeJson::Blend2D {
					sources,
					values,
					indices,
					hull_indices,
					input_param_0,
					input_param_1,
					allow_looping,
					..
				} => {
					write_u8(&mut body, 4);
					ensure!(sources.len() == values.len(), "{ctx}: blend2d sources/values mismatch");
					write_node_idx_list(&mut body, sources, node_count, &ctx)?;
					write_u32(&mut body, u32::try_from(values.len())?);
					for v in values {
						write_f32(&mut body, v[0]);
						write_f32(&mut body, v[1]);
					}
					for list in [indices, hull_indices] {
						write_u32(&mut body, u32::try_from(list.len())?);
						for &idx in list {
							ensure!(idx < sources.len(), "{ctx}: blend2d index {idx} out of range");
							write_u16(&mut body, u16::try_from(idx)?);
						}
					}
					write_node_idx(&mut body, *input_param_0, node_count, &ctx)?;
					write_node_idx(&mut body, *input_param_1, node_count, &ctx)?;
					write_bool(&mut body, *allow_looping);
				}
				NodeJson::BoneMaskBlend {
					source_mask,
					target_mask,
					blend_weight,
					..
				} => {
					write_u8(&mut body, 5);
					write_node_idx(&mut body, *source_mask, node_count, &ctx)?;
					write_node_idx(&mut body, *target_mask, node_count, &ctx)?;
					write_node_idx(&mut body, *blend_weight, node_count, &ctx)?;
				}
				NodeJson::BoneMask { bone_mask_id, .. } => {
					write_u8(&mut body, 6);
					let &mask_idx = mask_map
						.get(bone_mask_id.as_str())
						.with_context(|| format!("{ctx}: unknown bone mask {bone_mask_id:?}"))?;
					write_u8(&mut body, mask_idx);
				}
				NodeJson::BoneMaskSelector {
					default_mask,
					param,
					switch_dynamically,
					mask_nodes,
					param_values,
					blend_time,
					..
				} => {
					write_u8(&mut body, 7);
					ensure!(mask_nodes.len() == param_values.len(), "{ctx}: mask selector mismatch");
					write_node_idx(&mut body, *default_mask, node_count, &ctx)?;
					write_node_idx(&mut body, *param, node_count, &ctx)?;
					write_bool(&mut body, *switch_dynamically);
					write_node_idx_list(&mut body, mask_nodes, node_count, &ctx)?;
					write_sym_list(&mut body, &mut interner, param_values)?;
					write_f32(&mut body, *blend_time);
				}
				NodeJson::BoneMaskSwitch {
					switch_node,
					true_node,
					false_node,
					blend_time,
					switch_dynamically,
					..
				} => {
					write_u8(&mut body, 8);
					write_node_idx(&mut body, *switch_node, node_count, &ctx)?;
					write_node_idx(&mut body, *true_node, node_count, &ctx)?;
					write_node_idx(&mut body, *false_node, node_count, &ctx)?;
					write_f32(&mut body, *blend_time);
					write_bool(&mut body, *switch_dynamically);
				}
				NodeJson::CachedFloat { input, mode, .. } => {
					write_u8(&mut body, 9);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_u8(
						&mut body,
						match mode.as_str() {
							"OnEntry" => 0,
							"OnExit" => 1,
							other => bail!("{ctx}: unknown cached float mode {other:?}"),
						},
					);
				}
				NodeJson::Clip {
					play_in_reverse,
					reset_time,
					allow_looping,
					data_slot_idx,
					graph_events,
					speed_multiplier,
					..
				} => {
					write_u8(&mut body, 10);
					write_opt_u16(&mut body, *play_in_reverse, node_count, &ctx)?;
					write_opt_u16(&mut body, *reset_time, node_count, &ctx)?;
					write_bool(&mut body, *allow_looping);
					if *data_slot_idx == -1 {
						write_u16(&mut body, u16::MAX);
					} else {
						let slot = usize::try_from(*data_slot_idx).context("Clip negative slot")?;
						let clip_path = &g.resources[slot];
						write_u16(&mut body, clip_idx_by_path[clip_path.as_str()]);
					}
					write_sym_list(&mut body, &mut interner, graph_events)?;
					write_f32(&mut body, *speed_multiplier);
				}
				NodeJson::ClipSelector {
					options, conditions, ..
				} => {
					write_u8(&mut body, 11);
					ensure!(options.len() == conditions.len(), "{ctx}: selector len mismatch");
					write_node_idx_list(&mut body, options, node_count, &ctx)?;
					write_node_idx_list(&mut body, conditions, node_count, &ctx)?;
				}
				NodeJson::ConstFloat { value, .. } => {
					write_u8(&mut body, 12);
					write_f32(&mut body, *value);
				}
				NodeJson::ConstId { value, .. } => {
					write_u8(&mut body, 13);
					write_sym(&mut body, &mut interner, value)?;
				}
				NodeJson::ControlParameterBool { .. } => write_u8(&mut body, 14),
				NodeJson::ControlParameterFloat { .. } => write_u8(&mut body, 15),
				NodeJson::ControlParameterId { .. } => write_u8(&mut body, 16),
				NodeJson::ControlParameterTarget { .. } => write_u8(&mut body, 17),
				NodeJson::CurrentSyncEventId { source_state, .. } => {
					write_u8(&mut body, 18);
					write_node_idx(&mut body, *source_state, node_count, &ctx)?;
				}
				NodeJson::DurationScale {
					child,
					input,
					default_input,
					..
				} => {
					write_u8(&mut body, 19);
					write_node_idx(&mut body, *child, node_count, &ctx)?;
					write_opt_u16(&mut body, *input, node_count, &ctx)?;
					write_f32(&mut body, *default_input);
				}
				NodeJson::FloatComparison {
					input,
					comparand,
					comparison,
					epsilon,
					comparison_value,
					..
				} => {
					write_u8(&mut body, 20);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_opt_u16(&mut body, *comparand, node_count, &ctx)?;
					write_u8(
						&mut body,
						match comparison.as_str() {
							"GreaterThanEqual" => 0,
							"LessThanEqual" => 1,
							"LessThan" => 2,
							"GreaterThan" => 3,
							"NearEqual" => 4,
							other => bail!("{ctx}: unknown float comparison {other:?}"),
						},
					);
					write_f32(&mut body, *epsilon);
					write_f32(&mut body, *comparison_value);
				}
				NodeJson::FloatCurve { input, curve, .. } => {
					write_u8(&mut body, 21);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_float_curve(&mut body, curve)?;
				}
				NodeJson::FloatEase {
					ease_time,
					start_value,
					input,
					easing_op,
					use_start_value,
					..
				} => {
					write_u8(&mut body, 22);
					write_f32(&mut body, *ease_time);
					write_f32(&mut body, *start_value);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_u8(&mut body, easing_tag(easing_op)?);
					write_bool(&mut body, *use_start_value);
				}
				NodeJson::FloatRangeComparison {
					range,
					input,
					inclusive,
					..
				} => {
					write_u8(&mut body, 23);
					write_f32(&mut body, range.min);
					write_f32(&mut body, range.max);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_bool(&mut body, *inclusive);
				}
				NodeJson::FloatRemap {
					input,
					input_range,
					output_range,
					..
				} => {
					write_u8(&mut body, 24);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_f32(&mut body, input_range.begin);
					write_f32(&mut body, input_range.end);
					write_f32(&mut body, output_range.begin);
					write_f32(&mut body, output_range.end);
				}
				NodeJson::FloatSpring {
					start_value,
					hertz,
					damping_ratio,
					input,
					use_start_value,
					..
				} => {
					write_u8(&mut body, 25);
					write_f32(&mut body, *start_value);
					write_f32(&mut body, *hertz);
					write_f32(&mut body, *damping_ratio);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_bool(&mut body, *use_start_value);
				}
				NodeJson::FloatSwitch {
					switch_node,
					true_node,
					false_node,
					..
				} => {
					write_u8(&mut body, 26);
					write_node_idx(&mut body, *switch_node, node_count, &ctx)?;
					write_node_idx(&mut body, *true_node, node_count, &ctx)?;
					write_node_idx(&mut body, *false_node, node_count, &ctx)?;
				}
				NodeJson::FootIk { child, .. } => {
					write_u8(&mut body, 27);
					write_node_idx(&mut body, *child, node_count, &ctx)?;
				}
				NodeJson::GraphEventCondition {
					source_state,
					conditions,
					..
				} => {
					write_u8(&mut body, 28);
					write_opt_u16(&mut body, *source_state, node_count, &ctx)?;
					write_u32(&mut body, u32::try_from(conditions.len())?);
					for c in conditions {
						write_sym(&mut body, &mut interner, &c.event_id)?;
						ensure!(
							c.event_type_condition == "Any",
							"{ctx}: unknown event type condition {:?}",
							c.event_type_condition
						);
					}
				}
				NodeJson::IdComparison {
					input, comparison, ids, ..
				} => {
					write_u8(&mut body, 29);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_u8(
						&mut body,
						match comparison.as_str() {
							"Matches" => 0,
							"DoesntMatch" => 1,
							other => bail!("{ctx}: unknown id comparison {other:?}"),
						},
					);
					write_sym_list(&mut body, &mut interner, ids)?;
				}
				NodeJson::IdEventCondition {
					source_state,
					event_ids,
					..
				} => {
					write_u8(&mut body, 30);
					write_opt_u16(&mut body, *source_state, node_count, &ctx)?;
					write_sym_list(&mut body, &mut interner, event_ids)?;
				}
				NodeJson::IdToFloat {
					input,
					default_value,
					ids,
					values,
					..
				} => {
					write_u8(&mut body, 31);
					ensure!(ids.len() == values.len(), "{ctx}: id_to_float mismatch");
					write_node_idx(&mut body, *input, node_count, &ctx)?;
					write_f32(&mut body, *default_value);
					write_sym_list(&mut body, &mut interner, ids)?;
					write_u32(&mut body, u32::try_from(values.len())?);
					for &v in values {
						write_f32(&mut body, v);
					}
				}
				NodeJson::LayerBlend { base, layers, .. } => {
					write_u8(&mut body, 32);
					write_node_idx(&mut body, *base, node_count, &ctx)?;
					write_u32(&mut body, u32::try_from(layers.len())?);
					for l in layers {
						write_node_idx(&mut body, l.input_node_idx, node_count, &ctx)?;
						write_opt_u16(&mut body, l.weight_value_node_idx, node_count, &ctx)?;
						write_opt_u16(&mut body, l.bone_mask_value_node_idx, node_count, &ctx)?;
						write_bool(&mut body, l.is_synchronized);
						write_bool(&mut body, l.ignore_events);
						write_bool(&mut body, l.is_state_machine_layer);
						write_u8(
							&mut body,
							match l.blend_mode.as_str() {
								"ModelSpace" => 0,
								"Additive" => 1,
								"Overlay" => 2,
								other => bail!("{ctx}: unknown layer blend mode {other:?}"),
							},
						);
					}
				}
				NodeJson::Not { input, .. } => {
					write_u8(&mut body, 33);
					write_node_idx(&mut body, *input, node_count, &ctx)?;
				}
				NodeJson::Or { conditions, .. } => {
					write_u8(&mut body, 34);
					write_node_idx_list(&mut body, conditions, node_count, &ctx)?;
				}
				NodeJson::ParameterizedClipSelector {
					options,
					option_weights,
					parameter,
					ignore_invalid_options,
					has_weights_set,
					..
				} => {
					write_u8(&mut body, 35);
					write_node_idx_list(&mut body, options, node_count, &ctx)?;
					write_u32(&mut body, u32::try_from(option_weights.len())?);
					for &w in option_weights {
						write_f32(&mut body, w);
					}
					write_node_idx(&mut body, *parameter, node_count, &ctx)?;
					write_bool(&mut body, *ignore_invalid_options);
					write_bool(&mut body, *has_weights_set);
				}
				NodeJson::ReferencedGraph {
					referenced_graph_idx,
					fallback,
					..
				} => {
					write_u8(&mut body, 36);
					ensure!(
						graph_idx == 0 && *referenced_graph_idx < root_graph.referenced_graph_slots.len(),
						"{ctx}: referencedGraphIdx {referenced_graph_idx} out of range"
					);
					write_u16(&mut body, u16::try_from(*referenced_graph_idx + 1)?);
					write_opt_u16(&mut body, *fallback, node_count, &ctx)?;
				}
				NodeJson::Selector {
					options, conditions, ..
				} => {
					write_u8(&mut body, 37);
					ensure!(options.len() == conditions.len(), "{ctx}: selector len mismatch");
					write_node_idx_list(&mut body, options, node_count, &ctx)?;
					write_node_idx_list(&mut body, conditions, node_count, &ctx)?;
				}
				NodeJson::SnapWeapon {
					child,
					flashed_amount,
					weapon_category,
					weapon_type,
					..
				} => {
					write_u8(&mut body, 38);
					write_node_idx(&mut body, *child, node_count, &ctx)?;
					write_node_idx(&mut body, *flashed_amount, node_count, &ctx)?;
					write_node_idx(&mut body, *weapon_category, node_count, &ctx)?;
					write_node_idx(&mut body, *weapon_type, node_count, &ctx)?;
				}
				NodeJson::StateCompletedCondition {
					source_state,
					transition_duration_override,
					transition_duration,
					..
				} => {
					write_u8(&mut body, 39);
					write_node_idx(&mut body, *source_state, node_count, &ctx)?;
					write_opt_u16(&mut body, *transition_duration_override, node_count, &ctx)?;
					write_f32(&mut body, *transition_duration);
				}
				NodeJson::StateMachine {
					states,
					default_state_idx,
					..
				} => {
					write_u8(&mut body, 40);
					ensure!(
						*default_state_idx < states.len(),
						"{ctx}: defaultStateIndex out of range"
					);
					write_u32(&mut body, u32::try_from(states.len())?);
					for st in states {
						write_node_idx(&mut body, st.state_node_idx, node_count, &ctx)?;
						write_opt_u16(&mut body, st.entry_condition_node_idx, node_count, &ctx)?;
						write_u32(&mut body, u32::try_from(st.transition_definitions.len())?);
						for tr in &st.transition_definitions {
							ensure!(
								tr.target_state_idx < states.len(),
								"{ctx}: targetStateIdx {} >= {}",
								tr.target_state_idx,
								states.len()
							);
							write_u16(&mut body, u16::try_from(tr.target_state_idx)?);
							write_node_idx(&mut body, tr.condition_node_idx, node_count, &ctx)?;
							write_node_idx(&mut body, tr.transition_node_idx, node_count, &ctx)?;
							write_bool(&mut body, tr.can_be_forced);
						}
					}
					write_u16(&mut body, u16::try_from(*default_state_idx)?);
				}
				NodeJson::State {
					child,
					entry_events,
					execute_events,
					exit_events,
					timed_remaining_events,
					timed_elapsed_events,
					layer_weight,
					layer_bone_mask,
					is_off_state,
					use_actual_elapsed_time,
					..
				} => {
					write_u8(&mut body, 41);
					write_opt_u16(&mut body, *child, node_count, &ctx)?;
					write_sym_list(&mut body, &mut interner, entry_events)?;
					write_sym_list(&mut body, &mut interner, execute_events)?;
					write_sym_list(&mut body, &mut interner, exit_events)?;
					for timed in [timed_remaining_events, timed_elapsed_events] {
						write_u32(&mut body, u32::try_from(timed.len())?);
						for ev in timed {
							write_sym(&mut body, &mut interner, &ev.id)?;
							write_f32(&mut body, ev.time_value_seconds);
							write_u8(
								&mut body,
								match ev.operator.as_str() {
									"LessThanEqual" => 0,
									"GreaterThanEqual" => 1,
									other => bail!("{ctx}: unknown timed event op {other:?}"),
								},
							);
						}
					}
					write_opt_u16(&mut body, *layer_weight, node_count, &ctx)?;
					write_opt_u16(&mut body, *layer_bone_mask, node_count, &ctx)?;
					write_bool(&mut body, *is_off_state);
					write_bool(&mut body, *use_actual_elapsed_time);
				}
				NodeJson::TimeCondition {
					source_state,
					input,
					comparand,
					cond_type,
					operator,
					..
				} => {
					write_u8(&mut body, 42);
					write_node_idx(&mut body, *source_state, node_count, &ctx)?;
					write_opt_u16(&mut body, *input, node_count, &ctx)?;
					write_f32(&mut body, *comparand);
					ensure!(
						cond_type == "ElapsedTime",
						"{ctx}: unknown time condition type {cond_type:?}"
					);
					write_u8(
						&mut body,
						match operator.as_str() {
							"GreaterThan" => 0,
							"LessThanEqual" => 1,
							other => bail!("{ctx}: unknown time condition operator {other:?}"),
						},
					);
				}
				NodeJson::Transition {
					target_state,
					duration_override,
					time_offset_override,
					duration,
					time_offset,
					transition_options,
					target_sync_id,
					blend_weight_easing,
					..
				} => {
					write_u8(&mut body, 43);
					write_node_idx(&mut body, *target_state, node_count, &ctx)?;
					write_opt_u16(&mut body, *duration_override, node_count, &ctx)?;
					write_opt_u16(&mut body, *time_offset_override, node_count, &ctx)?;
					write_f32(&mut body, *duration);
					write_f32(&mut body, *time_offset);
					write_u32(&mut body, transition_options.flags);
					write_opt_u16(&mut body, *target_sync_id, node_count, &ctx)?;
					write_u8(&mut body, easing_tag(blend_weight_easing)?);
				}
				NodeJson::ZeroPose { .. } => write_u8(&mut body, 44),
			}
		}
	}

	let mut raw = Vec::with_capacity(body.len() + interner.list.len() * 24);
	write_u32(&mut raw, u32::try_from(interner.list.len())?);
	for sym in &interner.list {
		write_str(&mut raw, sym);
	}
	raw.extend_from_slice(&body);
	write_snappy(out_dir, AG2_14155, &raw)
}
