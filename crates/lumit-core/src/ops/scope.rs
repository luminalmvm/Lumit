use super::{Document, Op, OpError, Uuid};

enum Target {
    Project,
    Items,
    Composition(Uuid),
    Settings(Uuid),
    Stack(Uuid),
    Structure(Uuid, Uuid),
    Layer(Uuid, Uuid),
}

impl Op {
    fn target(&self) -> Target {
        match self {
            Self::AddItem { .. }
            | Self::RemoveItem { .. }
            | Self::RenameItem { .. }
            | Self::SetItemLabel { .. }
            | Self::SetItemComment { .. }
            | Self::SetFootageTrim { .. }
            | Self::SetFootageMarkers { .. }
            | Self::SetMediaRef { .. }
            | Self::SetSequenceRate { .. }
            | Self::SetItemProxy { .. }
            | Self::SetItemUseProxy { .. }
            | Self::SetUseProxies { .. }
            | Self::SetAutoPack { .. }
            | Self::SetFolderChildren { .. }
            | Self::SetAutoFolder { .. }
            | Self::SetCacheLocation { .. }
            | Self::SetAntiAliasing { .. }
            | Self::SetColourDepth { .. }
            | Self::SetColourMixing { .. }
            | Self::SetGraphRoom { .. }
            | Self::SetColourConfig { .. }
            | Self::SetColourWorkingSpace { .. }
            | Self::SetFootageColourSpace { .. }
            | Self::SetFootageInterpretation { .. }
            | Self::SetProjectSwatches { .. }
            | Self::SetSolidDef { .. } => Target::Items,
            Self::SetCompSettings { comp, .. }
            | Self::SetCompStart { comp, .. }
            | Self::SetCompTimeline { comp, .. }
            | Self::SetCompMulticam { comp, .. }
            | Self::SetCompTemplate { comp, .. }
            | Self::SetCompTemplateData { comp, .. }
            | Self::TrimCompToWorkArea { comp, .. }
            | Self::CropCompToRegion { comp, .. } => Target::Settings(*comp),
            Self::SetCompMotionBlur { comp, .. }
            | Self::SetCompLighting { comp, .. }
            | Self::SetCompBlending { comp, .. }
            | Self::SetCompBackground { comp, .. }
            | Self::SetMasterVolume { comp, .. }
            | Self::SetMasterAutomation { comp, .. }
            | Self::SetMasterAutomationMode { comp, .. }
            | Self::SetLoudnessTarget { comp, .. }
            | Self::SetSoundMix { comp, .. }
            | Self::SetWorkArea { comp, .. }
            | Self::SetCompMarkers { comp, .. }
            | Self::SetBeatGrid { comp, .. }
            | Self::SetCompGraph { comp, .. } => Target::Composition(*comp),
            Self::AddLayer { comp, .. }
            | Self::GroupLayers { comp, .. }
            | Self::UngroupLayers { comp, .. }
            | Self::SetGroupName { comp, .. }
            | Self::SetGroupLabel { comp, .. }
            | Self::SetGroupEffects { comp, .. } => Target::Stack(*comp),
            Self::RemoveLayer { comp, layer, .. }
            | Self::ReorderLayer { comp, layer, .. }
            | Self::SetLayerKind { comp, layer, .. }
            | Self::SetLayerOrient { comp, layer, .. }
            | Self::SetLayerMotionPath { comp, layer, .. }
            | Self::SetLayerAdjustment { comp, layer, .. } => Target::Structure(*comp, *layer),
            Self::SetLayerSpan { comp, layer, .. }
            | Self::SetLayerMarkers { comp, layer, .. }
            | Self::RenameLayer { comp, layer, .. }
            | Self::SetLayerMasks { comp, layer, .. }
            | Self::SetLayerPaint { comp, layer, .. }
            | Self::SetLayerPuppet { comp, layer, .. }
            | Self::SetShapeContents { comp, layer, .. }
            | Self::SetLayerEffects { comp, layer, .. }
            | Self::SetLayerStyles { comp, layer, .. }
            | Self::SetLayerGraphInputs { comp, layer, .. }
            | Self::SetLayerGradeVersions { comp, layer, .. }
            | Self::SetLayerGraph { comp, layer, .. }
            | Self::SetLayerFx { comp, layer, .. }
            | Self::SetLayerThreeD { comp, layer, .. }
            | Self::SetSequenceClips { comp, layer, .. }
            | Self::SpliceSequence { comp, layer, .. }
            | Self::SetLayerPitchFollowsSpeed { comp, layer, .. }
            | Self::SetLayerAudible { comp, layer, .. }
            | Self::SetLayerVisible { comp, layer, .. }
            | Self::SetLayerSolo { comp, layer, .. }
            | Self::SetLayerMotionBlur { comp, layer, .. }
            | Self::SetLayerAcceptsLights { comp, layer, .. }
            | Self::SetLayerShy { comp, layer, .. }
            | Self::SetLayerGuide { comp, layer, .. }
            | Self::SetLayerLocked { comp, layer, .. }
            | Self::SetLayerLabel { comp, layer, .. }
            | Self::SetLayerCollapse { comp, layer, .. }
            | Self::SetTextDocument { comp, layer, .. }
            | Self::SetLayerBlend { comp, layer, .. }
            | Self::SetLayerMatte { comp, layer, .. }
            | Self::SetLayerParent { comp, layer, .. }
            | Self::SetTransformProperty { comp, layer, .. }
            | Self::SetTransformExpressionSlot { comp, layer, .. }
            | Self::SetTransformAxisMode { comp, layer, .. }
            | Self::SetRotationOrder { comp, layer, .. }
            | Self::SetCameraZoom { comp, layer, .. }
            | Self::SetCameraSettings { comp, layer, .. }
            | Self::SetLightSettings { comp, layer, .. }
            | Self::SetMaterialSettings { comp, layer, .. }
            | Self::SetLayerGeometry { comp, layer, .. }
            | Self::SetCameraSolveLink { comp, layer, .. }
            | Self::SetLayerVolume { comp, layer, .. }
            | Self::SetLayerPan { comp, layer, .. }
            | Self::SetLayerRoutes { comp, layer, .. }
            | Self::SetLayerAudioGain { comp, layer, .. }
            | Self::SetLayerAudioLayout { comp, layer, .. }
            | Self::SetLayerAutomation { comp, layer, .. }
            | Self::SetLayerSoloSafe { comp, layer, .. }
            | Self::SetLayerRipple { comp, layer, .. }
            | Self::SetLayerDuck { comp, layer, .. }
            | Self::SetLayerAudioStreams { comp, layer, .. }
            | Self::SetLayerInterpolation { comp, layer, .. }
            | Self::SetRetimeProperty { comp, layer, .. }
            | Self::EditCaptions { comp, layer, .. } => Target::Layer(*comp, *layer),
            Self::SetNotes { .. }
            | Self::EditTranscript { .. }
            | Self::SetGradeGroups { .. }
            | Self::SetGradeMemories { .. }
            | Self::Batch { .. } => Target::Project,
        }
    }

