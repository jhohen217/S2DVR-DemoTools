use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct FloatValJson {
	#[serde(rename = "m_flValue")]
	pub(crate) value: f32,
}

#[derive(Deserialize)]
pub(crate) struct MinMaxJson {
	#[serde(rename = "m_flMin")]
	pub(crate) min: f32,
	#[serde(rename = "m_flMax")]
	pub(crate) max: f32,
}

#[derive(Deserialize)]
pub(crate) struct BeginEndJson {
	#[serde(rename = "m_flBegin")]
	pub(crate) begin: f32,
	#[serde(rename = "m_flEnd")]
	pub(crate) end: f32,
}

#[derive(Deserialize)]
pub(crate) struct SplineKnotJson {
	pub(crate) x: f32,
	pub(crate) y: f32,
	#[serde(rename = "m_flSlopeIncoming")]
	pub(crate) slope_incoming: f32,
	#[serde(rename = "m_flSlopeOutgoing")]
	pub(crate) slope_outgoing: f32,
}

#[derive(Deserialize)]
pub(crate) struct TangentJson {
	#[serde(rename = "m_nIncomingTangent")]
	pub(crate) incoming: String,
	#[serde(rename = "m_nOutgoingTangent")]
	pub(crate) outgoing: String,
}

#[derive(Deserialize)]
pub(crate) struct FloatCurveJson {
	#[serde(rename = "m_spline")]
	pub(crate) spline: Vec<SplineKnotJson>,
	#[serde(rename = "m_tangents")]
	pub(crate) tangents: Vec<TangentJson>,
	#[serde(rename = "m_vDomainMins")]
	pub(crate) domain_mins: [f32; 2],
	#[serde(rename = "m_vDomainMaxs")]
	pub(crate) domain_maxs: [f32; 2],
}

#[derive(Deserialize)]
pub(crate) struct SyncEventJson {
	#[serde(rename = "m_ID")]
	pub(crate) id: String,
	#[serde(rename = "m_startTime")]
	pub(crate) start_time: FloatValJson,
	#[serde(rename = "m_duration")]
	pub(crate) duration: FloatValJson,
}

#[derive(Deserialize)]
pub(crate) struct SyncTrackJson {
	#[serde(rename = "m_syncEvents")]
	pub(crate) sync_events: Vec<SyncEventJson>,
}

#[derive(Deserialize)]
pub(crate) struct RootMotionJson {
	#[serde(rename = "m_flAverageLinearVelocity")]
	pub(crate) avg_linear_velocity: f32,
}

#[derive(Deserialize)]
#[serde(tag = "_class")]
pub(crate) enum ClipEventJson {
	#[serde(rename = "CNmIDEvent")]
	Id {
		#[serde(rename = "m_flStartTime")]
		start_time: FloatValJson,
		#[serde(rename = "m_flDuration")]
		duration: FloatValJson,
		#[serde(rename = "m_ID")]
		id: String,
	},
	#[serde(rename = "CNmOrientationWarpEvent")]
	OrientationWarp {},
	#[serde(rename = "CNmParticleEvent")]
	Particle {
		#[serde(rename = "m_flStartTime")]
		start_time: FloatValJson,
		#[serde(rename = "m_relevance")]
		relevance: String,
		#[serde(rename = "m_type")]
		event_type: String,
		#[serde(rename = "m_target")]
		target: String,
		#[serde(rename = "m_hParticleSystem")]
		particle_system: String,
		#[serde(rename = "m_tags")]
		tags: String,
		#[serde(rename = "m_attachmentPoint0")]
		attachment_point_0: String,
		#[serde(rename = "m_config")]
		config: String,
	},
	#[serde(rename = "CNmFloatCurveEvent")]
	FloatCurve {},
}

#[derive(Deserialize)]
pub(crate) struct ClipJson {
	#[serde(rename = "m_nNumFrames")]
	pub(crate) num_frames: u32,
	#[serde(rename = "m_flDuration")]
	pub(crate) duration: f32,
	#[serde(rename = "m_syncTrack")]
	pub(crate) sync_track: SyncTrackJson,
	#[serde(rename = "m_events")]
	pub(crate) events: Vec<ClipEventJson>,
	#[serde(rename = "m_rootMotion")]
	pub(crate) root_motion: RootMotionJson,
}

#[derive(Deserialize)]
pub(crate) struct RefGraphSlotJson {
	#[serde(rename = "m_nNodeIdx")]
	pub(crate) node_idx: i32,
	#[serde(rename = "m_dataSlotIdx")]
	pub(crate) data_slot_idx: usize,
}

