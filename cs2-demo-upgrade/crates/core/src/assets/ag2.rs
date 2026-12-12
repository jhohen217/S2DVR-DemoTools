use super::Cursor;
use crate::convert::resource;
#[cfg(debug_assertions)]
use anyhow::ensure;
use anyhow::{Context, Result, bail};

pub(crate) const WORLDMODEL_RESOURCE_COUNT: u16 = 976;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SymbolId(pub(crate) u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TangentMode {
	Linear,
	Free,
	Spline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParticleEventType {
	CreateCfg,
	Create,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CachedValueMode {
	OnEntry,
	OnExit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloatComparison {
	GreaterThanEqual,
	LessThanEqual,
	LessThan,
	GreaterThan,
	NearEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EasingOp {
	Linear,
	OutQuart,
	OutSine,
	OutQuint,
	OutQuad,
	InOutSine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdComparison {
	Matches,
	DoesntMatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerBlendMode {
	ModelSpace,
	Additive,
	Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimeConditionOp {
	GreaterThan,
	LessThanEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimedEventOp {
	LessThanEqual,
	GreaterThanEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ControlParamBind {
	ParentControlParam(u8),
	ParentVirtualParam(u8),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SplineKnotDef {
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) slope_incoming: f32,
	pub(crate) slope_outgoing: f32,
	pub(crate) incoming_tangent: TangentMode,
	pub(crate) outgoing_tangent: TangentMode,
}

#[derive(Clone, Debug)]
pub(crate) struct FloatCurveDef {
	pub(crate) domain_min: [f32; 2],
	pub(crate) domain_max: [f32; 2],
	pub(crate) spline: Vec<SplineKnotDef>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SyncEventDef {
	pub(crate) id: SymbolId,
	pub(crate) start: f32,
	pub(crate) duration: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct IdEventDef {
	pub(crate) id: SymbolId,
	pub(crate) start: f32,
	pub(crate) duration: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ParticleEventDef {
	pub(crate) start: f32,
	pub(crate) event_type: ParticleEventType,
	pub(crate) particle_system_id: u64,
	pub(crate) tags: SymbolId,
	pub(crate) attachment_point_0: SymbolId,
	pub(crate) config: SymbolId,
}

#[derive(Clone, Debug)]
pub(crate) struct ClipDef {
	pub(crate) resource_idx: u16,
	pub(crate) num_frames: u32,
	pub(crate) duration: f32,
	pub(crate) avg_linear_velocity: f32,
	pub(crate) sync_events: Vec<SyncEventDef>,
	pub(crate) id_events: Vec<IdEventDef>,
	pub(crate) particle_events: Vec<ParticleEventDef>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Blend1DRangeDef {
	pub(crate) input_idx_0: u16,
	pub(crate) input_idx_1: u16,
	pub(crate) min: f32,
	pub(crate) max: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GraphEventConditionDef {
	pub(crate) event_id: SymbolId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LayerDef {
	pub(crate) input: u16,
	pub(crate) weight: Option<u16>,
	pub(crate) bone_mask: Option<u16>,
	pub(crate) is_synchronized: bool,
	pub(crate) ignore_events: bool,
	pub(crate) is_state_machine_layer: bool,
	pub(crate) blend_mode: LayerBlendMode,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TransitionDef {
	pub(crate) target_state_idx: u16,
	pub(crate) condition: u16,
	pub(crate) transition_node: u16,
	#[allow(dead_code)]
	pub(crate) can_be_forced: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct StateMachineStateDef {
	pub(crate) state_node: u16,
	pub(crate) entry_condition: Option<u16>,
	pub(crate) transitions: Vec<TransitionDef>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TimedEventDef {
	pub(crate) id: SymbolId,
	pub(crate) time_seconds: f32,
	pub(crate) operator: TimedEventOp,
}

#[derive(Clone, Debug)]
pub(crate) enum NodeDef {
	AimCs {
		child: u16,
		vertical_angle: u16,
		horizontal_angle: u16,
		weapon_category: u16,
		weapon_type: u16,
		weapon_action: u16,
		weapon_drop: u16,
		is_defusing: u16,
		crouch_weight: u16,
		hand_ik_blend_in_time: f32,
		action_blend_time: f32,
		planting_blend_time: f32,
	},
	And {
		conditions: Vec<u16>,
	},
	AnimationPose {
		pose_time: Option<u16>,
		clip: u16,
		input_time_remap_min: f32,
		input_time_remap_max: f32,
		user_specified_time: f32,
		use_frames_as_input: bool,
	},
	Blend1D {
		sources: Vec<u16>,
		input_param: u16,
		allow_looping: bool,
		blend_ranges: Vec<Blend1DRangeDef>,
		param_min: f32,
		param_max: f32,
	},
	Blend2D {
		sources: Vec<u16>,
		values: Vec<[f32; 2]>,
		indices: Vec<u16>,
		hull_indices: Vec<u16>,
		input_param_0: u16,
		input_param_1: u16,
		allow_looping: bool,
	},
	BoneMaskBlend {
		source_mask: u16,
		target_mask: u16,
		blend_weight: u16,
	},
	BoneMask {
		mask_idx: u8,
	},
	BoneMaskSelector {
		default_mask: u16,
		param: u16,
		#[allow(dead_code)]
		switch_dynamically: bool,
		mask_nodes: Vec<u16>,
		param_values: Vec<SymbolId>,
		#[allow(dead_code)]
		blend_time: f32,
	},
	BoneMaskSwitch {
		switch_node: u16,
		true_node: u16,
		false_node: u16,
		#[allow(dead_code)]
		blend_time: f32,
		#[allow(dead_code)]
		switch_dynamically: bool,
	},
	CachedFloat {
		input: u16,
		mode: CachedValueMode,
	},
	Clip {
		play_in_reverse: Option<u16>,
		reset_time: Option<u16>,
		allow_looping: bool,
		clip: Option<u16>,
		graph_events: Vec<SymbolId>,
		speed_multiplier: f32,
	},
	ClipSelector {
		options: Vec<u16>,
		conditions: Vec<u16>,
	},
	ConstFloat {
		value: f32,
	},
	ConstId {
		value: SymbolId,
	},
	ControlParameterBool,
	ControlParameterFloat,
	ControlParameterId,
	ControlParameterTarget,
	CurrentSyncEventId {
		source_state: u16,
	},
	DurationScale {
		child: u16,
		input: Option<u16>,
		default_input: f32,
	},
	FloatComparison {
		input: u16,
		comparand: Option<u16>,
		comparison: FloatComparison,
		epsilon: f32,
		comparison_value: f32,
	},
	FloatCurve {
		input: u16,
		curve: FloatCurveDef,
	},
	FloatEase {
		ease_time: f32,
		start_value: f32,
		input: u16,
		easing_op: EasingOp,
		use_start_value: bool,
	},
	FloatRangeComparison {
		min: f32,
		max: f32,
		input: u16,
		inclusive: bool,
	},
	FloatRemap {
		input: u16,
		input_begin: f32,
		input_end: f32,
		output_begin: f32,
		output_end: f32,
	},
	FloatSpring {
		start_value: f32,
		hertz: f32,
		damping_ratio: f32,
		input: u16,
		use_start_value: bool,
	},
	FloatSwitch {
		switch_node: u16,
		true_node: u16,
		false_node: u16,
	},
	FootIk {
		child: u16,
	},
	GraphEventCondition {
		source_state: Option<u16>,
		conditions: Vec<GraphEventConditionDef>,
	},
	IdComparison {
		input: u16,
		comparison: IdComparison,
		ids: Vec<SymbolId>,
	},
	IdEventCondition {
		source_state: Option<u16>,
		event_ids: Vec<SymbolId>,
	},
	IdToFloat {
		input: u16,
		default_value: f32,
		ids: Vec<SymbolId>,
		values: Vec<f32>,
	},
	LayerBlend {
		base: u16,
		layers: Vec<LayerDef>,
	},
	Not {
		input: u16,
	},
	Or {
		conditions: Vec<u16>,
	},
	ParameterizedClipSelector {
		options: Vec<u16>,
		option_weights: Vec<f32>,
		parameter: u16,
		ignore_invalid_options: bool,
		has_weights_set: bool,
	},
	ReferencedGraph {
		referenced_graph: u16,
		fallback: Option<u16>,
	},
	Selector {
		options: Vec<u16>,
		conditions: Vec<u16>,
	},
	SnapWeapon {
		child: u16,
		flashed_amount: u16,
		weapon_category: u16,
		weapon_type: u16,
	},
	StateCompletedCondition {
		source_state: u16,
		transition_duration_override: Option<u16>,
		transition_duration: f32,
	},
	StateMachine {
		states: Vec<StateMachineStateDef>,
		default_state_idx: u16,
	},
	State {
		child: Option<u16>,
		entry_events: Vec<SymbolId>,
		execute_events: Vec<SymbolId>,
		exit_events: Vec<SymbolId>,
		timed_remaining_events: Vec<TimedEventDef>,
		timed_elapsed_events: Vec<TimedEventDef>,
		layer_weight: Option<u16>,
		layer_bone_mask: Option<u16>,
		is_off_state: bool,
		use_actual_elapsed_time: bool,
	},
	TimeCondition {
		source_state: u16,
		input: Option<u16>,
		comparand: f32,
		operator: TimeConditionOp,
	},
	Transition {
		#[cfg_attr(not(debug_assertions), allow(dead_code))]
		target_state: u16,
		duration_override: Option<u16>,
		time_offset_override: Option<u16>,
		duration: f32,
		time_offset: f32,
		transition_options_flags: u32,
		target_sync_id: Option<u16>,
		blend_weight_easing: EasingOp,
	},
	ZeroPose,
}

#[derive(Clone, Debug)]
pub(crate) struct GraphDef {
	#[cfg_attr(not(debug_assertions), allow(dead_code))]
	pub(crate) name: SymbolId,
	pub(crate) root_node_idx: u16,
	pub(crate) control_param_binds: Vec<ControlParamBind>,
	pub(crate) virtual_param_node_indices: Vec<u16>,
	pub(crate) nodes: Vec<NodeDef>,
}

#[derive(Clone, Debug)]
pub(crate) struct Ag2Bundle {
	pub(crate) symbols: Vec<String>,
	#[cfg_attr(not(debug_assertions), allow(dead_code))]
	pub(crate) bone_masks: Vec<SymbolId>,
	pub(crate) clips: Vec<ClipDef>,
	pub(crate) root_control_param_names: Vec<SymbolId>,
	pub(crate) graphs: Vec<GraphDef>,
}

fn read_vec<'a, T>(cur: &mut Cursor<'a>, mut f: impl FnMut(&mut Cursor<'a>) -> Result<T>) -> Result<Vec<T>> {
	let count = cur.read_u32()? as usize;
	let mut out = Vec::with_capacity(count);
	for _ in 0..count {
		out.push(f(cur)?);
	}
	Ok(out)
}

fn read_u16_vec(cur: &mut Cursor<'_>) -> Result<Vec<u16>> {
	read_vec(cur, |c| c.read_u16())
}

fn read_f32_vec(cur: &mut Cursor<'_>) -> Result<Vec<f32>> {
	read_vec(cur, |c| c.read_f32())
}

fn read_sym(cur: &mut Cursor<'_>) -> Result<SymbolId> {
	Ok(SymbolId(cur.read_u16()?))
}

fn read_sym_vec(cur: &mut Cursor<'_>) -> Result<Vec<SymbolId>> {
	read_vec(cur, read_sym)
}

fn read_tangent_mode(cur: &mut Cursor<'_>) -> Result<TangentMode> {
	match cur.read_u8()? {
		0 => Ok(TangentMode::Linear),
		1 => Ok(TangentMode::Free),
		2 => Ok(TangentMode::Spline),
		other => bail!("invalid AG2 tangent mode {other}"),
	}
}

fn read_easing_op(cur: &mut Cursor<'_>) -> Result<EasingOp> {
	match cur.read_u8()? {
		0 => Ok(EasingOp::Linear),
		1 => Ok(EasingOp::OutQuart),
		2 => Ok(EasingOp::OutSine),
		3 => Ok(EasingOp::OutQuint),
		4 => Ok(EasingOp::OutQuad),
		5 => Ok(EasingOp::InOutSine),
		other => bail!("invalid AG2 easing op {other}"),
	}
}

fn read_float_curve(cur: &mut Cursor<'_>) -> Result<FloatCurveDef> {
	let domain_min = [cur.read_f32()?, cur.read_f32()?];
	let domain_max = [cur.read_f32()?, cur.read_f32()?];
	let spline = read_vec(cur, |c| {
		Ok(SplineKnotDef {
			x: c.read_f32()?,
			y: c.read_f32()?,
			slope_incoming: c.read_f32()?,
			slope_outgoing: c.read_f32()?,
			incoming_tangent: read_tangent_mode(c)?,
			outgoing_tangent: read_tangent_mode(c)?,
		})
	})?;
	Ok(FloatCurveDef {
		domain_min,
		domain_max,
		spline,
	})
}

fn read_timed_event(cur: &mut Cursor<'_>) -> Result<TimedEventDef> {
	Ok(TimedEventDef {
		id: read_sym(cur)?,
		time_seconds: cur.read_f32()?,
		operator: match cur.read_u8()? {
			0 => TimedEventOp::LessThanEqual,
			1 => TimedEventOp::GreaterThanEqual,
			other => bail!("invalid AG2 timed event operator {other}"),
		},
	})
}

fn read_clip(cur: &mut Cursor<'_>, symbols: &[String]) -> Result<ClipDef> {
	let resource_idx = cur.read_u16()?;
	let num_frames = cur.read_u32()?;
	let duration = cur.read_f32()?;
	let avg_linear_velocity = cur.read_f32()?;
	let sync_events = read_vec(cur, |c| {
		Ok(SyncEventDef {
			id: read_sym(c)?,
			start: c.read_f32()?,
			duration: c.read_f32()?,
		})
	})?;
	let id_events = read_vec(cur, |c| {
		Ok(IdEventDef {
			id: read_sym(c)?,
			start: c.read_f32()?,
			duration: c.read_f32()?,
		})
	})?;
	let particle_events = read_vec(cur, |c| {
		let start = c.read_f32()?;
		let event_type = match c.read_u8()? {
			0 => ParticleEventType::CreateCfg,
			1 => ParticleEventType::Create,
			other => bail!("invalid AG2 particle event type {other}"),
		};
		let particle_system = read_sym(c)?;
		let path = symbols
			.get(usize::from(particle_system.0))
			.context("AG2 particle_system symbol out of range")?;
		let particle_system_id = if path.is_empty() {
			0
		} else {
			resource::resource_id(path.strip_suffix("_c").unwrap_or(path))
		};
		let tags = read_sym(c)?;
		let attachment_point_0 = read_sym(c)?;
		let config = read_sym(c)?;
		Ok(ParticleEventDef {
			start,
			event_type,
			particle_system_id,
			tags,
			attachment_point_0,
			config,
		})
	})?;
	Ok(ClipDef {
		resource_idx,
		num_frames,
		duration,
		avg_linear_velocity,
		sync_events,
		id_events,
		particle_events,
	})
}

fn read_node(cur: &mut Cursor<'_>) -> Result<NodeDef> {
	let tag = cur.read_u8()?;
	Ok(match tag {
		0 => NodeDef::AimCs {
			child: cur.read_u16()?,
			vertical_angle: cur.read_u16()?,
			horizontal_angle: cur.read_u16()?,
			weapon_category: cur.read_u16()?,
			weapon_type: cur.read_u16()?,
			weapon_action: cur.read_u16()?,
			weapon_drop: cur.read_u16()?,
			is_defusing: cur.read_u16()?,
			crouch_weight: cur.read_u16()?,
			hand_ik_blend_in_time: cur.read_f32()?,
			action_blend_time: cur.read_f32()?,
			planting_blend_time: cur.read_f32()?,
		},
		1 => NodeDef::And {
			conditions: read_u16_vec(cur)?,
		},
		2 => NodeDef::AnimationPose {
			pose_time: cur.read_opt_u16()?,
			clip: cur.read_u16()?,
			input_time_remap_min: cur.read_f32()?,
			input_time_remap_max: cur.read_f32()?,
			user_specified_time: cur.read_f32()?,
			use_frames_as_input: cur.read_bool()?,
		},
		3 => NodeDef::Blend1D {
			sources: read_u16_vec(cur)?,
			input_param: cur.read_u16()?,
			allow_looping: cur.read_bool()?,
			blend_ranges: read_vec(cur, |c| {
				Ok(Blend1DRangeDef {
					input_idx_0: c.read_u16()?,
					input_idx_1: c.read_u16()?,
					min: c.read_f32()?,
					max: c.read_f32()?,
				})
			})?,
			param_min: cur.read_f32()?,
			param_max: cur.read_f32()?,
		},
		4 => NodeDef::Blend2D {
			sources: read_u16_vec(cur)?,
			values: read_vec(cur, |c| Ok([c.read_f32()?, c.read_f32()?]))?,
			indices: read_u16_vec(cur)?,
			hull_indices: read_u16_vec(cur)?,
			input_param_0: cur.read_u16()?,
			input_param_1: cur.read_u16()?,
			allow_looping: cur.read_bool()?,
		},
		5 => NodeDef::BoneMaskBlend {
			source_mask: cur.read_u16()?,
			target_mask: cur.read_u16()?,
			blend_weight: cur.read_u16()?,
		},
		6 => NodeDef::BoneMask {
			mask_idx: cur.read_u8()?,
		},
		7 => NodeDef::BoneMaskSelector {
			default_mask: cur.read_u16()?,
			param: cur.read_u16()?,
			switch_dynamically: cur.read_bool()?,
			mask_nodes: read_u16_vec(cur)?,
			param_values: read_sym_vec(cur)?,
			blend_time: cur.read_f32()?,
		},
		8 => NodeDef::BoneMaskSwitch {
			switch_node: cur.read_u16()?,
			true_node: cur.read_u16()?,
			false_node: cur.read_u16()?,
			blend_time: cur.read_f32()?,
			switch_dynamically: cur.read_bool()?,
		},
		9 => NodeDef::CachedFloat {
			input: cur.read_u16()?,
			mode: match cur.read_u8()? {
				0 => CachedValueMode::OnEntry,
				1 => CachedValueMode::OnExit,
				other => bail!("invalid AG2 cached value mode {other}"),
			},
		},
		10 => NodeDef::Clip {
			play_in_reverse: cur.read_opt_u16()?,
			reset_time: cur.read_opt_u16()?,
			allow_looping: cur.read_bool()?,
			clip: cur.read_opt_u16()?,
			graph_events: read_sym_vec(cur)?,
			speed_multiplier: cur.read_f32()?,
		},
		11 => NodeDef::ClipSelector {
			options: read_u16_vec(cur)?,
			conditions: read_u16_vec(cur)?,
		},
		12 => NodeDef::ConstFloat { value: cur.read_f32()? },
		13 => NodeDef::ConstId { value: read_sym(cur)? },
		14 => NodeDef::ControlParameterBool,
		15 => NodeDef::ControlParameterFloat,
		16 => NodeDef::ControlParameterId,
		17 => NodeDef::ControlParameterTarget,
		18 => NodeDef::CurrentSyncEventId {
			source_state: cur.read_u16()?,
		},
		19 => NodeDef::DurationScale {
			child: cur.read_u16()?,
			input: cur.read_opt_u16()?,
			default_input: cur.read_f32()?,
		},
		20 => NodeDef::FloatComparison {
			input: cur.read_u16()?,
			comparand: cur.read_opt_u16()?,
			comparison: match cur.read_u8()? {
				0 => FloatComparison::GreaterThanEqual,
				1 => FloatComparison::LessThanEqual,
				2 => FloatComparison::LessThan,
				3 => FloatComparison::GreaterThan,
				4 => FloatComparison::NearEqual,
				other => bail!("invalid AG2 float comparison {other}"),
			},
			epsilon: cur.read_f32()?,
			comparison_value: cur.read_f32()?,
		},
		21 => NodeDef::FloatCurve {
			input: cur.read_u16()?,
			curve: read_float_curve(cur)?,
		},
		22 => NodeDef::FloatEase {
			ease_time: cur.read_f32()?,
			start_value: cur.read_f32()?,
			input: cur.read_u16()?,
			easing_op: read_easing_op(cur)?,
			use_start_value: cur.read_bool()?,
		},
		23 => NodeDef::FloatRangeComparison {
			min: cur.read_f32()?,
			max: cur.read_f32()?,
			input: cur.read_u16()?,
			inclusive: cur.read_bool()?,
		},
		24 => NodeDef::FloatRemap {
			input: cur.read_u16()?,
			input_begin: cur.read_f32()?,
			input_end: cur.read_f32()?,
			output_begin: cur.read_f32()?,
			output_end: cur.read_f32()?,
		},
		25 => NodeDef::FloatSpring {
			start_value: cur.read_f32()?,
			hertz: cur.read_f32()?,
			damping_ratio: cur.read_f32()?,
			input: cur.read_u16()?,
			use_start_value: cur.read_bool()?,
		},
		26 => NodeDef::FloatSwitch {
			switch_node: cur.read_u16()?,
			true_node: cur.read_u16()?,
			false_node: cur.read_u16()?,
		},
		27 => NodeDef::FootIk { child: cur.read_u16()? },
		28 => NodeDef::GraphEventCondition {
			source_state: cur.read_opt_u16()?,
			conditions: read_vec(cur, |c| Ok(GraphEventConditionDef { event_id: read_sym(c)? }))?,
		},
		29 => NodeDef::IdComparison {
			input: cur.read_u16()?,
			comparison: match cur.read_u8()? {
				0 => IdComparison::Matches,
				1 => IdComparison::DoesntMatch,
				other => bail!("invalid AG2 id comparison {other}"),
			},
			ids: read_sym_vec(cur)?,
		},
		30 => NodeDef::IdEventCondition {
			source_state: cur.read_opt_u16()?,
			event_ids: read_sym_vec(cur)?,
		},
		31 => NodeDef::IdToFloat {
			input: cur.read_u16()?,
			default_value: cur.read_f32()?,
			ids: read_sym_vec(cur)?,
			values: read_f32_vec(cur)?,
		},
		32 => NodeDef::LayerBlend {
			base: cur.read_u16()?,
			layers: read_vec(cur, |c| {
				Ok(LayerDef {
					input: c.read_u16()?,
					weight: c.read_opt_u16()?,
					bone_mask: c.read_opt_u16()?,
					is_synchronized: c.read_bool()?,
					ignore_events: c.read_bool()?,
					is_state_machine_layer: c.read_bool()?,
					blend_mode: match c.read_u8()? {
						0 => LayerBlendMode::ModelSpace,
						1 => LayerBlendMode::Additive,
						2 => LayerBlendMode::Overlay,
						other => bail!("invalid AG2 layer blend mode {other}"),
					},
				})
			})?,
		},
		33 => NodeDef::Not { input: cur.read_u16()? },
		34 => NodeDef::Or {
			conditions: read_u16_vec(cur)?,
		},
		35 => NodeDef::ParameterizedClipSelector {
			options: read_u16_vec(cur)?,
			option_weights: read_f32_vec(cur)?,
			parameter: cur.read_u16()?,
			ignore_invalid_options: cur.read_bool()?,
			has_weights_set: cur.read_bool()?,
		},
		36 => NodeDef::ReferencedGraph {
			referenced_graph: cur.read_u16()?,
			fallback: cur.read_opt_u16()?,
		},
		37 => NodeDef::Selector {
			options: read_u16_vec(cur)?,
			conditions: read_u16_vec(cur)?,
		},
		38 => NodeDef::SnapWeapon {
			child: cur.read_u16()?,
			flashed_amount: cur.read_u16()?,
			weapon_category: cur.read_u16()?,
			weapon_type: cur.read_u16()?,
		},
		39 => NodeDef::StateCompletedCondition {
			source_state: cur.read_u16()?,
			transition_duration_override: cur.read_opt_u16()?,
			transition_duration: cur.read_f32()?,
		},
		40 => NodeDef::StateMachine {
			states: read_vec(cur, |c| {
				Ok(StateMachineStateDef {
					state_node: c.read_u16()?,
					entry_condition: c.read_opt_u16()?,
					transitions: read_vec(c, |tc| {
						Ok(TransitionDef {
							target_state_idx: tc.read_u16()?,
							condition: tc.read_u16()?,
							transition_node: tc.read_u16()?,
							can_be_forced: tc.read_bool()?,
						})
					})?,
				})
			})?,
			default_state_idx: cur.read_u16()?,
		},
		41 => NodeDef::State {
			child: cur.read_opt_u16()?,
			entry_events: read_sym_vec(cur)?,
			execute_events: read_sym_vec(cur)?,
			exit_events: read_sym_vec(cur)?,
			timed_remaining_events: read_vec(cur, read_timed_event)?,
			timed_elapsed_events: read_vec(cur, read_timed_event)?,
			layer_weight: cur.read_opt_u16()?,
			layer_bone_mask: cur.read_opt_u16()?,
			is_off_state: cur.read_bool()?,
			use_actual_elapsed_time: cur.read_bool()?,
		},
		42 => NodeDef::TimeCondition {
			source_state: cur.read_u16()?,
			input: cur.read_opt_u16()?,
			comparand: cur.read_f32()?,
			operator: match cur.read_u8()? {
				0 => TimeConditionOp::GreaterThan,
				1 => TimeConditionOp::LessThanEqual,
				other => bail!("invalid AG2 time condition operator {other}"),
			},
		},
		43 => NodeDef::Transition {
			target_state: cur.read_u16()?,
			duration_override: cur.read_opt_u16()?,
			time_offset_override: cur.read_opt_u16()?,
			duration: cur.read_f32()?,
			time_offset: cur.read_f32()?,
			transition_options_flags: cur.read_u32()?,
			target_sync_id: cur.read_opt_u16()?,
			blend_weight_easing: read_easing_op(cur)?,
		},
		44 => NodeDef::ZeroPose,
		other => bail!("invalid AG2 node tag {other}"),
	})
}

fn read_graph(cur: &mut Cursor<'_>) -> Result<GraphDef> {
	let name = read_sym(cur)?;
	let root_node_idx = cur.read_u16()?;
	let control_param_binds = read_vec(cur, |c| match c.read_u8()? {
		0 => Ok(ControlParamBind::ParentControlParam(c.read_u8()?)),
		1 => Ok(ControlParamBind::ParentVirtualParam(c.read_u8()?)),
		other => bail!("invalid AG2 control param bind tag {other}"),
	})?;
	let virtual_param_node_indices = read_u16_vec(cur)?;
	let nodes = read_vec(cur, read_node)?;
	Ok(GraphDef {
		name,
		root_node_idx,
		control_param_binds,
		virtual_param_node_indices,
		nodes,
	})
}

impl Ag2Bundle {
	pub(crate) fn decode(raw: &[u8]) -> Result<Self> {
		let mut cur = Cursor::new(raw);
		let symbols = read_vec(&mut cur, |c| c.read_str())?;
		let bone_masks = read_sym_vec(&mut cur)?;
		let clips = read_vec(&mut cur, |c| read_clip(c, &symbols))?;
		let root_control_param_names = read_sym_vec(&mut cur)?;
		let graphs = read_vec(&mut cur, read_graph)?;
		cur.finish()?;
		Ok(Self {
			symbols,
			bone_masks,
			clips,
			root_control_param_names,
			graphs,
		})
	}

	pub(crate) fn symbol(&self, id: SymbolId) -> Result<&str> {
		self.symbols
			.get(usize::from(id.0))
			.map(String::as_str)
			.with_context(|| format!("AG2 symbol {} out of bounds", id.0))
	}

	#[cfg(debug_assertions)]
	pub(crate) fn validate(&self) -> Result<()> {
		ensure!(
			self.symbols.first().is_some_and(String::is_empty),
			"AG2 symbol table must start with empty string"
		);
		ensure!(!self.bone_masks.is_empty(), "AG2 bone_masks is empty");
		for &mask_sym in &self.bone_masks {
			ensure!(
				!self.symbol(mask_sym)?.is_empty(),
				"AG2 bone mask symbol must be non-empty"
			);
		}
		ensure!(!self.clips.is_empty(), "AG2 clips is empty");
		ensure!(!self.graphs.is_empty(), "AG2 graphs is empty");

		let check_sym = |id: SymbolId| -> Result<()> {
			let _ = self.symbol(id)?;
			Ok(())
		};
		let check_curve = |curve: &FloatCurveDef| -> Result<()> {
			for v in curve.domain_min.into_iter().chain(curve.domain_max) {
				ensure!(v.is_finite(), "AG2 curve domain is non-finite");
			}
			ensure!(
				curve.domain_min[0] <= curve.domain_max[0] && curve.domain_min[1] <= curve.domain_max[1],
				"AG2 curve domain mins exceed maxs"
			);
			for knot in &curve.spline {
				ensure!(
					knot.x.is_finite()
						&& knot.y.is_finite()
						&& knot.slope_incoming.is_finite()
						&& knot.slope_outgoing.is_finite(),
					"AG2 curve knot has non-finite value"
				);
			}
			Ok(())
		};

		for clip in &self.clips {
			ensure!(
				clip.resource_idx < WORLDMODEL_RESOURCE_COUNT && clip.num_frames > 0 && clip.duration.is_finite(),
				"AG2 clip {} has invalid header",
				clip.resource_idx
			);
			ensure!(
				clip.avg_linear_velocity.is_finite(),
				"AG2 clip {} has non-finite velocity",
				clip.resource_idx
			);
			for ev in &clip.sync_events {
				check_sym(ev.id)?;
				ensure!(ev.start.is_finite() && ev.duration.is_finite());
			}
			for ev in &clip.id_events {
				check_sym(ev.id)?;
				ensure!(ev.start.is_finite() && ev.duration.is_finite());
			}
			for ev in &clip.particle_events {
				ensure!(ev.start.is_finite());
				check_sym(ev.tags)?;
				check_sym(ev.attachment_point_0)?;
				check_sym(ev.config)?;
			}
		}

		let root_ctrl_count = self.graphs[0].control_param_binds.len();
		ensure!(
			self.root_control_param_names.len() == root_ctrl_count,
			"AG2 root_control_param_names count {} != {}",
			self.root_control_param_names.len(),
			root_ctrl_count
		);
		for &param_sym in &self.root_control_param_names {
			ensure!(
				!self.symbol(param_sym)?.is_empty(),
				"AG2 root control param name must be non-empty"
			);
		}
		let root_virt_count = self.graphs[0].virtual_param_node_indices.len();
		for graph in &self.graphs {
			let gname = self.symbol(graph.name)?;
			ensure!(!gname.is_empty(), "AG2 graph has empty name");
			let node_count = graph.nodes.len();
			let check_node = |idx: u16| -> Result<()> {
				ensure!(
					usize::from(idx) < node_count,
					"AG2 graph {gname}: node index {idx} >= {node_count}"
				);
				Ok(())
			};
			let check_opt_node = |idx: Option<u16>| -> Result<()> {
				if let Some(i) = idx {
					check_node(i)?;
				}
				Ok(())
			};
			check_node(graph.root_node_idx)?;
			for &bind in &graph.control_param_binds {
				match bind {
					ControlParamBind::ParentControlParam(i) => {
						ensure!(usize::from(i) < root_ctrl_count, "AG2 control param {i} out of range");
					}
					ControlParamBind::ParentVirtualParam(i) => {
						ensure!(usize::from(i) < root_virt_count, "AG2 virtual param {i} out of range");
					}
				}
			}
			for &idx in &graph.virtual_param_node_indices {
				check_node(idx)?;
			}
			for node in &graph.nodes {
				match node {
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
							check_node(i)?;
						}
						ensure!(
							hand_ik_blend_in_time.is_finite()
								&& action_blend_time.is_finite()
								&& planting_blend_time.is_finite()
						);
					}
					NodeDef::And { conditions } | NodeDef::Or { conditions } => {
						for &i in conditions {
							check_node(i)?;
						}
					}
					NodeDef::AnimationPose {
						pose_time,
						clip,
						input_time_remap_min,
						input_time_remap_max,
						user_specified_time,
						use_frames_as_input: _,
					} => {
						check_opt_node(*pose_time)?;
						ensure!(usize::from(*clip) < self.clips.len(), "AG2 clip {clip} out of range");
						ensure!(
							input_time_remap_min.is_finite()
								&& input_time_remap_max.is_finite()
								&& user_specified_time.is_finite()
						);
					}
					NodeDef::Blend1D {
						sources,
						input_param,
						allow_looping: _,
						blend_ranges,
						param_min,
						param_max,
					} => {
						for &i in sources {
							check_node(i)?;
						}
						check_node(*input_param)?;
						for r in blend_ranges {
							ensure!(
								usize::from(r.input_idx_0) < sources.len()
									&& usize::from(r.input_idx_1) < sources.len()
									&& r.min.is_finite()
									&& r.max.is_finite()
							);
						}
						ensure!(param_min.is_finite() && param_max.is_finite());
					}
					NodeDef::Blend2D {
						sources,
						values,
						indices,
						hull_indices,
						input_param_0,
						input_param_1,
						allow_looping: _,
					} => {
						ensure!(sources.len() == values.len());
						for &i in sources {
							check_node(i)?;
						}
						for v in values {
							ensure!(v[0].is_finite() && v[1].is_finite());
						}
						for &i in indices.iter().chain(hull_indices) {
							ensure!(usize::from(i) < sources.len());
						}
						check_node(*input_param_0)?;
						check_node(*input_param_1)?;
					}
					NodeDef::BoneMaskBlend {
						source_mask,
						target_mask,
						blend_weight,
					} => {
						check_node(*source_mask)?;
						check_node(*target_mask)?;
						check_node(*blend_weight)?;
					}
					NodeDef::BoneMask { mask_idx } => {
						ensure!(usize::from(*mask_idx) < self.bone_masks.len());
					}
					NodeDef::BoneMaskSelector {
						default_mask,
						param,
						switch_dynamically: _,
						mask_nodes,
						param_values,
						blend_time,
					} => {
						check_node(*default_mask)?;
						check_node(*param)?;
						ensure!(mask_nodes.len() == param_values.len() && blend_time.is_finite());
						for &i in mask_nodes {
							check_node(i)?;
						}
						for &s in param_values {
							check_sym(s)?;
						}
					}
					NodeDef::BoneMaskSwitch {
						switch_node,
						true_node,
						false_node,
						blend_time,
						switch_dynamically: _,
					} => {
						check_node(*switch_node)?;
						check_node(*true_node)?;
						check_node(*false_node)?;
						ensure!(blend_time.is_finite());
					}
					NodeDef::CachedFloat { input, mode: _ } => {
						check_node(*input)?;
					}
					NodeDef::Clip {
						play_in_reverse,
						reset_time,
						allow_looping: _,
						clip,
						graph_events,
						speed_multiplier,
					} => {
						check_opt_node(*play_in_reverse)?;
						check_opt_node(*reset_time)?;
						if let Some(c) = *clip {
							ensure!(usize::from(c) < self.clips.len());
						}
						for &s in graph_events {
							check_sym(s)?;
						}
						ensure!(speed_multiplier.is_finite());
					}
					NodeDef::ClipSelector { options, conditions } | NodeDef::Selector { options, conditions } => {
						ensure!(options.len() == conditions.len());
						for &i in options.iter().chain(conditions) {
							check_node(i)?;
						}
					}
					NodeDef::ConstFloat { value } => ensure!(value.is_finite()),
					NodeDef::ConstId { value } => check_sym(*value)?,
					NodeDef::ControlParameterBool
					| NodeDef::ControlParameterFloat
					| NodeDef::ControlParameterId
					| NodeDef::ControlParameterTarget
					| NodeDef::ZeroPose => {}
					NodeDef::CurrentSyncEventId { source_state } | NodeDef::Not { input: source_state } => {
						check_node(*source_state)?;
					}
					NodeDef::DurationScale {
						child,
						input,
						default_input,
					} => {
						check_node(*child)?;
						check_opt_node(*input)?;
						ensure!(default_input.is_finite());
					}
					NodeDef::FloatComparison {
						input,
						comparand,
						comparison: _,
						epsilon,
						comparison_value,
					} => {
						check_node(*input)?;
						check_opt_node(*comparand)?;
						ensure!(epsilon.is_finite() && comparison_value.is_finite());
					}
					NodeDef::FloatCurve { input, curve } => {
						check_node(*input)?;
						check_curve(curve)?;
					}
					NodeDef::FloatEase {
						ease_time,
						start_value,
						input,
						easing_op: _,
						use_start_value: _,
					} => {
						check_node(*input)?;
						ensure!(ease_time.is_finite() && start_value.is_finite());
					}
					NodeDef::FloatRangeComparison {
						min,
						max,
						input,
						inclusive: _,
					} => {
						check_node(*input)?;
						ensure!(min.is_finite() && max.is_finite());
					}
					NodeDef::FloatRemap {
						input,
						input_begin,
						input_end,
						output_begin,
						output_end,
					} => {
						check_node(*input)?;
						ensure!(
							input_begin.is_finite()
								&& input_end.is_finite()
								&& output_begin.is_finite()
								&& output_end.is_finite()
						);
					}
					NodeDef::FloatSpring {
						start_value,
						hertz,
						damping_ratio,
						input,
						use_start_value: _,
					} => {
						check_node(*input)?;
						ensure!(start_value.is_finite() && hertz.is_finite() && damping_ratio.is_finite());
					}
					NodeDef::FloatSwitch {
						switch_node,
						true_node,
						false_node,
					} => {
						check_node(*switch_node)?;
						check_node(*true_node)?;
						check_node(*false_node)?;
					}
					NodeDef::FootIk { child } => check_node(*child)?,
					NodeDef::GraphEventCondition {
						source_state,
						conditions,
					} => {
						check_opt_node(*source_state)?;
						for cond in conditions {
							check_sym(cond.event_id)?;
						}
					}
					NodeDef::IdComparison {
						input,
						comparison: _,
						ids,
					} => {
						check_node(*input)?;
						for &s in ids {
							check_sym(s)?;
						}
					}
					NodeDef::IdEventCondition {
						source_state,
						event_ids,
					} => {
						check_opt_node(*source_state)?;
						for &s in event_ids {
							check_sym(s)?;
						}
					}
					NodeDef::IdToFloat {
						input,
						default_value,
						ids,
						values,
					} => {
						check_node(*input)?;
						ensure!(default_value.is_finite() && ids.len() == values.len());
						for &s in ids {
							check_sym(s)?;
						}
						for &v in values {
							ensure!(v.is_finite());
						}
					}
					NodeDef::LayerBlend { base, layers } => {
						check_node(*base)?;
						for layer in layers {
							check_node(layer.input)?;
							check_opt_node(layer.weight)?;
							check_opt_node(layer.bone_mask)?;
						}
					}
					NodeDef::ParameterizedClipSelector {
						options,
						option_weights,
						parameter,
						ignore_invalid_options: _,
						has_weights_set: _,
					} => {
						for &i in options {
							check_node(i)?;
						}
						for &w in option_weights {
							ensure!(w.is_finite());
						}
						check_node(*parameter)?;
					}
					NodeDef::ReferencedGraph {
						referenced_graph,
						fallback,
					} => {
						ensure!(usize::from(*referenced_graph) < self.graphs.len());
						check_opt_node(*fallback)?;
					}
					NodeDef::SnapWeapon {
						child,
						flashed_amount,
						weapon_category,
						weapon_type,
					} => {
						check_node(*child)?;
						check_node(*flashed_amount)?;
						check_node(*weapon_category)?;
						check_node(*weapon_type)?;
					}
					NodeDef::StateCompletedCondition {
						source_state,
						transition_duration_override,
						transition_duration,
					} => {
						check_node(*source_state)?;
						check_opt_node(*transition_duration_override)?;
						ensure!(transition_duration.is_finite());
					}
					NodeDef::StateMachine {
						states,
						default_state_idx,
					} => {
						ensure!(usize::from(*default_state_idx) < states.len());
						for st in states {
							check_node(st.state_node)?;
							check_opt_node(st.entry_condition)?;
							for tr in &st.transitions {
								ensure!(usize::from(tr.target_state_idx) < states.len());
								check_node(tr.condition)?;
								check_node(tr.transition_node)?;
							}
						}
					}
					NodeDef::State {
						child,
						entry_events,
						execute_events,
						exit_events,
						timed_remaining_events,
						timed_elapsed_events,
						layer_weight,
						layer_bone_mask,
						is_off_state: _,
						use_actual_elapsed_time: _,
					} => {
						check_opt_node(*child)?;
						for &s in entry_events.iter().chain(execute_events).chain(exit_events) {
							check_sym(s)?;
						}
						for ev in timed_remaining_events.iter().chain(timed_elapsed_events) {
							check_sym(ev.id)?;
							ensure!(ev.time_seconds.is_finite());
						}
						check_opt_node(*layer_weight)?;
						check_opt_node(*layer_bone_mask)?;
					}
					NodeDef::TimeCondition {
						source_state,
						input,
						comparand,
						operator: _,
					} => {
						check_node(*source_state)?;
						check_opt_node(*input)?;
						ensure!(comparand.is_finite());
					}
					NodeDef::Transition {
						target_state,
						duration_override,
						time_offset_override,
						duration,
						time_offset,
						transition_options_flags: _,
						target_sync_id,
						blend_weight_easing: _,
					} => {
						check_node(*target_state)?;
						check_opt_node(*duration_override)?;
						check_opt_node(*time_offset_override)?;
						ensure!(duration.is_finite() && time_offset.is_finite());
						check_opt_node(*target_sync_id)?;
					}
				}
			}
		}

		Ok(())
	}
}