    pub fn scope(&self) -> (Option<Uuid>, Option<Uuid>, bool) {
        match self.target() {
            Target::Project => (
                None,
                None,
                matches!(self, Self::Batch { ops } if ops.iter().any(|op| op.scope().2)),
            ),
            Target::Items => (None, None, true),
            Target::Settings(comp) => (Some(comp), None, true),
            Target::Layer(comp, layer) => (Some(comp), Some(layer), false),
            Target::Composition(comp) | Target::Stack(comp) | Target::Structure(comp, _) => {
                (Some(comp), None, false)
            }
        }
    }

    pub(super) fn guard(&self, doc: &Document) -> Result<(), OpError> {
        let (comp, layer) = match self.target() {
            Target::Layer(c, l) | Target::Structure(c, l) => (c, Some(l)),
            Target::Stack(c) => (c, None),
            _ => return Ok(()),
        };
        let Some(comp) = doc.comp(comp) else {
            return Ok(());
        };
        if !matches!(
            self,
            Self::SetLayerLocked { .. } | Self::SetLayerShy { .. } | Self::SetLayerLabel { .. }
        ) && layer
            .and_then(|id| comp.layers.iter().find(|l| l.id == id))
            .is_some_and(|l| l.switches.locked)
        {
            return Err(OpError::LayerLocked);
        }
        if comp.graph.is_some() {
            return Err(OpError::CompIsNodeGraph);
        }
        Ok(())
    }
}