#[derive(Deserialize)]
pub(crate) struct GraphJson {
	#[serde(rename = "m_nRootNodeIdx")]
	pub(crate) root_node_idx: i32,
	#[serde(rename = "m_controlParameterIDs")]
	pub(crate) control_parameter_ids: Vec<String>,
	#[serde(rename = "m_virtualParameterIDs")]
	pub(crate) virtual_parameter_ids: Vec<String>,
	#[serde(rename = "m_virtualParameterNodeIndices")]
	pub(crate) virtual_parameter_node_indices: Vec<i32>,
	#[serde(rename = "m_referencedGraphSlots")]
	pub(crate) referenced_graph_slots: Vec<RefGraphSlotJson>,
	#[serde(rename = "m_resources")]
	pub(crate) resources: Vec<String>,
	#[serde(rename = "m_nodes")]
	pub(crate) nodes: Vec<NodeJson>,
}

#[derive(Deserialize)]
pub(crate) struct Blend1DRangeJson {
	#[serde(rename = "m_nInputIdx0")]
	pub(crate) input_idx_0: usize,
	#[serde(rename = "m_nInputIdx1")]
	pub(crate) input_idx_1: usize,
	#[serde(rename = "m_parameterValueRange")]
	pub(crate) value_range: MinMaxJson,
}

#[derive(Deserialize)]
pub(crate) struct Blend1DParamJson {
	#[serde(rename = "m_blendRanges")]
	pub(crate) blend_ranges: Vec<Blend1DRangeJson>,
	#[serde(rename = "m_parameterRange")]
	pub(crate) parameter_range: MinMaxJson,
}

#[derive(Deserialize)]
pub(crate) struct FlagsJson {
	#[serde(rename = "m_flags")]
	pub(crate) flags: u32,
}

#[derive(Deserialize)]
pub(crate) struct GraphEventCondJson {
	#[serde(rename = "m_eventID")]
	pub(crate) event_id: String,
	#[serde(rename = "m_eventTypeCondition")]
	pub(crate) event_type_condition: String,
}

#[derive(Deserialize)]
pub(crate) struct LayerDefJson {
	#[serde(rename = "m_nInputNodeIdx")]
	pub(crate) input_node_idx: i32,
	#[serde(rename = "m_nWeightValueNodeIdx")]
	pub(crate) weight_value_node_idx: i32,
	#[serde(rename = "m_nBoneMaskValueNodeIdx")]
	pub(crate) bone_mask_value_node_idx: i32,
	#[serde(rename = "m_bIsSynchronized")]
	pub(crate) is_synchronized: bool,
	#[serde(rename = "m_bIgnoreEvents")]
	pub(crate) ignore_events: bool,
	#[serde(rename = "m_bIsStateMachineLayer")]
	pub(crate) is_state_machine_layer: bool,
	#[serde(rename = "m_blendMode")]
	pub(crate) blend_mode: String,
}

#[derive(Deserialize)]
pub(crate) struct TransitionDefJson {
	#[serde(rename = "m_nTargetStateIdx")]
	pub(crate) target_state_idx: usize,
	#[serde(rename = "m_nConditionNodeIdx")]
	pub(crate) condition_node_idx: i32,
	#[serde(rename = "m_nTransitionNodeIdx")]
	pub(crate) transition_node_idx: i32,
	#[serde(rename = "m_bCanBeForced")]
	pub(crate) can_be_forced: bool,
}

#[derive(Deserialize)]
pub(crate) struct StateMachineStateJson {
	#[serde(rename = "m_nStateNodeIdx")]
	pub(crate) state_node_idx: i32,
	#[serde(rename = "m_nEntryConditionNodeIdx")]
	pub(crate) entry_condition_node_idx: i32,
	#[serde(rename = "m_transitionDefinitions")]
	pub(crate) transition_definitions: Vec<TransitionDefJson>,
}

#[derive(Deserialize)]
pub(crate) struct TimedEventJson {
	#[serde(rename = "m_ID")]
	pub(crate) id: String,
	#[serde(rename = "m_flTimeValueSeconds")]
	pub(crate) time_value_seconds: f32,
	#[serde(rename = "m_comparisionOperator")]
	pub(crate) operator: String,
}

