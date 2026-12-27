use super::*;

fn size_new_artwork(
    comp: &lumit_core::model::Composition,
    layer: &mut lumit_core::model::Layer,
) -> Result<(), BridgeError> {
    if comp.automatic_duration() && comp.content_frames() == 0 {
        let length = lumit_core::time::Rational::new(5, 1).map_err(|_| BridgeError::InvalidTime)?;
        layer.out_point = lumit_core::time::CompTime(length);
    }
    Ok(())
}

impl CompositionReference {
    /// Add a Solid layer backed by a fresh SolidDef filed in the Solids
    /// auto-folder — one batch, one undo step, matching the egui frontend. The
    /// solid is comp-sized and white, named "White solid N".
    #[frb(sync)]
    pub fn add_solid_layer(&self, row: Option<u32>) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let doc = self.document()?;
        let (mut layer, mut ops) = crate::edits::white_solid_layer(&doc, &comp);
        size_new_artwork(&comp, &mut layer)?;
        crate::edits::solo_on_arrival(&mut layer, comp.layers.iter());
        let id = layer.id;
        ops.push(lumit_core::ops::Op::AddLayer {
            comp: self.id,
            index: insert_row(row, comp.layers.len()),
            layer: Box::new(layer),
        });

        self.commit(lumit_core::ops::Op::Batch { ops })?;
        Ok(LayerReference::new(self.project, self.id, id))
    }

    /// Pack `layer_ids` into a new composition and put that comp back in their
    /// place as a Precomp layer — the Pre-compose dialogue's one call
    /// (`Ctrl+Shift+C`, docs/07 §13.4).
    ///
    /// The new comp inherits this one's size, rate, background and — unless
    /// `adjust_duration` asks otherwise — its duration too, which is the rule
    /// for a comp created inside an active one.
    ///
    /// `leave_attributes` is the dialogue's first choice, and only ever offered
    /// for a single layer: the layer moves into the new comp stripped back to
    /// its source, and its transform, effects, masks, retime, blend and
    /// switches stay behind on the Precomp layer, so the picture is unchanged
    /// but the attributes now act on the nested comp. Asking for it with more
    /// than one layer is refused rather than half-applied. Without it every
    /// layer moves whole, and the Precomp layer is a plain centred one.
    ///
    /// `adjust_duration` trims the new comp to the selection's own span: its
    /// duration becomes `max(out) - min(in)`, every packed layer shifts back by
    /// `min(in)`, and the Precomp layer spans that same stretch with a start
    /// offset that lines inner time zero up with it. Without it the new comp is
    /// as long as this one and nothing moves in time at all: every packed layer
    /// keeps the times it had, and the Precomp layer spans the whole comp.
    ///
    /// The layers go in at the depth of the topmost one, so a precompose in
    /// the middle of a stack does not send it to the front. The comp auto-files
    /// into the Compositions folder however it was made, and the whole
    /// move is one [`Op::Batch`], so one undo step puts the layers back.
    ///
    /// A parent or matte link that would cross the new comp's edge is kept by
    /// a hidden copy of the layer at the far end, made on the near side with
    /// its parent chain ([`crate::edits::link_copies`]), so the picture does
    /// not change. [`Self::precompose_splits_links`] says beforehand whether
    /// there will be any.
    /// `group` names the layer group being pre-composed, when the command came
    /// from a group header's *Pre-compose group*: the header's
    /// effect stack moves onto the new Precomp layer — where it means exactly
    /// what it meant, because a live group renders as that precompose already —
    /// and the emptied band is ungrouped in the same batch, so one undo puts
    /// the band, its wardrobe and the layers all back.
    #[frb(sync)]
    pub fn precompose(
        &self,
        layer_ids: Vec<Uuid>,
        name: String,
        leave_attributes: bool,
        adjust_duration: bool,
        group: Option<super::BridgePrecomposeGroup>,
    ) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let doc = self.document()?;
        let length = |src: &lumit_core::model::Layer| {
            LayerReference::new(self.project, self.id, src.id).source_length(src)
        };
        let (mut ops, layer_id) = crate::edits::precompose_ops(
            &doc,
            &comp,
            crate::edits::Precompose {
                layers: &layer_ids,
                name,
                leave_attributes,
                adjust_duration,
                group: group.map(|g| g.id),
                keep_group: group.is_none_or(|g| g.whole),
                source_length: &length,
                source_size: &|src| {
                    LayerReference::new(self.project, self.id, src.id).source_size(src)
                },
            },
        )
        .map_err(|e| match e {
            lumit_core::ops::OpError::UnknownLayer => BridgeError::InvalidLayer,
            lumit_core::ops::OpError::InvalidSpan => BridgeError::InvalidTime,
            e => BridgeError::OpError(e),
        })?;
        lumit_render::passes::follow_link_copies(&doc, &comp, &mut ops);
        crate::editorial_placement::separate_precomposed_sound(&doc, &comp, layer_id, &mut ops)?;
        self.commit(lumit_core::ops::Op::Batch { ops })?;
        Ok(LayerReference::new(self.project, self.id, layer_id))
    }

    /// Whether [`Self::precompose`] with these arguments would have to copy
    /// layers to keep a parent or matte link: a packed layer leans on one left
    /// outside, or one left outside leans on a packed layer. The dialogue asks
    /// before it goes ahead.
    #[frb(sync)]
    pub fn precompose_splits_links(
        &self,
        layer_ids: Vec<Uuid>,
        leave_attributes: bool,
    ) -> Result<bool, BridgeError> {
        let comp = self.composition()?;
        let ids: Vec<Uuid> = comp
            .layers
            .iter()
            .filter(|l| layer_ids.contains(&l.id))
            .map(|l| l.id)
            .collect();
        // A single layer that leaves its attributes behind keeps its links on
        // the Precomp layer, which stands in its place under its id.
        if leave_attributes && ids.len() == 1 {
            return Ok(false);
        }
        Ok(!crate::edits::link_copies(&comp.layers, &ids).is_empty())
    }

    /// Add a Text layer with the "Text" starter document, centred.
    #[frb(sync)]
    pub fn add_text_layer(&self, row: Option<u32>) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let layer = text::starter(&comp, "Text".into());
        self.add_at(layer, row)
    }

    /// Add a Shape layer holding `contents`, at the top of the stack.
    ///
    /// The art is in the layer's own coordinates, and the layer is placed so
    /// that art lands where it was drawn: the anchor sits on the art's own
    /// top-left corner and Position carries it to the same place in the comp.
    /// A shape tool that dragged a rectangle across the picture therefore makes
    /// a layer whose rectangle is exactly where the drag was.
    #[frb(sync)]
    pub fn add_shape_layer(
        &self,
        name: String,
        contents: Vec<crate::api::layer::BridgeShapeItem>,
    ) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        self.add_at(shape_artwork::layer(&comp, name, &contents)?, None)
    }

    /// Add a text layer **where the Type tool clicked**, already holding the
    /// document it should hold, as one op.
    ///
    /// The tool used to make a layer and then correct it: `add_text_layer`
    /// starts a layer saying "Text" in the middle of the composition, and the
    /// tool then wrote an empty line into it and moved it to the click. Three
    /// ops for one gesture, so `Ctrl+Z` walked back through two states nobody
    /// had ever seen — an empty box, then the word "Text" — before the layer
    /// finally went away. One op is one undo step, and undoing it removes the
    /// layer, which is what making a layer means.
    ///
    /// The anchor sits on the **left end of the baseline**, so what is typed
    /// runs to the right of the point clicked and sits on it rather than
    /// straddling it. It is recentred on the finished line when the edit ends.
    #[frb(sync)]
    pub fn add_text_layer_at(
        &self,
        document: crate::api::assets::BridgeTextDocument,
        x: f64,
        y: f64,
    ) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        self.add_at(text::at(&comp, document, x, y)?, None)
    }

    /// Add a Camera layer looking at the comp centre from the After Effects
    /// 50 mm distance, `comp width × 50/36`, so a fresh camera changes no
    /// picture (docs/impl/camera.md §1).
    #[frb(sync)]
    pub fn add_camera_layer(&self, row: Option<u32>) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        self.add_at(
            crate::edits::fresh_camera(&comp, "Camera".into(), None),
            row,
        )
    }

    /// Add a Light layer.
    ///
    /// `kind` is 0 point, 1 spot, 2 area, 3 parallel, 4 ambient — an integer
    /// rather than the enum because that is the shape every other frb choice
    /// takes. As in After Effects, the light stands in front of the comp, up
    /// and to one side, aimed at its centre: one at the centre in the comp's
    /// own plane would only graze the layers it is meant to light. Every kind is given
    /// an area light's size, a fifth of the comp: a light with no size would
    /// draw exactly as a point one if it is made an area light later.
    #[frb(sync)]
    pub fn add_light_layer(
        &self,
        kind: u32,
        row: Option<u32>,
    ) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        self.add_at(Self::light_layer(&comp, kind), row)
    }

    /// Add an Adjustment layer: a comp-sized effect container with no source of
    /// its own, centred so scale and rotation pivot about the middle.
    #[frb(sync)]
    pub fn add_adjustment_layer(&self, row: Option<u32>) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        self.add_at(crate::edits::adjustment_layer(&comp), row)
    }

    /// Add a Null layer: an invisible layer with no source of its own, carrying
    /// only a transform, for parenting rigs. It has no size, so only its
    /// position is centred and the anchor stays at the origin.
    #[frb(sync)]
    pub fn add_null_layer(&self, row: Option<u32>) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        self.add_at(crate::edits::null_layer(&comp), row)
    }

    /// Add an empty Sequence layer — a clip row spanning the comp.
    #[frb(sync)]
    pub fn add_sequence_layer(&self, row: Option<u32>) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let layer = crate::edits::base_layer(
            lumit_core::edits::layers::track_name(
                comp.layers.iter().map(|l| l.name.as_str()),
                false,
            ),
            lumit_core::model::LayerKind::Sequence {
                clips: Default::default(),
            },
            comp.duration.0,
            crate::edits::centred_transform(
                f64::from(comp.width),
                f64::from(comp.height),
                comp.width,
                comp.height,
            ),
        );
        self.add_at(layer, row)
    }

    /// Paste a layer copied by [`crate::api::layer::LayerReference::copy_layer`]
    /// into this composition, at the top of the stack.
    ///
    /// `at_frame` is where the layer's **in point** lands: the playhead, in the
    /// ordinary case. `None` keeps the time it was copied at, which is the
    /// setting for putting the same layer at the same moment in a second comp —
    /// the two paste behaviours the owner asked for, decided by the caller
    /// rather than by a mode this end has to remember.
    ///
    /// Whichever is chosen, the layer moves as one: in point, out point and
    /// `start_offset` all shift together (`lumit_core::edit_layer_span`'s
    /// `MoveIn`, the same rule the `[` key follows), so its keyframes and the
    /// source frames it shows travel with it rather than sliding against it.
    ///
    /// **What is not copied is a reference to something that is not here.** The
    /// pasted layer gets a fresh id and fresh effect ids — two layers sharing an
    /// id would make every op that names one ambiguous — and its parent and
    /// track matte are kept only when they still name a layer in *this* comp.
    /// A parent that came from another composition is dropped rather than left
    /// dangling: a layer parented to nothing visible would be a puzzle, and
    /// re-parenting is one drag.
    #[frb(sync)]
    pub fn paste_layer(
        &self,
        text: String,
        at_frame: Option<i64>,
    ) -> Result<LayerReference, BridgeError> {
        self.edit_layers(
            Vec::new(),
            layer_edit::BridgeLayerEdit::Paste {
                documents: vec![text],
                at_frame,
            },
            None,
        )?
        .pop()
        .ok_or(BridgeError::InvalidLayer)
    }

    /// Whether this comp nests another composition, which is when Duplicate
    /// asks whether the copy shares it or gets its own.
    #[frb(sync)]
    pub fn has_nested_comps(&self) -> Result<bool, BridgeError> {
        let doc = self.document()?;
        Ok(!crate::edits::nested_comps(&doc, &*self.composition()?).is_empty())
    }

    /// **Duplicate**: a copy of this comp under a free name ("Scene copy"),
    /// filed beside it, keeping everything it holds: layers, node graph,
    /// positions, markers and work area.
    ///
    /// The nested comps are shared with the original unless `separate` asks
    /// for copies, which go all the way down, one copy per comp however often
    /// it is used. Every layer, effect and box in a copy gets a fresh id, so
    /// nothing is mistaken for its original. One undo step.
    #[frb(sync)]
    pub fn duplicate(&self, separate: bool) -> Result<CompositionReference, BridgeError> {
        let doc = self.document()?;
        let (id, ops) = duplicate::ops(&doc, self.id, separate)?;
        self.commit(lumit_core::ops::Op::Batch { ops })?;
        Ok(CompositionReference::new(self.project, id))
    }

    /// Insert `layer` on `row`, soloed if the comp is showing only soloed
    /// layers ([`crate::edits::solo_on_arrival`]).
    #[frb(ignore)]
    pub(crate) fn add_at(
        &self,
        mut layer: lumit_core::model::Layer,
        row: Option<u32>,
    ) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        if !matches!(layer.kind, lumit_core::model::LayerKind::Sequence { .. }) {
            size_new_artwork(&comp, &mut layer)?;
        }
        crate::edits::solo_on_arrival(&mut layer, comp.layers.iter());
        let id = layer.id;
        self.commit(lumit_core::ops::Op::AddLayer {
            comp: self.id,
            index: insert_row(row, comp.layers.len()),
            layer: Box::new(layer),
        })?;
        Ok(LayerReference::new(self.project, self.id, id))
    }

    /// Place `footage` into this composition as a new top layer.
    ///
    /// The layer's span is the media's own duration in comp frames, and its
    /// transform is anchored on the media's own centre at the comp centre,
    /// so a placed clip appears centred and pivots about its middle. Both fall
    /// back to the comp's duration and size when the media cannot be probed —
    /// a missing file still places, so the user can relink it rather than being
    /// unable to add it at all.
    ///
    /// The duration comes from the container's real `duration_seconds`, not from
    /// a frame count: audio-only media has no video frame count or rate, and
    /// reconstructing seconds from those silently clamped such a clip to one frame.
    #[frb(sync)]
    /// Place `footage` in this composition as a new layer.
    ///
    /// A video marked with In and Out on the source side brings only that
    /// stretch, its In on the composition's start.
    ///
    /// `arrival` is the setting beside it, *Several audio streams arrive as*:
    /// what a file with more than one audio stream becomes. Left out, it is
    /// the first stream on the one layer, as a file with one stream arrives.
    /// Mixed, the one layer sounds them all. Split, each stream after the
    /// first is an Audio layer of its own directly below, in the same undo
    /// step.
    pub fn add_footage_layer(
        &self,
        footage: &FootageReference,
        row: Option<u32>,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<(), BridgeError> {
        self.place_footage(footage, false, row, arrival)
    }

    /// Add **the sound of** this footage item as its own layer: an
    /// Audio layer.
    ///
    /// The layer keeps the footage item as its source — its waveform, its
    /// Volume and its mixing are the ones a Footage layer already has — and
    /// simply never draws. For a music file that is the only sensible shape,
    /// and [`Self::add_footage_layer`] reaches it on its own. This call is for
    /// the other case: a video file whose picture is not wanted on this row, so
    /// its sound can be cut, faded and keyframed by itself.
    ///
    /// One undo step like every other placement. `arrival` is as for
    /// [`Self::add_footage_layer`].
    pub fn add_audio_layer(
        &self,
        footage: &FootageReference,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<(), BridgeError> {
        self.place_footage(footage, true, None, arrival)
    }

    #[frb(ignore)]
    fn place_footage(
        &self,
        footage: &FootageReference,
        audio_only: bool,
        row: Option<u32>,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<(), BridgeError> {
        self.place_items(
            vec![crate::api::project_item::ItemReference::Footage(
                footage.clone(),
            )],
            crate::api::place::BridgeLayerPlacement {
                audio_only,
                row,
                arrival,
                ..Default::default()
            },
        )?;
        Ok(())
    }

    #[frb(ignore)]
    pub(crate) fn marked_stretch(
        doc: &lumit_core::model::Document,
        comp: &lumit_core::model::Composition,
        item: Uuid,
        whole: lumit_core::time::Rational,
    ) -> Option<(
        lumit_core::time::Rational,
        lumit_core::time::Rational,
        lumit_core::time::Rational,
    )> {
        Self::trimmed_span(doc.footage_trims.get(&item)?, comp, whole)
    }

    #[frb(ignore)]
    fn trimmed_span(
        trim: &lumit_core::model::FootageTrim,
        comp: &lumit_core::model::Composition,
        whole: lumit_core::time::Rational,
    ) -> Option<(
        lumit_core::time::Rational,
        lumit_core::time::Rational,
        lumit_core::time::Rational,
    )> {
        let (start, end) = trim.span(whole)?;
        let length = lumit_core::time::CompTime(end.checked_sub(start).ok()?);
        let frames = comp.frame_rate.nearest_frame_at(length).max(1);
        let length = comp.frame_rate.time_of_frame(frames).ok()?.0;
        Some((start, start.checked_add(length).ok()?, length))
    }

    /// The layers placing footage item `item` in `comp` makes, before anything
    /// is added: the layer itself, and each sound row split off beside it.
    /// What [`Self::add_footage_layer`] adds, and what a script adds too.
    #[frb(ignore)]
    pub(crate) fn footage_layers<'a>(
        sources: &mut crate::editorial_placement::sources::Sources<'a>,
        doc: &'a lumit_core::model::Document,
        comp: &lumit_core::model::Composition,
        item: Uuid,
        audio_only: bool,
        arrival: crate::api::streams::BridgeStreamsArrival,
    ) -> Result<(lumit_core::model::Layer, Vec<lumit_core::model::Layer>), BridgeError> {
        Self::footage_layers_for_drop(sources, doc, comp, item, audio_only, arrival, None)
    }

    #[frb(ignore)]
    pub(crate) fn footage_layers_for_drop<'a>(
        sources: &mut crate::editorial_placement::sources::Sources<'a>,
        doc: &'a lumit_core::model::Document,
        comp: &lumit_core::model::Composition,
        item: Uuid,
        audio_only: bool,
        arrival: crate::api::streams::BridgeStreamsArrival,
        source_drag: Option<crate::api::footage::BridgeSourceDrag>,
    ) -> Result<(lumit_core::model::Layer, Vec<lumit_core::model::Layer>), BridgeError> {
        use lumit_core::sequence::{Clip, ClipSource};
        let Some(lumit_core::model::ProjectItem::Footage(f)) = doc.item(item) else {
            return Err(BridgeError::InvalidItem);
        };
        if lumit_scene::is_model(f.media.on_disk()) {
            return Ok((crate::api::model::dropped_layer(comp, f), Vec::new()));
        }

        let source = sources.get(doc, ClipSource::Footage(item));
        let (out, nat_w, nat_h) = source.span_and_size(comp);
        // Media with no picture at all can only ever be an Audio layer, so
        // it becomes one whichever route placed it — the caller does not
        // have to know what the file turned out to hold. A deliberate
        // "sound only" placement says so instead.
        use crate::api::footage::BridgeSourceStreams;
        let streams = source_drag.map(|drag| drag.streams);
        let picture_only = streams == Some(BridgeSourceStreams::Video);
        if picture_only && (!source.picture() || audio_only)
            || streams == Some(BridgeSourceStreams::Audio) && !source.sound()
        {
            return Err(BridgeError::InvalidItem);
        }
        let audio_only =
            audio_only || !source.picture() || streams == Some(BridgeSourceStreams::Audio);
        let runs = source.runs();

        let zero = lumit_core::time::Rational::ZERO;
        let marks = source_drag.map(|s| s.trim.read()).transpose()?;
        let marked = (!source.still()).then(|| {
            if let Some(trim) = marks.as_ref() {
                Self::trimmed_span(trim, comp, out)
            } else {
                Self::marked_stretch(doc, comp, item, out)
            }
        });
        let (source_in, source_out, out) = marked.flatten().unwrap_or((zero, out, out));

        // What the layer sounds, and what each row split off beside it
        // does: nothing beside it unless the file has several streams and
        // they were asked for apart.
        let streams = source.streams();
        let sounds = if picture_only {
            Vec::new()
        } else {
            arrival.sounds(streams.len())
        };
        let separate = !audio_only && !streams.is_empty();
        let (first, rest) = match (separate, sounds.split_first()) {
            (true, _) => (Default::default(), sounds.as_slice()),
            (false, Some((first, rest))) => (first.clone(), rest),
            (false, None) => (Default::default(), &[][..]),
        };
        // A stream on a row of its own is the same stretch of the file
        // as the picture, so the two are linked as a cut's are.
        let link = (!rest.is_empty()).then(Uuid::now_v7);
        let sequenced = runs || !streams.is_empty();
        let clip_of = |plays: &lumit_core::model::AudioStreams| {
            let mut clip = Clip::new(ClipSource::Footage(item), source_in, source_out, zero, out);
            clip.audio_streams = plays.clone();
            clip.link = link;
            clip
        };

        let kind = if sequenced {
            let mut first = clip_of(&first);
            first.audible = audio_only;
            lumit_core::model::LayerKind::Sequence {
                clips: vec![first].into(),
            }
        } else {
            lumit_core::model::LayerKind::Footage { item }
        };

        let mut layer = crate::edits::base_layer(
            f.name.clone(),
            kind,
            out,
            crate::edits::centred_transform(nat_w, nat_h, comp.width, comp.height),
        );
        layer.audio_only = audio_only;
        if !sequenced {
            layer.audio_streams = first;
            // Layer time is source time, so the In lands on comp 0.
            if let Ok(back) = source_in.checked_neg() {
                layer.start_offset = lumit_core::time::CompTime(back);
            }
        }
        crate::edits::solo_on_arrival(&mut layer, comp.layers.iter());

        let beside: Vec<lumit_core::model::Layer> = rest
            .iter()
            .map(|plays| {
                let mut sound = layer.clone();
                sound.id = Uuid::now_v7();
                sound.audio_only = true;
                if let [place] = plays.places() {
                    sound.name = crate::streams::split_name(&f.name, *place, &streams);
                }
                sound.kind = lumit_core::model::LayerKind::Sequence {
                    clips: vec![clip_of(plays)].into(),
                };
                sound.label = 1;
                // Asked again, as an Audio layer: it counts every solo in
                // the comp, where a layer with a picture counts the ones
                // that draw.
                crate::edits::solo_on_arrival(&mut sound, comp.layers.iter());
                sound
            })
            .collect();
        Ok((layer, beside))
    }
}