#[derive(Deserialize)]
#[serde(tag = "_class")]
pub(crate) enum NodeJson {
	#[serde(rename = "CNmAimCSNode::CDefinition")]
	AimCs {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nChildNodeIdx")]
		child: i32,
		#[serde(rename = "m_nVerticalAngleNodeIdx")]
		vertical_angle: i32,
		#[serde(rename = "m_nHorizontalAngleNodeIdx")]
		horizontal_angle: i32,
		#[serde(rename = "m_nWeaponCategoryNodeIdx")]
		weapon_category: i32,
		#[serde(rename = "m_nWeaponTypeNodeIdx")]
		weapon_type: i32,
		#[serde(rename = "m_nWeaponActionNodeIdx")]
		weapon_action: i32,
		#[serde(rename = "m_nWeaponDropNodeIdx")]
		weapon_drop: i32,
		#[serde(rename = "m_nIsDefusingNodeIdx")]
		is_defusing: i32,
		#[serde(rename = "m_nCrouchWeightNodeIdx")]
		crouch_weight: i32,
		#[serde(rename = "m_flHandIKBlendInTimeSeconds")]
		hand_ik_blend_in_time: f32,
		#[serde(rename = "m_flActionBlendTimeSeconds")]
		action_blend_time: f32,
		#[serde(rename = "m_flPlantingBlendTimeSeconds")]
		planting_blend_time: f32,
	},
	#[serde(rename = "CNmAndNode::CDefinition")]
	And {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_conditionNodeIndices")]
		conditions: Vec<i32>,
	},
	#[serde(rename = "CNmAnimationPoseNode::CDefinition")]
	AnimationPose {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nPoseTimeValueNodeIdx")]
		pose_time: i32,
		#[serde(rename = "m_nDataSlotIdx")]
		data_slot_idx: i32,
		#[serde(rename = "m_inputTimeRemapRange")]
		input_time_remap_range: MinMaxJson,
		#[serde(rename = "m_flUserSpecifiedTime")]
		user_specified_time: f32,
		#[serde(rename = "m_bUseFramesAsInput")]
		use_frames_as_input: bool,
	},
	#[serde(rename = "CNmBlend1DNode::CDefinition")]
	Blend1D {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_sourceNodeIndices")]
		sources: Vec<i32>,
		#[serde(rename = "m_nInputParameterValueNodeIdx")]
		input_param: i32,
		#[serde(rename = "m_bAllowLooping")]
		allow_looping: bool,
		#[serde(rename = "m_parameterization")]
		parameterization: Blend1DParamJson,
	},
	#[serde(rename = "CNmBlend2DNode::CDefinition")]
	Blend2D {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_sourceNodeIndices")]
		sources: Vec<i32>,
		#[serde(rename = "m_values")]
		values: Vec<[f32; 2]>,
		#[serde(rename = "m_indices")]
		indices: Vec<usize>,
		#[serde(rename = "m_hullIndices")]
		hull_indices: Vec<usize>,
		#[serde(rename = "m_nInputParameterNodeIdx0")]
		input_param_0: i32,
		#[serde(rename = "m_nInputParameterNodeIdx1")]
		input_param_1: i32,
		#[serde(rename = "m_bAllowLooping")]
		allow_looping: bool,
	},
	#[serde(rename = "CNmBoneMaskBlendNode::CDefinition")]
	BoneMaskBlend {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nSourceMaskNodeIdx")]
		source_mask: i32,
		#[serde(rename = "m_nTargetMaskNodeIdx")]
		target_mask: i32,
		#[serde(rename = "m_nBlendWeightValueNodeIdx")]
		blend_weight: i32,
	},
	#[serde(rename = "CNmBoneMaskNode::CDefinition")]
	BoneMask {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_boneMaskID")]
		bone_mask_id: String,
	},
	#[serde(rename = "CNmBoneMaskSelectorNode::CDefinition")]
	BoneMaskSelector {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_defaultMaskNodeIdx")]
		default_mask: i32,
		#[serde(rename = "m_parameterValueNodeIdx")]
		param: i32,
		#[serde(rename = "m_bSwitchDynamically")]
		switch_dynamically: bool,
		#[serde(rename = "m_maskNodeIndices")]
		mask_nodes: Vec<i32>,
		#[serde(rename = "m_parameterValues")]
		param_values: Vec<String>,
		#[serde(rename = "m_flBlendTimeSeconds")]
		blend_time: f32,
	},
	#[serde(rename = "CNmBoneMaskSwitchNode::CDefinition")]
	BoneMaskSwitch {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nSwitchValueNodeIdx")]
		switch_node: i32,
		#[serde(rename = "m_nTrueValueNodeIdx")]
		true_node: i32,
		#[serde(rename = "m_nFalseValueNodeIdx")]
		false_node: i32,
		#[serde(rename = "m_flBlendTimeSeconds")]
		blend_time: f32,
		#[serde(rename = "m_bSwitchDynamically")]
		switch_dynamically: bool,
	},
	#[serde(rename = "CNmCachedFloatNode::CDefinition")]
	CachedFloat {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_mode")]
		mode: String,
	},
	#[serde(rename = "CNmClipNode::CDefinition")]
	Clip {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nPlayInReverseValueNodeIdx")]
		play_in_reverse: i32,
		#[serde(rename = "m_nResetTimeValueNodeIdx")]
		reset_time: i32,
		#[serde(rename = "m_bAllowLooping")]
		allow_looping: bool,
		#[serde(rename = "m_nDataSlotIdx")]
		data_slot_idx: i32,
		#[serde(rename = "m_graphEvents")]
		graph_events: Vec<String>,
		#[serde(rename = "m_flSpeedMultiplier")]
		speed_multiplier: f32,
	},
	#[serde(rename = "CNmClipSelectorNode::CDefinition")]
	ClipSelector {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_optionNodeIndices")]
		options: Vec<i32>,
		#[serde(rename = "m_conditionNodeIndices")]
		conditions: Vec<i32>,
	},
	#[serde(rename = "CNmConstFloatNode::CDefinition")]
	ConstFloat {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_flValue")]
		value: f32,
	},
	#[serde(rename = "CNmConstIDNode::CDefinition")]
	ConstId {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_value")]
		value: String,
	},
	#[serde(rename = "CNmControlParameterBoolNode::CDefinition")]
	ControlParameterBool {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
	},
	#[serde(rename = "CNmControlParameterFloatNode::CDefinition")]
	ControlParameterFloat {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
	},
	#[serde(rename = "CNmControlParameterIDNode::CDefinition")]
	ControlParameterId {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
	},
	#[serde(rename = "CNmControlParameterTargetNode::CDefinition")]
	ControlParameterTarget {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
	},
	#[serde(rename = "CNmCurrentSyncEventIDNode::CDefinition")]
	CurrentSyncEventId {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nSourceStateNodeIdx")]
		source_state: i32,
	},
	#[serde(rename = "CNmDurationScaleNode::CDefinition")]
	DurationScale {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nChildNodeIdx")]
		child: i32,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_flDefaultInputValue")]
		default_input: f32,
	},
	#[serde(rename = "CNmFloatComparisonNode::CDefinition")]
	FloatComparison {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_nComparandValueNodeIdx")]
		comparand: i32,
		#[serde(rename = "m_comparison")]
		comparison: String,
		#[serde(rename = "m_flEpsilon")]
		epsilon: f32,
		#[serde(rename = "m_flComparisonValue")]
		comparison_value: f32,
	},
	#[serde(rename = "CNmFloatCurveNode::CDefinition")]
	FloatCurve {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_curve")]
		curve: FloatCurveJson,
	},
	#[serde(rename = "CNmFloatEaseNode::CDefinition")]
	FloatEase {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_flEaseTime")]
		ease_time: f32,
		#[serde(rename = "m_flStartValue")]
		start_value: f32,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_easingOp")]
		easing_op: String,
		#[serde(rename = "m_bUseStartValue")]
		use_start_value: bool,
	},
	#[serde(rename = "CNmFloatRangeComparisonNode::CDefinition")]
	FloatRangeComparison {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_range")]
		range: MinMaxJson,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_bIsInclusiveCheck")]
		inclusive: bool,
	},
	#[serde(rename = "CNmFloatRemapNode::CDefinition")]
	FloatRemap {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_inputRange")]
		input_range: BeginEndJson,
		#[serde(rename = "m_outputRange")]
		output_range: BeginEndJson,
	},
	#[serde(rename = "CNmFloatSpringNode::CDefinition")]
	FloatSpring {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_flStartValue")]
		start_value: f32,
		#[serde(rename = "m_flHertz")]
		hertz: f32,
		#[serde(rename = "m_flDampingRatio")]
		damping_ratio: f32,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_bUseStartValue")]
		use_start_value: bool,
	},
	#[serde(rename = "CNmFloatSwitchNode::CDefinition")]
	FloatSwitch {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nSwitchValueNodeIdx")]
		switch_node: i32,
		#[serde(rename = "m_nTrueValueNodeIdx")]
		true_node: i32,
		#[serde(rename = "m_nFalseValueNodeIdx")]
		false_node: i32,
	},
	#[serde(rename = "CNmFootIKNode::CDefinition")]
	FootIk {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nChildNodeIdx")]
		child: i32,
	},
	#[serde(rename = "CNmGraphEventConditionNode::CDefinition")]
	GraphEventCondition {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nSourceStateNodeIdx")]
		source_state: i32,
		#[serde(rename = "m_conditions")]
		conditions: Vec<GraphEventCondJson>,
	},
	#[serde(rename = "CNmIDComparisonNode::CDefinition")]
	IdComparison {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_comparison")]
		comparison: String,
		#[serde(rename = "m_comparisionIDs")]
		ids: Vec<String>,
	},
	#[serde(rename = "CNmIDEventConditionNode::CDefinition")]
	IdEventCondition {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nSourceStateNodeIdx")]
		source_state: i32,
		#[serde(rename = "m_eventIDs")]
		event_ids: Vec<String>,
	},
	#[serde(rename = "CNmIDToFloatNode::CDefinition")]
	IdToFloat {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_defaultValue")]
		default_value: f32,
		#[serde(rename = "m_IDs")]
		ids: Vec<String>,
		#[serde(rename = "m_values")]
		values: Vec<f32>,
	},
	#[serde(rename = "CNmLayerBlendNode::CDefinition")]
	LayerBlend {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nBaseNodeIdx")]
		base: i32,
		#[serde(rename = "m_layerDefinition")]
		layers: Vec<LayerDefJson>,
	},
	#[serde(rename = "CNmNotNode::CDefinition")]
	Not {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
	},
	#[serde(rename = "CNmOrNode::CDefinition")]
	Or {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_conditionNodeIndices")]
		conditions: Vec<i32>,
	},
	#[serde(rename = "CNmParameterizedClipSelectorNode::CDefinition")]
	ParameterizedClipSelector {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_optionNodeIndices")]
		options: Vec<i32>,
		#[serde(rename = "m_optionWeights")]
		option_weights: Vec<f32>,
		#[serde(rename = "m_parameterNodeIdx")]
		parameter: i32,
		#[serde(rename = "m_bIgnoreInvalidOptions")]
		ignore_invalid_options: bool,
		#[serde(rename = "m_bHasWeightsSet")]
		has_weights_set: bool,
	},
	#[serde(rename = "CNmReferencedGraphNode::CDefinition")]
	ReferencedGraph {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nReferencedGraphIdx")]
		referenced_graph_idx: usize,
		#[serde(rename = "m_nFallbackNodeIdx")]
		fallback: i32,
	},
	#[serde(rename = "CNmSelectorNode::CDefinition")]
	Selector {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_optionNodeIndices")]
		options: Vec<i32>,
		#[serde(rename = "m_conditionNodeIndices")]
		conditions: Vec<i32>,
	},
	#[serde(rename = "CNmSnapWeaponNode::CDefinition")]
	SnapWeapon {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nChildNodeIdx")]
		child: i32,
		#[serde(rename = "m_nFlashedAmountNodeIdx")]
		flashed_amount: i32,
		#[serde(rename = "m_nWeaponCategoryNodeIdx")]
		weapon_category: i32,
		#[serde(rename = "m_nWeaponTypeNodeIdx")]
		weapon_type: i32,
	},
	#[serde(rename = "CNmStateCompletedConditionNode::CDefinition")]
	StateCompletedCondition {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nSourceStateNodeIdx")]
		source_state: i32,
		#[serde(rename = "m_nTransitionDurationOverrideNodeIdx")]
		transition_duration_override: i32,
		#[serde(rename = "m_flTransitionDurationSeconds")]
		transition_duration: f32,
	},
	#[serde(rename = "CNmStateMachineNode::CDefinition")]
	StateMachine {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_stateDefinitions")]
		states: Vec<StateMachineStateJson>,
		#[serde(rename = "m_nDefaultStateIndex")]
		default_state_idx: usize,
	},
	#[serde(rename = "CNmStateNode::CDefinition")]
	State {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nChildNodeIdx")]
		child: i32,
		#[serde(rename = "m_entryEvents")]
		entry_events: Vec<String>,
		#[serde(rename = "m_executeEvents")]
		execute_events: Vec<String>,
		#[serde(rename = "m_exitEvents")]
		exit_events: Vec<String>,
		#[serde(rename = "m_timedRemainingEvents")]
		timed_remaining_events: Vec<TimedEventJson>,
		#[serde(rename = "m_timedElapsedEvents")]
		timed_elapsed_events: Vec<TimedEventJson>,
		#[serde(rename = "m_nLayerWeightNodeIdx")]
		layer_weight: i32,
		#[serde(rename = "m_nLayerBoneMaskNodeIdx")]
		layer_bone_mask: i32,
		#[serde(rename = "m_bIsOffState")]
		is_off_state: bool,
		#[serde(rename = "m_bUseActualElapsedTimeInStateForTimedEvents")]
		use_actual_elapsed_time: bool,
	},
	#[serde(rename = "CNmTimeConditionNode::CDefinition")]
	TimeCondition {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_sourceStateNodeIdx")]
		source_state: i32,
		#[serde(rename = "m_nInputValueNodeIdx")]
		input: i32,
		#[serde(rename = "m_flComparand")]
		comparand: f32,
		#[serde(rename = "m_type")]
		cond_type: String,
		#[serde(rename = "m_operator")]
		operator: String,
	},
	#[serde(rename = "CNmTransitionNode::CDefinition")]
	Transition {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
		#[serde(rename = "m_nTargetStateNodeIdx")]
		target_state: i32,
		#[serde(rename = "m_nDurationOverrideNodeIdx")]
		duration_override: i32,
		#[serde(rename = "m_timeOffsetOverrideNodeIdx")]
		time_offset_override: i32,
		#[serde(rename = "m_flDuration")]
		duration: f32,
		#[serde(rename = "m_flTimeOffset")]
		time_offset: f32,
		#[serde(rename = "m_transitionOptions")]
		transition_options: FlagsJson,
		#[serde(rename = "m_targetSyncIDNodeIdx")]
		target_sync_id: i32,
		#[serde(rename = "m_blendWeightEasing")]
		blend_weight_easing: String,
	},
	#[serde(rename = "CNmZeroPoseNode::CDefinition")]
	ZeroPose {
		#[serde(rename = "m_nNodeIdx")]
		node_idx: usize,
	},
}

impl NodeJson {
	pub(crate) fn node_idx(&self) -> usize {
		match self {
			Self::AimCs { node_idx, .. }
			| Self::And { node_idx, .. }
			| Self::AnimationPose { node_idx, .. }
			| Self::Blend1D { node_idx, .. }
			| Self::Blend2D { node_idx, .. }
			| Self::BoneMaskBlend { node_idx, .. }
			| Self::BoneMask { node_idx, .. }
			| Self::BoneMaskSelector { node_idx, .. }
			| Self::BoneMaskSwitch { node_idx, .. }
			| Self::CachedFloat { node_idx, .. }
			| Self::Clip { node_idx, .. }
			| Self::ClipSelector { node_idx, .. }
			| Self::ConstFloat { node_idx, .. }
			| Self::ConstId { node_idx, .. }
			| Self::ControlParameterBool { node_idx }
			| Self::ControlParameterFloat { node_idx }
			| Self::ControlParameterId { node_idx }
			| Self::ControlParameterTarget { node_idx }
			| Self::CurrentSyncEventId { node_idx, .. }
			| Self::DurationScale { node_idx, .. }
			| Self::FloatComparison { node_idx, .. }
			| Self::FloatCurve { node_idx, .. }
			| Self::FloatEase { node_idx, .. }
			| Self::FloatRangeComparison { node_idx, .. }
			| Self::FloatRemap { node_idx, .. }
			| Self::FloatSpring { node_idx, .. }
			| Self::FloatSwitch { node_idx, .. }
			| Self::FootIk { node_idx, .. }
			| Self::GraphEventCondition { node_idx, .. }
			| Self::IdComparison { node_idx, .. }
			| Self::IdEventCondition { node_idx, .. }
			| Self::IdToFloat { node_idx, .. }
			| Self::LayerBlend { node_idx, .. }
			| Self::Not { node_idx, .. }
			| Self::Or { node_idx, .. }
			| Self::ParameterizedClipSelector { node_idx, .. }
			| Self::ReferencedGraph { node_idx, .. }
			| Self::Selector { node_idx, .. }
			| Self::SnapWeapon { node_idx, .. }
			| Self::StateCompletedCondition { node_idx, .. }
			| Self::StateMachine { node_idx, .. }
			| Self::State { node_idx, .. }
			| Self::TimeCondition { node_idx, .. }
			| Self::Transition { node_idx, .. }
			| Self::ZeroPose { node_idx } => *node_idx,
		}
	}
}
