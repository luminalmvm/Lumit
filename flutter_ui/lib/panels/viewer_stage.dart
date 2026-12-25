
// Aliased, and not as `ui`: this file already calls the session state `ui`, and
// a local of that name would shadow the prefix where it is needed.
import 'dart:async';
import 'dart:collection';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as dartui;

import 'package:flutter/foundation.dart' show listEquals, setEquals;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/state/copies.dart' show shownLayerName;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/src/rust/api/wireframes.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/animated_mask_paths.dart';
import '../state/comp_time.dart'
    show sampledExpression, sampledOrientation, sampledScalar, timeOfFrame;
import '../state/layer_bounds.dart'
    show captionGeometry, shapeContentsBounds, shapeContentsRect, textLayerBounds;
import '../shell/settings_window_frb.dart'
    show SettingsPage, showSettingsWindowFrb;
import '../shell/tool_bar_frb.dart';
import '../state/scene_layers.dart';
import '../state/share.dart';
import '../state/view_projection.dart' show flatView;
import '../state/tools.dart';
import '../state/workspace.dart' show ViewerOverlays, ViewerReach;
import '../theme/theme.dart';
import 'graph_maths.dart' show rationalSeconds;
import 'viewer_texture_controller.dart';
import 'viewer_picture.dart'
    if (dart.library.js_interop) 'viewer_picture_web.dart';
import '../widgets/controls.dart';
import 'artwork_target.dart';
import 'picture_crop.dart';
import 'viewer_artwork.dart';
import 'viewer_clip_tools.dart';
import 'layer_fold_frb.dart' show shapeItemWith;
import 'shape_entries.dart';
import 'viewer_anchor.dart';
import 'viewer_camera.dart';
import 'viewer_dropper_layer.dart';
import 'viewer_grade.dart';
import 'viewer_grade_grid.dart';
import 'viewer_grade_windows.dart';
import '../state/dock.dart' show WorkspacePreset;
import 'viewer_effect_drop.dart';
import 'viewer_effect_points.dart';
import 'effect_param_row_frb.dart' show EffectStackEditor;
import 'viewer_mesh_warp.dart';
import 'viewer_particle_wires.dart';
import 'viewer_noise_sample.dart';
import 'viewer_follow.dart';
import 'viewer_part_gizmo.dart';
import 'viewer_gizmo.dart';
import 'viewer_gizmo_3d.dart'
    show
        Vec3,
        gizmoAxisColours,
        mul3,
        rowsTurn,
        transpose3,
        turnOf,
        turnOfAe;
import 'viewer_layer_map.dart';
import 'viewer_menus.dart';
import 'viewer_motion_grips.dart';
import 'viewer_overlays.dart';
import 'viewer_paint.dart';
import 'viewer_prefix_chip.dart';
import 'viewer_puppet.dart';
import 'viewer_range_handles.dart';
import 'viewer_region.dart';
import 'viewer_rotate.dart';
import 'viewer_roto.dart';
import 'viewer_rulers.dart';
import 'viewer_shape3d.dart';
import 'viewer_shape_layer.dart';
import 'viewer_shapes.dart';
import 'viewer_tool_cursor.dart';
import 'viewer_stabilise.dart';
import 'viewer_track.dart';
import 'viewer_type.dart';
import 'viewer_zoom.dart';

// The channel a view is showing is per-view state and lives with the rest of
// it; re-exported here because every panel that draws a picture imports this.
export '../state/viewer_view.dart' show ViewerChannel;
import '../state/viewer_view.dart' show ViewerChannel;

class _BoxesWhenRead extends ListBase<LayerBox> {
  final List<LayerBox> Function() _walk;
  late final List<LayerBox> _held = _walk();

  _BoxesWhenRead(this._walk);

  @override
  int get length => _held.length;

  @override
  set length(int _) => throw UnsupportedError('read only');

  @override
  LayerBox operator [](int index) => _held[index];

  @override
  void operator []=(int index, LayerBox value) =>
      throw UnsupportedError('read only');
}

/// What is painted around the picture.
///
/// Neutral by default, and deliberately so: a grade cannot be judged against a
/// tinted surround, which is why the theme carries `viewerSurround` as a grey
/// no scheme colours (docs/15-DESIGN §2.1/§11). The Appearance toggle exists
/// because a neutral rectangle in the middle of a themed shell is something
/// people reasonably want to switch off — the same shape of answer the scopes
/// toggle gives.
Color viewerSurroundFor(LumitTheme t, {bool themed = false}) =>
    themed ? t.surface0 : t.viewerSurround;

class ViewerStage extends StatelessWidget {
  final CompositionReference comp;
  final LumitUiState uiState;

  final int viewId;

  final Rect fitted;

  /// Where the picture is drawn, when it reaches past the comp: a 3D
  /// viewport's fills its pane. Null is [fitted]. A viewport drawn as lines
  /// only has no picture at all.
  final Rect? pictureRect;
  final bool showPicture;
  final bool grid;

  final ViewerOverlays overlays;

  /// The boundary the panel photographs for a snapshot — round the picture
  /// alone, so the marks over it are not in the photograph.
  final GlobalKey pictureKey;

  /// The stored snapshot, while the Show button is held; null the rest of the
  /// time, which is nearly always.
  final dartui.Image? snapshot;

  /// Which slice of the picture that snapshot is, in fractions of the picture's
  /// rectangle: the whole of it unless it was taken while zoomed in,
  /// where it is the part that was on screen. Null when nothing is stored.
  final Rect? snapshotArea;

  /// In a compare against the snapshot, how far across the stage the live
  /// picture reaches, as a fraction; the snapshot shows after it. Null draws
  /// the whole snapshot.
  final double? snapshotFrom;

  final bool wireframes;
  final ViewerChannel channel;

  /// The comp's own pixel size, measured once by the panel.
  final BridgeCompSize compSize;

  /// The comp's footage layers' sources, read by the panel once per rebuild —
  /// not here, where playback would re-read them per frame.
  final List<FootageReference> footage;
  final ValueChanged<Offset> onPan;
  final VoidCallback onChanged;

  /// The Zoom tool's two gestures, applied by the panel because only it
  /// holds the magnification.
  final void Function(Offset at, {required bool out}) onZoomAt;
  final void Function(Rect box, {required bool out}) onZoomBox;

  final ViewerMenuHost menus;

  const ViewerStage({
    super.key,
    required this.comp,
    required this.viewId,
    required this.uiState,
    required this.fitted,
    this.pictureRect,
    this.showPicture = true,
    required this.grid,
    required this.overlays,
    required this.pictureKey,
    required this.snapshot,
    required this.snapshotArea,
    this.snapshotFrom,
    required this.wireframes,
    required this.channel,
    required this.compSize,
    required this.footage,
    required this.onPan,
    required this.onChanged,
    required this.onZoomAt,
    required this.onZoomBox,
    required this.menus,
  });

  /// The tracked layer whose solved point cloud is drawn, and whether it is
  /// also the one taking clicks (docs/07 §2.3.6).
  ///
  /// Found in the read model the panel already holds: of the layers carrying
  /// an **enabled** Camera track whose Show points is on, the first selected
  /// one, else the first at the playhead. No bridge call, and no per-paint
  /// walk of anything the engine owns.
  ({LayerReference layer, bool selecting})? _cloud() {
    final picked = uiState.selectedLayerIds;
    final frame = uiState.playheadFrame.value;
    ({LayerReference layer, bool selecting})? first;
    for (final entry in uiState.model.heldLayers) {
      for (final fx in entry.info.effects) {
        if (fx.name != 'camera_track' || !fx.enabled) continue;
        var show = false;
        for (final v in fx.values) {
          if (v.id != 'show_points') continue;
          if (v.value case BridgeEffectValue_Bool(:final field0)) show = field0;
        }
        if (!show) continue;
        if (picked.contains(entry.layer.internallayerId)) {
          return (layer: entry.layer, selecting: true);
        }
        if (!uiState.covers(entry, frame)) continue;
        first ??= (layer: entry.layer, selecting: false);
      }
    }
    return first;
  }

  /// The Stabilise whose points are drawn, and whether its layer is the one
  /// taking clicks: of the enabled ones taking the shake out with Show points
  /// on, the first on a selected layer, else the first. From the read model,
  /// as the cloud's layer is.
  ({LayerReference layer, UuidValue effect, double size, bool selecting})?
      _stabilised() {
    final picked = uiState.selectedLayerIds;
    ({LayerReference layer, UuidValue effect, double size, bool selecting})?
        first;
    for (final entry in uiState.model.heldLayers) {
      for (final fx in entry.info.effects) {
        if (fx.name != 'stabilise' || !fx.enabled) continue;
        var show = false;
        var reverse = false;
        var size = 100.0;
        for (final v in fx.values) {
          switch (v.value) {
            case BridgeEffectValue_Bool(:final field0)
                when v.id == 'show_points':
              show = field0;
            case BridgeEffectValue_Choice(:final field0) when v.id == 'mode':
              reverse = field0 == 1;
            case BridgeEffectValue_Float(
                  field0: BridgeScalar_Static(:final field0)
                ) when v.id == 'point_size':
              size = field0;
            default:
          }
        }
        if (!show || reverse) continue;
        final found = (
          layer: entry.layer,
          effect: fx.id,
          size: size,
          selecting: picked.contains(entry.layer.internallayerId),
        );
        if (found.selecting) return found;
        first ??= found;
      }
    }
    return first;
  }

  /// The Roto brush on the **selected** layer, which picture it is drawing, and
  /// what its base frame is seeded from. Null when the selection carries none,
  /// which is what makes the Roto tools say so rather than swallowing a
  /// scribble.
  ///
  /// From the read model, which already carries every layer's every
  /// effect with its values — so the overlay's target costs no bridge call, and
  /// the first enabled instance wins because a second Roto brush on one layer is
  /// two mattes and the scribble has to belong to one of them.
  RotoTarget? _roto({BridgeClip? clip}) {
    final picked = uiState.selectedLayerIds;
    for (final entry in uiState.model.heldLayers) {
      if (!picked.contains(entry.layer.internallayerId)) continue;
      for (final fx in clip?.effects ?? entry.info.effects) {
        if (fx.name != 'roto_brush' || !fx.enabled) continue;
        var view = 0;
        var seed = 0;
        for (final v in fx.values) {
          if (v.value case BridgeEffectValue_Choice(:final field0)) {
            if (v.id == 'view') view = field0;
            if (v.id == 'seed') seed = field0;
          }
        }
        return (effect: fx.id, view: view, seed: seed);
      }
    }
    return null;
  }

  /// The pose this Viewer is looked at through, null for the comp's own
  /// camera. The one place the overlays read it.
  BridgeCameraPose? _viewPose() => uiState.viewPoseOf(viewId);

  LayerBox? _pictureBox(ViewerClipTarget pick, List<LayerBox> boxes, int frame) {
    final row = boxes.where((b) => b.layer == pick.layer).firstOrNull;
    final placement = uiState.model.placement(pick.clip.toString());
    final clip = placement?.clip;
    final content = clip?.placementTransform;
    if (row == null || row.map.projected || content == null || clip == null ||
        frame < clip.startFrame || frame >= clip.endFrame) {
      return null;
    }
    final tf = uiState.liveTransforms.value[clip.id] ?? content.transform;
    final time = timeOfFrame(comp, frame);
    double at(BridgeScalar s) => s is BridgeScalar_Static
        ? s.field0 : sampledScalar(s, time);
    final rotation = at(tf.rotation);
    final source = Size(content.width, content.height);
    return LayerBox(
      layer: row.layer, id: row.id, clipId: clip.id,
      map: clipPlacementMap(content, tf, time, row: row.map),
      sizing: content.factors,
      bounds: source,
      frameBounds: transformCropRect(placement!.entry, source, () => time,
          uiState.model.heldRevision, clip: clip),
      puppet: content.puppet,
      masks: [
        for (final mask in content.masks)
          switch (uiState.animatedMaskPaths.pathOf(clip.id, mask.id)) {
            final live? => maskWithVertices(mask, live),
            _ => mask,
          }
      ],
      draggable: tf.positionX is! BridgeScalar_Expression && tf.positionY is! BridgeScalar_Expression,
      scalable: tf.scaleX is! BridgeScalar_Expression && tf.scaleY is! BridgeScalar_Expression &&
          tf.rotation is! BridgeScalar_Expression,
      rotationDegrees: rotation, transform: tf,
    );
  }

  /// Every layer of the comp with its box, top of the stack first — what the
  /// gizmo hit-tests, outlines and drags.
  ///
  /// Built from the read model, so this costs no bridge calls per
  /// paint. Two kinds are left out on purpose: a Camera has no picture to put
  /// a box round, and **a layer switched off is not on the picture at all**,
  /// so it gets no wireframe and takes no click. Switching a layer's eye off
  /// is how you get it out of the way; a box round something invisible, and a
  /// click that selected it, put it right back in the way. A locked layer is
  /// left out for the same reason, so a click goes through to the one behind.
  ///
  /// A keyed transform channel is read **at the playhead**, through the same
  /// batched sampler the Timeline's rows use, so an animated layer's box sits
  /// where the picture has it and can be picked there. The sampler holds its
  /// answers per frame and per document, so a hover still asks nothing; only
  /// a playhead move or an edit costs the one crossing the rows already make.
  List<LayerBox> _boxes({bool locked = false, ViewerArtwork? artwork}) {
    if (fitted.isEmpty) return const [];
    final model = uiState.model;
    // The held copy, not a checked one: this runs on every rebuild, and
    // a pan rebuilds on every movement of the pointer. A change to the document
    // refreshes the model and repaints this from the new one, so checking here
    // only asked the engine a question the answer to which was always no.
    final revision = model.heldRevision;
    // Where the keyed masks actually are at the frame on screen. Held
    // against the document and the playhead, so this costs nothing on a hover
    // and re-asks only when one of the two has moved — and only when a mask
    // whose shape is **drawn** is actually path-animated. Both halves of that
    // are known here for free: the read model carries every mask's `pathKeys`,
    // and a mask outline is drawn only on an outlined layer
    // ([LumitUiState.outlinedLayerIds], which the gizmo picks its boxes with).
    //
    // Asking regardless was ~0.7 ms of *every frame of every scrub* on the
    // owner's project — a sixth of a frame's budget spent interpolating three
    // masks nothing on screen was going to draw (ui-performance §3.4, §4.5).
    // A keyed mask on an outlined layer is still asked per frame, because its
    // vertices genuinely differ frame by frame; that is the whole point. A
    // keyed shape path comes back with them, for the same reason.
    final outlined = artwork == null
        ? uiState.outlinedLayerIds
        : {artwork.layer.internallayerId.toString()};
    final frame = artwork?.shownFrame() ?? uiState.playheadFrame.value;
    final comp = artwork?.source ?? this.comp;
    BridgeRational timeOf(LayerReference layer) => artwork == null ? uiState.timeOn(layer, comp) : timeOfFrame(comp,frame);
    double secondsOf(LayerReference layer) => rationalSeconds(timeOf(layer));
    final boundsSize = artwork?.sourceSize ?? compSize;
    final animatedMaskPaths = artwork?.animatedMaskPaths ?? uiState.animatedMaskPaths;
    final entries = artwork == null
        ? model.heldLayers
        : [BridgeLayerEntry(layer: artwork.layer, info: artwork.info)];
    final picked = artwork == null ? selectedViewerClip(uiState) : null;
    final clipMasks = picked == null ? null :
        model.placement(picked.clip.toString())?.clip.placementTransform?.masks;
    animatedMaskPaths.refresh(
      comp: comp,
      frame: frame,
      revision: revision,
      anyAnimated: (clipMasks?.any((mask) => mask.pathKeys.isNotEmpty) ?? false) || entries.any((entry) =>
          outlined.contains(entry.layer.internallayerId.toString()) &&
              entry.info.masks.any((mask) => mask.pathKeys.isNotEmpty)),
    );
    final viewScale = compSize.width == 0 ? 1.0 : fitted.width / compSize.width;
    // Where the playhead is in seconds, which is the clock a shape item's keys
    // cross the bridge on: a keyed repeater's copies are part of the layer's
    // box, so the wireframe has to be measured at the frame on screen.
    bool isStill(BridgeScalar s) => s is BridgeScalar_Static;
    // The exact comp time, asked for only once a keyed channel needs it: a
    // comp with nothing animated pays for no frame conversion at all.
    late final at = timeOfFrame(comp, frame);
    final byId = {
      for (final entry in entries) entry.layer.internallayerId: entry
    };
    double? onCurve(LayerReference layer, BridgeTransformProp prop) {
      final id = layer.internallayerId;
      final entry = byId[id];
      if (entry == null ||
          !entry.info.transform.curvedPath ||
          uiState.liveTransforms.value.containsKey(id)) {
        return null;
      }
      final axis = switch (prop) {
        BridgeTransformProp.positionX => 0,
        BridgeTransformProp.positionY => 1,
        BridgeTransformProp.positionZ => 2,
        _ => null,
      };
      if (axis == null) return null;
      final path = uiState.motionPaths.pathOf(layer, revision: revision);
      if (path == null) return null;
      final i = frame - path.firstFrame;
      if (i < 0 || 2 * i + 1 >= path.samples.length) return null;
      if (axis < 2) return path.samples[2 * i + axis];
      return i < path.depths.length ? path.depths[i] : null;
    }

    final solo = model.heldLayers.any((e) =>
        e.info.switches.solo &&
        e.info.kind != BridgeLayerKind.audio &&
        e.info.kind != BridgeLayerKind.bus);

    double read(BridgeScalar s, LayerReference layer,
            BridgeTransformProp prop) =>
        (onCurve(layer, prop) ??
            switch (s) {
              BridgeScalar_Static(:final field0) => field0,
              // An expression needs the layer and the row it runs on, or the
              // box stays behind while the picture moves.
              BridgeScalar_Expression() => sampledExpression(
                  s, timeOf(layer), layer, revision,
                  row: BridgeExpressionRow.transform(prop)),
              _ => sampledScalar(s, timeOf(layer)),
            }) -
        uiState.animatedMaskPaths.shiftIn(layer.internallayerId, prop);

    // How the picture sees the comp's 3D space. Asked of the engine only once
    // a 3D box is drawn or aimed at, and held until the frame, the document
    // or the view moves.
    List<double> rows() => uiState.viewProjections.of(
          comp: comp,
          viewId: viewId,
          frame: frame,
          revision: revision,
          generation: uiState.solveLanded.value,
          view: _viewPose(),
        );
    BridgeTransform transformOf(BridgeLayerEntry a) =>
        uiState.liveTransforms.value[a.layer.internallayerId] ??
        a.info.transform;
    final out = <LayerBox>[];
    // An environment light is nowhere, and the picture it reads is never
    // drawn, so neither has a box to pick or move.
    final surround = [
      for (final e in entries)
        if (e.info.light?.kind == BridgeLightKind.environment) e.info.light?.source
    ];
    for (final entry in entries) {
      if (entry.info.kind == BridgeLayerKind.camera) continue;
      if (entry.info.light?.kind == BridgeLightKind.environment) continue;
      if (surround.contains(entry.layer.internallayerId)) continue;
      // Nor does a layer that only makes a sound: a box the size of the comp
      // round nothing, and a click on the picture that picked it.
      if (!(entry.info.kind == BridgeLayerKind.nullLayer || uiState.model.media.hasPicture(entry))) continue;
      if (!entry.info.switches.visible) continue;
      if (entry.info.switches.locked && !locked) continue;
      // A value scrub in the property rows previews the picture at a
      // provisional transform while the document still holds the old one, so
      // the box is drawn from that same provisional value and the two move
      // together (the reasoning [LumitUiState.liveRotations] sets out, for the
      // rows rather than the on-picture tools). Absent whenever nothing is
      // being dragged, which is nearly always.
      final tf = transformOf(entry);
      final positionStill = isStill(tf.positionX) && isStill(tf.positionY);
      final light = entry.info.kind == BridgeLayerKind.light;
      final cube = uiState.layerBounds.modelBoxOf(entry,
          revision: revision,
          frame: frame,
          outlined: outlined.contains(entry.layer.internallayerId.toString()));
      BridgeOrientTurn? turnOf(BridgeLayerEntry e) => uiState.orientTurns.of(e,
          frame: frame,
          revision: revision,
          generation: uiState.solveLanded.value);
      final placed = layerMapOf(entry, byId, transformOf, read,
          origin: fitted.topLeft,
          viewScale: viewScale,
          view: rows,
          time: timeOf,
          orientTurn: turnOf,
          cameraPose: (camera) => uiState.cameraPoses.ownOf(camera.layer,
              id: camera.layer.internallayerId,
              frame: frame,
              revision: revision,
              generation: uiState.solveLanded.value));
      final playheadSeconds = secondsOf(entry.layer);
      final live = uiState.liveText.value[entry.layer.internallayerId];
      final id = entry.layer.internallayerId;
      final timed = entry.info.kind == BridgeLayerKind.text &&
          uiState.captionTracks.owns(entry.layer.internalcompId.toString());
      final words = entry.info.textSource?.text ?? '';
      final caption = !timed ? null :
          captionGeometry(live ?? entry.info.textSource, live?.text ?? words);
      final original = live == null || caption?.paragraph == null ? null :
          captionGeometry(entry.info.textSource, words)?.paragraph;
      final shift = original == null ? Offset.zero :
          caption!.paragraph!.center - original.center;
      final stored = entry.info.kind == BridgeLayerKind.text && live == null && caption == null
          ? uiState.layerBounds.boundsOf(entry,
              compSize: boundsSize,
              revision: revision,
              t: playheadSeconds,
              frame: frame)
          : null;
      final moved = (stored == null ? Offset.zero : uiState.layerBounds.textShiftOf(id)) - shift;
      final map = moved == Offset.zero
          ? placed
          : placed.pivotedAt(placed.ax - moved.dx, placed.ay - moved.dy,
              position: Offset(placed.px, placed.py));
      final rotation =
          read(tf.rotation, entry.layer, BridgeTransformProp.rotation);
      final art = [
        for (final e in entry.info.shapeContents)
          switch (e.kind) {
            BridgeShapeEntryKind_Item(:final field0) => switch (
                  animatedMaskPaths.pathOf(id, field0.id)) {
                final keyed? => BridgeShapeEntry(
                    depth: e.depth,
                    kind: BridgeShapeEntryKind.item(
                        shapeItemWith(field0, vertices: keyed))),
                _ => e,
              },
            _ => e,
          }
      ];
        // A line being typed measures what is being typed: the
        // document holds the old one until the edit ends, so a box measured
        // from it would not grow with the words.
        // A shape layer whose shape moves is measured where the picture has
        // it, from the same art its points are drawn from.
      final source = caption?.raster ?? (live != null
            ? textLayerBounds(live)
            : (entry.info.shapeContents.items.any(shapeMoves)
                    ? shapeContentsBounds(art, t: playheadSeconds)
                    : null) ??
                stored ??
                uiState.layerBounds.boundsOf(entry,
                    compSize: boundsSize,
                    revision: revision,
                    t: playheadSeconds,
                    frame: frame));
      out.add(LayerBox(
        layer: entry.layer,
        id: id,
        map: map,
        bounds: source,
        frameBounds: transformCropRect(entry, source, () => at, revision) ?? caption?.paragraph,
        // A keyed position is dragged by its body from wherever it is
        // grabbed, as in After Effects, and takes a key at the playhead; its
        // keys can still be dragged on the motion path. Only an expression
        // leaves it no value for a drag to set, and the same holds for scale
        // and rotation.
        draggable: positionStill ||
            (tf.positionX is! BridgeScalar_Expression &&
                tf.positionY is! BridgeScalar_Expression),
        // A light is a place, with nothing to scale or turn on the picture,
        // and a model's box has no flat side for the handles.
        scalable: !light &&
            cube == null &&
            tf.scaleX is! BridgeScalar_Expression &&
            tf.scaleY is! BridgeScalar_Expression &&
            tf.rotation is! BridgeScalar_Expression,
        rotationDegrees: rotation,
        orientDegrees: turnOf(entry)?.degrees ?? 0,
        marker: light,
        cube: cube,
        cubeFrame: uiState.playheadFrame.value,
        cubeOwners: cube == null ||
                !entry.info.effects.any((fx) => fx.partOf != null)
            ? const []
            : uiState.layerBounds.boxOwnersOf(entry,
                revision: revision, frame: uiState.playheadFrame.value),
        litOwners: uiState.pickedEffects.value.layer == id.toString()
            ? {...uiState.pickedEffects.value.effects}
            : const {},
        shown: uiState.covers(entry) &&
            (!solo || entry.info.switches.solo || light),
        transform: tf,
        // The path a keyed position follows, for the layers whose outline is
        // drawn: asked once per layer per document revision and held. A 3D
        // layer moving only in depth has one too.
        motionPath: (!positionStill ||
                    (map.projected && !isStill(tf.positionZ))) &&
                outlined.contains(id.toString())
            ? uiState.motionPaths
                .pathOf(entry.layer, revision: revision)
            : null,
        // An animated mask draws where the picture has it, not where its
        // still path was last written.
        masks: [
          for (final mask in entry.info.masks)
            switch (animatedMaskPaths
                .pathOf(entry.layer.internallayerId, mask.id)) {
              final live? => maskWithVertices(mask, live),
              _ => mask,
            }
        ],
        shapeContents: art,
        pickedItem: pickedShapeItem(
          artwork?.editTarget.toLayerPaths(uiState.selectedProperties.value) ??
              uiState.selectedProperties.value,
          id,
        ),
        // Where the art's box starts, which is where the layer's pixels do.
        // Without it every drawn point sat a box away from its art. A keyed
        // path's picture is set down further on by the art's shift, which
        // the engine adds to the layer's anchor, so the origin is read that
        // much less.
        artOrigin: switch ((
          shapeContentsRect(art, t: playheadSeconds)?.topLeft,
          animatedMaskPaths.shiftOf(id),
        )) {
          (final corner?, (final dx, final dy)) =>
            Offset(corner.dx - dx, corner.dy - dy),
          _ => Offset.zero,
        },
        puppet: entry.info.puppet,
      ));
    }
    return out;
  }

  /// The selected cameras, each as a mark at its eye for the 3D handles,
  /// turned the way the engine has it aimed. A parented camera's mark is its
  /// own values inside its parents, so a drag writes its own values.
  List<LayerBox> _cameraBoxes() {
    final ids = uiState.selectedLayerIds;
    // Only the Selection and Rotation tools draw them, so nothing else asks
    // for the pose.
    if (fitted.isEmpty ||
        ids.isEmpty ||
        !wireframes ||
        !const {ToolGroup.select, ToolGroup.rotate}
            .contains(uiState.tools.tool.group)) {
      return const [];
    }
    final model = uiState.model;
    final frame = uiState.playheadFrame.value;
    double readOn(BridgeScalar s, LayerReference layer) => switch (s) {
          BridgeScalar_Static(:final field0) => field0,
          _ => sampledScalar(s, uiState.timeOn(layer, comp), on: layer),
        };
    late final byId = {
      for (final entry in model.heldLayers) entry.layer.internallayerId: entry
    };
    BridgeCameraPose? poseOf(BridgeLayerEntry camera) =>
        uiState.cameraPoses.of(camera.layer,
            id: camera.layer.internallayerId,
            frame: frame,
            revision: model.heldRevision,
            generation: uiState.solveLanded.value);
    BridgeCameraPose? ownOf(BridgeLayerEntry camera) =>
        uiState.cameraPoses.ownOf(camera.layer,
            id: camera.layer.internallayerId,
            frame: frame,
            revision: model.heldRevision,
            generation: uiState.solveLanded.value);
    final out = <LayerBox>[];
    for (final entry in model.heldLayers) {
      final id = entry.layer.internallayerId;
      if (entry.info.kind != BridgeLayerKind.camera || !ids.contains(id)) {
        continue;
      }
      double read(BridgeScalar s) => readOn(s, entry.layer);
      final tf = uiState.liveTransforms.value[id] ?? entry.info.transform;
      final pose = poseOf(entry);
      final aim = tf.camera;
      if (pose == null || aim == null) continue;
      // Under a parent the mark sits in the parent's space, turned by the
      // camera's own turn, aim and solve included.
      final parent = entry.info.parent == null
          ? null
          : parentMatrix(
              entry,
              byId,
              (a) =>
                  uiState.liveTransforms.value[a.layer.internallayerId] ??
                  a.info.transform,
              (s, layer, _) => readOn(s, layer),
              cameraPose: ownOf,
              time: (layer) => uiState.timeOn(layer, comp),
            );
      final own = parent == null ? pose : (ownOf(entry) ?? pose);
      final Vec3 turn = (own.rotationX, own.rotationY, own.rotationZ);
      // The mark is turned by the camera's own rows, and whatever else its
      // turn has, its aim and its Orientation, outside them.
      final Vec3 rows =
          (read(tf.rotationX), read(tf.rotationY), read(tf.rotation));
      final outside = mul3(turnOf(turn), transpose3(rowsTurnOf(tf, rows)));
      final m = parent?.storage;
      out.add(LayerBox(
        layer: entry.layer,
        id: id,
        map: ViewerLayerMap.of(
          positionX: read(tf.positionX),
          positionY: read(tf.positionY),
          anchorX: 0,
          anchorY: 0,
          scaleXPercent: 100,
          scaleYPercent: 100,
          rotationDegrees: rows.$3,
          origin: fitted.topLeft,
          viewScale:
              compSize.width == 0 ? 1.0 : fitted.width / compSize.width,
          parent: m == null
              ? null
              : (a: m[0], b: m[1], c: m[4], d: m[5], e: m[12], f: m[13]),
          depth: ViewerDepth(
            parent: parent,
            view: () => uiState.viewProjections.of(
              comp: comp,
              viewId: viewId,
              frame: frame,
              revision: model.heldRevision,
              generation: uiState.solveLanded.value,
              view: _viewPose(),
            ),
            z: read(tf.positionZ),
            rotationX: rows.$1,
            rotationY: rows.$2,
            outside: outside,
            aeOrder: tf.depth?.afterEffectsOrder ?? false,
          ),
        ),
        bounds: Size.zero,
        draggable: false,
        scalable: false,
        rotationDegrees: rows.$3,
        marker: true,
        transform: tf,
        aim: (entry.info.camera?.twoNode ?? false)
            ? (read(aim.poiX), read(aim.poiY), read(aim.poiZ))
            : null,
      ));
    }
    return out;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // Listened to rather than read: the tool is armed from the toolbar, which
    // is not in this panel's rebuild path, so without this neither the pointer
    // nor the tool overlays would catch up until something else redrew the
    // Viewer. The whole stage is inside the builder for that reason — handing
    // it in as a cached `child` kept the *pointer* current while every tool
    // layer under it stayed armed for whichever tool was in hand when the panel
    // last rebuilt.
    //
    // The dropper is listened to beside the tools, and for the same reason: it
    // is armed from a parameter row in another panel, and arming it takes the
    // drag away from the pan below (see [_stage]).
    final share = Provider.of<LumitState>(context, listen: false).share;
    // Where this person is pointing, in composition pixels, for the others in
    // a shared project.
    void point(PointerEvent event) {
      if (fitted.isEmpty) return;
      final (x, y) = ShapeSpace.ofComp(
        fitted: fitted,
        compSize: Size(compSize.width.toDouble(), compSize.height.toDouble()),
      ).ofScreen(event.localPosition);
      share.point(x, y);
    }

    return ListenableBuilder(
      listenable: Listenable.merge([uiState.tools, uiState.dropper]),
      builder: (context, _) => MouseRegion(
        cursor: viewerCursorFor(uiState.tools.tool),
        onExit: (_) => share.point(null, null),
        // Moves as well as hovers, for the reason [DrawnPointerRegion] gives.
        // A listener only watches, so the tools beneath lose nothing to it.
        child: Listener(
          onPointerHover: point,
          onPointerMove: point,
          child: _stage(context, t, share),
        ),
      ),
    );
  }

  /// Where a held snapshot goes: the slice of the picture it was taken from,
  /// measured against the picture as it stands now. A snapshot taken
  /// while the whole picture was on screen covers the whole of it, as it always
  /// did; one taken zoomed in covers the part it photographed, wherever that
  /// part has since moved to.
  Rect _snapshotRect() {
    final area = snapshotArea;
    if (area == null) return fitted;
    return Rect.fromLTRB(
      fitted.left + area.left * fitted.width,
      fitted.top + area.top * fitted.height,
      fitted.left + area.right * fitted.width,
      fitted.top + area.bottom * fitted.height,
    );
  }

  Widget _stage(BuildContext context, LumitTheme t, ShareState share) {
    // **While a pick is armed, the drag is the dropper's** (docs/07
    // §6.1). Every tool layer in the stack below settles this by sitting above
    // the pan and taking the hit; the dropper cannot, because it reads raw
    // pointer events rather than recognising a gesture — a [Listener] never
    // joins the arena, so this recogniser went on winning it underneath and
    // picking a colour dragged the whole preview about. The one place the two
    // can be told apart is here, where the pan is declared: an armed pick
    // means no pan recogniser exists at all, and disarming brings it back.
    //
    // A camera tool is the same shape of problem: its unified member reads raw
    // pointers, for the button, and a [Listener] never joins the arena either.
    // The camera layer covers the picture whichever member is armed, so there
    // is nothing under it a pan could have been meant for.
    final picking = uiState.dropper.value != null ||
        uiState.tools.tool.group == ToolGroup.camera;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      // Panning the picture, not the layer: the overlay's own handle takes
      // the gesture first when it is hit, so this only fires on empty space.
      supportedDevices: dragDevices,
      onPanUpdate: picking ? null : (d) => onPan(d.delta),
      // Whatever tool is in hand, a right click on the picture opens its menu,
      // unless the tool has taken it first. Not while picking a colour.
      onSecondaryTapUp: uiState.dropper.value != null
          ? null
          : (d) => menus.openPicture?.call(d),
      // **Nothing the stage draws may leave the stage.** Every mark over the
      // picture — the wireframes, the handles, the mask outlines, the tool
      // layers — is a [CustomPaint] filling the stack, and a painter is free
      // to draw outside the box it was given: a layer parked off the edge of
      // the comp, or a picture zoomed past the panel, puts its box beyond the
      // panel's own rectangle. A [Stack] does not stop it, because the clip it
      // carries is only applied when a *positioned child* is measured
      // overflowing, which a `Positioned.fill` painter never is. So the marks
      // landed on whatever sat next to the Viewer — the node graph, during a
      // split drag, which is where this was reported. The panel's rounded-tile
      // wrapper happened to clip them under one theme shape and not the other,
      // which is exactly the kind of coincidence a guarantee should not rest
      // on. Here it holds whatever the shape, the zoom or the layout is doing.
      child: ClipRect(
          child: Container(
        color: viewerSurroundFor(
          t,
          themed: uiState.workspace.themedViewerSurround,
        ),
        child: Stack(
          children: [
            // The checkerboard covers the panel and is clipped to the
            // picture, rather than being a widget the size of the picture: at
            // 800 % on an HD composition that widget was 15360 pixels across,
            // and painting an 8-pixel grid over it meant half a million
            // rectangles for the few thousand actually on screen. That, and not
            // the rendering, is what made zooming in seize the whole window.
            // A viewport's lines only have the plain surround behind them.
            if (grid && showPicture)
              Positioned.fill(
                // Its own layer, so the marks over the picture do not draw
                // every square again as they move.
                child: ValueListenableBuilder<int?>(
                  valueListenable: uiState.textureOf(viewId),
                  builder: (context, texture, checkerboard) =>
                      texture == null ? const SizedBox.shrink() : checkerboard!,
                  child: RepaintBoundary(
                    child: CustomPaint(
                      // Thousands of squares that rarely change: kept as one
                      // picture instead of being drawn square by square.
                      isComplex: true,
                      painter: TransparencyGridPainter(t, pictureRect ?? fitted),
                    ),
                  ),
                ),
              ),
            // The picture, inside the boundary a snapshot is taken of.
            // Everything below in this stack is a sibling of it, so the
            // photograph is the picture and not the marks over it.
            if (showPicture)
              Positioned.fromRect(
                rect: pictureRect ?? fitted,
                child: RepaintBoundary(
                  key: pictureKey,
                  child: _Picture(
                    uiState: uiState,
                    channel: channel,
                    viewId: viewId,
                    shownScale:
                        compSize.width == 0 ? 1 : fitted.width / compSize.width,
                  ),
                ),
              ),
            if (showPicture)
              ViewerReferenceLayer(
                  uiState: uiState, comp: comp, viewId: viewId, fitted: fitted),
            // Why there is no picture, on a machine where the runner had to
            // refuse it. Over the picture's place and under everything else.
            const Positioned.fill(child: ViewerGpuMismatchNotice()),
            // The grid and the safe areas: over the picture, under the
            // layer controls, and worked out from the picture's own rectangle
            // so they zoom and pan with the shot.
            if (overlays.grid || overlays.safeAreas)
              Positioned.fill(
                key: const ValueKey('viewer-overlay-guides'),
                child: IgnorePointer(
                  child: CustomPaint(
                    painter: ViewerOverlayPainter(
                      picture: fitted,
                      grid: overlays.grid,
                      safeAreas: overlays.safeAreas,
                      gridLine: t.hairline,
                      safeLine: t.hairlineStrong,
                    ),
                  ),
                ),
              ),
            // How far a node graph's picture reaches past the frame, which is
            // drawn round the frame and so can sit outside it. Each frame
            // brings its own, so it follows the playhead.
            if (overlays.reach && uiState.model.isNodeGraph)
              Positioned.fill(
                key: const ValueKey('viewer-overlay-reach'),
                child: IgnorePointer(
                  child: ValueListenableBuilder<ViewerReach?>(
                    valueListenable: uiState.reachOf(viewId),
                    builder: (context, reach, _) => reach == null
                        ? const SizedBox.shrink()
                        : CustomPaint(
                            painter: ViewerReachPainter(
                              picture: fitted,
                              comp: Size(compSize.width.toDouble(),
                                  compSize.height.toDouble()),
                              reach: reach,
                              line: t.hairlineStrong,
                              limitLine: t.warning,
                            ),
                          ),
                  ),
                ),
              ),
            // The wireframes (docs/impl/camera.md §6). A 3D view outlines the
            // whole scene: a scene is arranged from a viewpoint that shows
            // where the cameras and the lights actually are, and nothing in
            // the picture says that by itself. Through the comp's own camera
            // only the selected cameras and lights are outlined, as After
            // Effects does (a selected layer's box is the layer controls'),
            // and the layer controls' switch hides them all. The ground and
            // the corner axes are this view's own switches.
            Positioned.fill(
              key: const ValueKey('viewer-wireframes'),
              child: IgnorePointer(
                child: ListenableBuilder(
                  listenable: Listenable.merge([
                    uiState.selectedLayers,
                    uiState.model,
                    uiState.playheadFrame,
                    uiState.solveLanded,
                    uiState.layerBounds,
                  ]),
                  builder: (context, _) {
                    final view = _viewPose();
                    final aids = uiState.viewerAidsOf(viewId);
                    final viewport = uiState.isViewport(viewId);
                    final selected = uiState.selectedLayerIds;
                    final layers = uiState.model.heldLayers;
                    final List<UuidValue>? only = !wireframes
                        ? const []
                        : view == null
                            ? [
                                for (final e in layers)
                                  if ((e.info.kind == BridgeLayerKind.camera ||
                                          e.info.kind ==
                                              BridgeLayerKind.light) &&
                                      selected
                                          .contains(e.layer.internallayerId))
                                    e.layer.internallayerId,
                              ]
                            : null;
                    final ask = aids.ground || only == null || only.isNotEmpty;
                    // The corner axes come from the rows the outlines hold,
                    // so on their own they cost no call. With no camera and a
                    // view that can't orbit they'd only ever point straight
                    // across and down, so they stay hidden.
                    final turns = uiState.viewOf(viewId).orbits ||
                        layers.any(
                            (e) => e.info.kind == BridgeLayerKind.camera);
                    final axes = aids.axes && !viewport && turns
                        ? viewAxes(
                            uiState.viewProjections.of(
                              comp: comp,
                              viewId: viewId,
                              frame: uiState.playheadFrame.value,
                              revision: uiState.model.heldRevision,
                              generation: uiState.solveLanded.value,
                              view: view,
                            ),
                            Size(compSize.width.toDouble(),
                                compSize.height.toDouble()),
                          )
                        : null;
                    if (!ask && axes == null) return const SizedBox.shrink();
                    return ViewerWireframeLayer(
                      comp: comp,
                      view: view,
                      ask: ask,
                      ground: aids.ground,
                      grid: !viewport || uiState.linesOnly(viewId),
                      axes: axes,
                      only: only,
                      frame: uiState.playheadFrame.value,
                      revision: uiState.model.heldRevision,
                      mediaSizes: uiState.layerBounds.mediaSizes,
                      fitted: fitted,
                      compSize: Size(
                        compSize.width.toDouble(),
                        compSize.height.toDouble(),
                      ),
                      selected: selected,
                      layerLine: t.textSecondary,
                      selectedLine: t.animated,
                      cameraLine: t.layer.camera,
                      // The theme names no light colour, so the accent stands
                      // for one: a light is the other thing in the scene you
                      // place by hand.
                      lightLine: t.accent,
                      groundLine: t.textMuted,
                      frameLine: t.textMuted,
                    );
                  },
                ),
              ),
            ),
            // The layer controls and every tool that reads the boxes, under
            // one builder: [_boxes] walks the whole model, and it used to be
            // called once per tool layer — six times per build, sixty times a
            // second during playback. One walk now serves all of them.
            //
            // The playhead moves them too, and they follow it while playing
            // even with the layer controls hidden: the tools read them, and a
            // stroke on a moving layer has to land where the layer is now.
            Positioned.fill(
              child: ViewerArtworkReader(
                comp: comp, ui: uiState, size: compSize,
                builder: (context, visibleArtwork) => ListenableBuilder(
                // Four things move the boxes without the panel being rebuilt:
                // the selection (a Timeline click), a probe landing with a
                // clip's real size, an edit changing a transform, and a turn
                // in flight from the Rotation tool.
                listenable: Listenable.merge([
                  uiState.playheadFrame,
                  uiState.selectedLayers,
                  // Picking a mask's **Path** row outlines its layer without
                  // the layer ever being clicked, so it is half of
                  // `outlinedLayerIds` — and therefore half of whether the
                  // masks below are asked for at the frame on screen. Without
                  // it the outline would appear and draw the stored shape.
                  uiState.selectedProperties,
                  uiState.pickedEffects,
                  uiState.selectedEffects,
                  EffectStackEditor.staging,
                  uiState.layerBounds,
                  uiState.captionTracks,
                  uiState.model,
                  uiState.liveRotations,
                  uiState.liveText,
                  uiState.liveTransforms,
                  uiState.solveLanded,
                  uiState.compGraphNode,
                  uiState.pickedPart,
                  uiState.cutClip,
                  uiState.cutClips,
                  uiState.timelineClipIds,
                  uiState.pickedEffects,
                ]),
                builder: (context, _) {
                  final picked = selectedViewerClip(uiState);
                  final artwork = picked == null ? null : visibleArtwork;
                  final clipRows = picked != null || viewerEditsClips(uiState) || artwork != null
                      ? selectedClipRows(uiState)
                      : const <UuidValue>{};
                  final allBoxes = _boxes();
                  final boxes = allBoxes.where((box) =>
                      !clipRows.contains(box.id)).toList(growable: false);
                  final parent = visibleArtwork == null ? null : allBoxes
                      .where((box) => box.id == visibleArtwork.target.layer.internallayerId)
                      .firstOrNull;
                  final frame = uiState.playheadFrame.value;
                  final placed = visibleArtwork == null || parent == null ||
                          frame < visibleArtwork.clip.startFrame || frame >= visibleArtwork.clip.endFrame
                      ? null
                      : visibleArtwork.placeBox(parent, _boxes(artwork: visibleArtwork).singleOrNull, frame);
                  final box = artwork == null ? null : placed;
                  if (picked == null && placed != null && parent != null && parent.frameBounds == null) {
                    final index = boxes.indexOf(parent);
                    if (index >= 0) {
                      final points = placed.corners.map(parent.map.layerOf);
                      final bounds = points.map((p) => Rect.fromPoints(p, p)).reduce((a,b) => a.expandToInclude(b));
                      boxes[index] = parent.copyWith(frameBounds: bounds);
                    }
                  }
                  final picture = artwork == null && picked != null
                      ? _pictureBox(picked, allBoxes, frame) : null;
                  final editingBoxes = [if (box != null) box, if (picture != null) picture, ...boxes];
                  final transform = viewerTransformEffect(uiState, comp, [
                    if (box != null) box,
                    if (picture != null) picture,
                    ...allBoxes,
                  ]);
                  final transforms = transform == null ? editingBoxes : [
                    transform,
                    for (final other in editingBoxes)
                      if (!other.isClip && other.id != transform.id) other,
                  ];
                  final subject = artwork == null || box == null ? null : (scope: artwork, box: box);
                  final state = Provider.of<LumitState>(context, listen: false);
                  return Stack(
                    children: [
                      // The layer controls. With the Hand tool armed this only
                      // draws — it lets every gesture through to the pan above,
                      // which is the whole difference between the two tools
                      // over the picture.
                      ViewerGizmoLayer(
                        comp: comp,
                        uiState: uiState,
                        boxes: transforms,
                        cameras: _cameraBoxes(),
                        showControls: wireframes,
                        tool: uiState.tools.tool,
                        showAnchors:
                            uiState.tools.tool.group == ToolGroup.rotate,
                        showMotionPaths: uiState.motionPathsShown(viewId),
                        // What a dragged layer reaches for: a guide is
                        // kept in comp pixels, and these two put it on screen.
                        picture: fitted,
                        compSize: Size(
                          compSize.width.toDouble(),
                          compSize.height.toDouble(),
                        ),
                        onChanged: onChanged,
                        viewId: viewId,
                        menus: menus,
                      ),
                      ViewerShapeLayer(
                        // With a Path row picked the Pen edits that path, in
                        // the gizmo, rather than drawing a new one.
                        active: uiState.tools.tool.group == ToolGroup.shape ||
                            (uiState.tools.tool == ToolMode.pen &&
                                pathBeingEdited(subject?.scope.editTarget.toLayerPaths(
                                        uiState.selectedProperties.value) ??
                                    uiState.selectedProperties.value, boxes: editingBoxes) ==
                                    null),
                        tool: uiState.tools.tool,
                        state: state,
                        uiState: uiState,
                        boxes: editingBoxes,
                        artwork: subject,
                        clipSelected: clipRows.isNotEmpty,
                        comp: comp,
                        fitted: fitted,
                        compSize: Size(
                          compSize.width.toDouble(),
                          compSize.height.toDouble(),
                        ),
                        accent: t.accent,
                        onChanged: onChanged,
                        onPictureMenu: (d) => menus.openPicture?.call(d),
                        menus: menus,
                      ),
                      ViewerShape3dLayer(
                        active: uiState.tools.tool.group == ToolGroup.shape3d,
                        tool: uiState.tools.tool,
                        comp: comp,
                        uiState: uiState,
                        fitted: fitted,
                        compSize: Size(
                          compSize.width.toDouble(),
                          compSize.height.toDouble(),
                        ),
                        onChanged: onChanged,
                      ),
                      ViewerTypeLayer(
                        active: uiState.tools.tool.group == ToolGroup.type,
                        tool: uiState.tools.tool,
                        comp: comp,
                        state: state,
                        uiState: uiState,
                        boxes: boxes,
                        artwork: subject,
                        fitted: fitted,
                        compSize: Size(
                          compSize.width.toDouble(),
                          compSize.height.toDouble(),
                        ),
                        accent: t.accent,
                        onChanged: onChanged,
                        gripAt: (at) => menus.motionGrip?.claims(at) ?? false,
                        viewId: viewId,
                      ),
                      // A selected Text layer's Range selectors: Start, End
                      // and Offset as handles under its words.
                      ViewerRangeHandles(
                        active: switch (uiState.tools.tool.group) {
                          ToolGroup.select || ToolGroup.type => true,
                          _ => false,
                        },
                        comp: comp,
                        uiState: uiState,
                        boxes: boxes,
                        artwork: subject,
                        accent: t.accent,
                        onChanged: onChanged,
                      ),
                      ViewerPaintLayer(
                        active: uiState.tools.tool.group == ToolGroup.paint,
                        tool: uiState.tools.tool,
                        state: state,
                        uiState: uiState,
                        boxes: editingBoxes,
                        viewScale: compSize.width == 0
                            ? 1.0
                            : fitted.width / compSize.width,
                        onChanged: onChanged,
                      ),
                      // The Roto tools: a scribble that claims what the
                      // subject is (and, with `Alt`, what it is not), the
                      // strokes already made, and — in the Boundary view — the
                      // propagated matte's edge.
                      //
                      // Under the same builder as the rest, and following the
                      // playhead through its own listenable: the scribbles are
                      // filed against a *source* frame, so what is drawn has to
                      // change when the frame does, and the playhead moving
                      // does not rebuild this panel by itself.
                      ValueListenableBuilder<int>(
                        valueListenable: uiState.playheadFrame,
                        builder: (context, frame, _) {
                          final active = uiState.tools.tool.group == ToolGroup.roto;
                          final pick = active && clipRows.isNotEmpty
                              ? selectedViewerClip(uiState) : null;
                          BridgeClip? clip;
                          LayerBox? row;
                          ViewerLayerMap? clipMap;
                          final placement = pick == null
                              ? null
                              : uiState.model.placement(pick.clip.toString());
                          if (placement case (:final entry, clip: final placed)
                              when entry.layer == pick?.layer &&
                                  !placed.sourceIsComp &&
                                  placed.solid == null &&
                                  !placed.sourceIsAdjustment &&
                                  frame >= placed.startFrame &&
                                  frame < placed.endFrame) {
                            row = allBoxes.where((b) => b.layer == entry.layer).firstOrNull;
                            if (row != null) {
                              clip = placed;
                              clipMap = picture?.clipId == placed.id ? picture!.map : row.map;
                            }
                          }
                          return ViewerRotoLayer(
                          active: active,
                          tool: uiState.tools.tool,
                          state: state,
                          uiState: uiState,
                          boxes: clipRows.isEmpty ? boxes : [if (row != null) row],
                          target: clipRows.isEmpty || row != null ? _roto(clip: clip) : null,
                          clip: clip?.id,
                          clipMap: clipMap,
                          graph: clipRows.isEmpty && uiState.model.heldIsNodeGraph ? comp : null,
                          graphBox: uiState.compGraphNode.value?.id,
                          origin: fitted.topLeft,
                          compSize: Size(compSize.width.toDouble(),
                              compSize.height.toDouble()),
                          viewScale: compSize.width == 0
                              ? 1.0
                              : fitted.width / compSize.width,
                          playheadFrame: frame,
                          revision: uiState.model.heldRevision,
                          generation: uiState.solveLanded.value,
                          onChanged: onChanged,
                        );
                        },
                      ),
                      ViewerPuppetLayer(
                        active: uiState.tools.tool.group == ToolGroup.puppet,
                        tool: uiState.tools.tool,
                        state: state,
                        uiState: uiState,
                        comp: comp,
                        boxes: editingBoxes,
                        onChanged: onChanged,
                        menus: menus,
                      ),
                      ViewerAnchorLayer(
                        active: uiState.tools.tool.group == ToolGroup.anchor,
                        comp: comp,
                        uiState: uiState,
                        boxes: transforms,
                        mark: t.textPrimary,
                        outline: t.surface0,
                        accent: t.accent,
                        onChanged: onChanged,
                      ),
                      ViewerRotateLayer(
                        active: uiState.tools.tool.group == ToolGroup.rotate,
                        comp: comp,
                        uiState: uiState,
                        boxes: _BoxesWhenRead(() => [...transforms, ..._cameraBoxes()]),
                        mark: t.textPrimary,
                        outline: t.surface0,
                        onChanged: onChanged,
                      ),
                      if (uiState.pickedPart.value != null &&
                          (wireframes ||
                              uiState.tools.tool.group == ToolGroup.rotate))
                        ViewerPartGizmo(
                          comp: comp,
                          uiState: uiState,
                          boxes: boxes,
                          revision: uiState.model.heldRevision,
                          onChanged: onChanged,
                        ),
                      Positioned(
                        top: 8,
                        right: 8,
                        child: ViewerClipTools(
                          comp: comp,
                          ui: uiState,
                          onChanged: onChanged,
                          nativeTransform: box != null || picture != null,
                        ),
                      ),
                    ],
                  );
                },
                ),
              ),
            ),
            // The camera tools: a drag orbits, tracks or dollies the comp's
            // active camera. Under the playhead, so a pivot on a moving
            // selection moves with it.
            ValueListenableBuilder<int>(
              valueListenable: uiState.playheadFrame,
              builder: (context, _, __) => ViewerCameraLayer(
                active: uiState.tools.tool.group == ToolGroup.camera,
                viewport: uiState.isViewport(viewId),
                tool: uiState.tools.tool,
                comp: comp,
                viewId: viewId,
                state: Provider.of<LumitState>(context, listen: false),
                uiState: uiState,
                fitted: fitted,
                compSize: Size(
                  compSize.width.toDouble(),
                  compSize.height.toDouble(),
                ),
                // Locked layers too: they are still there to be looked at
                // and orbited round.
                boxes: () => _boxes(locked: true),
                gripAt: (at) => menus.motionGrip?.claims(at) ?? false,
                mark: t.textPrimary,
                outline: t.surface0,
                accent: t.accent,
                onChanged: onChanged,
              ),
            ),
            // The solved point cloud on the tracked layer: drawn
            // whenever Show points is on and a solve exists, and taking the
            // pointer only while that layer is the selected one — a cloud that
            // always took clicks would make the whole shot unselectable.
            //
            // **Under a listener of its own**. Two things decide
            // whether there is a cloud at all, and neither of them rebuilds
            // this panel: switching the effect off, which is a change to the
            // model, and an analysis landing, which is a change to nothing the
            // document holds. Read outside a builder, the cloud stayed on the
            // picture after the effect was disabled and stayed off it after a
            // solve arrived, in both cases until the frame happened to change.
            Positioned.fill(
              child: ListenableBuilder(
                listenable: Listenable.merge([
                  uiState.model,
                  uiState.solveLanded,
                  uiState.playheadFrame,
                  uiState.selectedLayers,
                ]),
                builder: (context, _) {
                  final cloud = _viewPose() == null ? _cloud() : null;
                  // An empty box takes no hit of its own, so the picture under
                  // it stays clickable.
                  if (cloud == null) return const SizedBox.shrink();
                  // Listened to rather than read: the playhead moving does not
                  // rebuild this panel by itself (it asks the engine for a
                  // frame, and the picture arriving is what redraws), and the
                  // cloud has to follow the frame it is drawn over.
                  return ValueListenableBuilder<int>(
                    valueListenable: uiState.playheadFrame,
                    builder: (context, frame, _) => ViewerTrackLayer(
                      key: ValueKey<String>(
                          'viewer-track-${cloud.layer.internallayerId}'),
                      tracked: cloud.layer,
                      selecting: cloud.selecting,
                      fitted: fitted,
                      compSize: Size(
                        compSize.width.toDouble(),
                        compSize.height.toDouble(),
                      ),
                      playheadFrame: frame,
                      revision: uiState.model.heldRevision,
                      generation: uiState.solveLanded.value,
                      accent: t.accent,
                      mark: t.textPrimary,
                      onChanged: onChanged,
                      onPictureMenu: (d) => menus.openPicture?.call(d),
                    ),
                  );
                },
              ),
            ),
            Positioned.fill(
              child: ListenableBuilder(
                listenable: Listenable.merge(
                  [
                    uiState.model,
                    uiState.solveLanded,
                    uiState.selectedLayers,
                  ],
                ),
                builder: (context, _) {
                  // Points are composition pixels on the comp's own picture:
                  // none in a pane looking through another camera, or one
                  // drawn as lines only.
                  final points = showPicture && _viewPose() == null
                      ? _stabilised()
                      : null;
                  if (points == null) return const SizedBox.shrink();
                  return ValueListenableBuilder<int>(
                    valueListenable: uiState.playheadFrame,
                    builder: (context, frame, _) => ViewerStabiliseLayer(
                      key: ValueKey<String>(
                          'viewer-stabilise-${points.effect}'),
                      layer: points.layer,
                      effect: points.effect,
                      pointSize: points.size,
                      selecting: points.selecting,
                      fitted: fitted,
                      compSize: Size(
                        compSize.width.toDouble(),
                        compSize.height.toDouble(),
                      ),
                      playheadFrame: frame,
                      revision: uiState.model.heldRevision,
                      landed: uiState.solveLanded.value,
                      accent: t.accent,
                      muted: t.textMuted,
                      onChanged: onChanged,
                      onPictureMenu: (d) => menus.openPicture?.call(d),
                    ),
                  );
                },
              ),
            ),
            if (wireframes)
              ViewerEffectPoints(
                comp: comp,
                uiState: uiState,
                // Locked layers too: a point is still drawn on one.
                boxes: () => _boxes(locked: true),
                colour: t.accent,
                tool: uiState.tools.tool,
                picture: fitted,
                compSize: Size(
                    compSize.width.toDouble(), compSize.height.toDouble()),
                onChanged: onChanged,
              ),
            if (wireframes)
              ViewerParticleWires(
                comp: comp,
                uiState: uiState,
                boxes: () => _boxes(locked: true),
                tool: uiState.tools.tool,
                onChanged: onChanged,
              ),
            if (wireframes)
              ViewerNoiseSample(
                comp: comp,
                uiState: uiState,
                boxes: () => _boxes(locked: true),
                tool: uiState.tools.tool,
                onChanged: onChanged,
              ),
            if (wireframes)
              ViewerMeshWarp(
                comp: comp,
                uiState: uiState,
                boxes: _boxes,
                colour: t.accent,
                tool: uiState.tools.tool,
                onChanged: onChanged,
              ),
            // The grading tools: the windows, the qualifier's pick and the
            // chart, over the layer controls so their drags win.
            ViewerGradeTools(
              uiState: uiState,
              comp: comp,
              viewId: viewId,
              fitted: fitted,
              compSize: Size(
                compSize.width.toDouble(),
                compSize.height.toDouble(),
              ),
              windows: ViewerGradeWindows(
                uiState: uiState,
                comp: comp,
                fitted: fitted,
                compSize: Size(
                  compSize.width.toDouble(),
                  compSize.height.toDouble(),
                ),
                mapOf: (layer) =>
                    _boxes().where((b) => b.id == layer).firstOrNull?.map,
              ),
            ),
            if (showPicture)
              ViewerGradeGrid(
                  uiState: uiState, comp: comp, viewId: viewId, fitted: fitted),
            // The region of interest: the outline whenever one is set,
            // and — only while armed — the drag that sweeps a new one. Above
            // the layer controls for the same reason the Zoom tool is: while a
            // region is being swept, the whole picture is the target.
            ViewerRegionLayer(
              arming: uiState.armingRegion,
              fitted: fitted,
              region: uiState.regionOfInterest,
              onRegion: uiState.setRegionOfInterest,
            ),
            // Over the layer controls, and inert unless the Zoom tool is
            // armed: while it is, the whole picture is its target and no
            // handle underneath may take a click meant for a magnification.
            ViewerZoomLayer(
              active: uiState.tools.tool.group == ToolGroup.zoom,
              onZoomAt: onZoomAt,
              onZoomBox: onZoomBox,
              mark: t.textPrimary,
              outline: t.surface0,
            ),
            ViewerMotionGrips(menus: menus),
            // The Hand tool: the drawn hand, and the drag that pans.
            // It takes the drag rather than leaving it to the stage beneath,
            // so the hand keeps following the pointer while the button is
            // down — which is when it matters most.
            ViewerHandLayer(
              active: uiState.tools.tool.group == ToolGroup.hand,
              onPan: onPan,
              mark: t.textPrimary,
              outline: t.surface0,
            ),
            ViewerEffectDrop(
              uiState: uiState,
              enabled:
                  uiState.workspace.activePreset != WorkspacePreset.cut,
              boxes: _boxes,
              colour: t.m.drop,
              onChanged: onChanged,
            ),
            // Above both, because while the dropper is armed the whole
            // picture is a target: a drag handle under the pointer must not
            // take the click that was meant to pick a pixel.
            DropperLayer(
                comp: comp,
                uiState: uiState,
                viewId: viewId,
                fitted: fitted,
                boxes: () => _boxes(locked: true)),
            // The rulers along the top and left edges, and the guides dragged
            // out of them. Over the tool layers, because a guide is
            // grabbed by its own thin strip and a handle underneath must not
            // take a press aimed at one; under the snapshot, because a guide
            // belonging to the live picture drawn over a held one would be a
            // mark about the wrong picture. Nothing is built at all when there
            // are neither rulers up nor guides placed.
            if (overlays.rulers || uiState.guides.isNotEmpty)
              ViewerRulers(
                rulers: overlays.rulers,
                picture: fitted,
                compSize: Size(
                  compSize.width.toDouble(),
                  compSize.height.toDouble(),
                ),
                guides: uiState.guides,
                onGuides: uiState.setGuides,
                locked: uiState.workspace.interface.viewerGuidesLocked,
                percent: uiState.workspace.interface.viewerRulerPercent,
                onRulerMenu: (vertical, details) => showViewerRulerMenu(
                    context, uiState, menus, vertical, details),
                onGuideMenu: (index, details) => showViewerGuideMenu(
                    context, uiState, menus, index, details),
                labelStyle: t.mono,
                band: t.m.panel,
                line: t.hairlineStrong,
                label: t.textMuted,
                // The one saturated mark the neutrality zone allows over the
                // picture: §3.2 names guides in its own exemption.
                guideColour: t.accent,
              ),
            // Where the others in a shared project are pointing. It repaints
            // off the people themselves, on a layer of its own, so a pointer
            // moving elsewhere rebuilds nothing and redraws only this.
            Positioned.fill(
              child: IgnorePointer(
                child: RepaintBoundary(
                  child: CustomPaint(
                    painter: _PointersPainter(
                      share: share,
                      comp: comp,
                      fitted: fitted,
                      compSize: Size(
                        compSize.width.toDouble(),
                        compSize.height.toDouble(),
                      ),
                      theme: t,
                    ),
                  ),
                ),
              ),
            ),
            // The held snapshot, over everything: while it is up the
            // Viewer is showing a second picture, and a wireframe belonging to
            // the live one drawn on top of it would be a lie about both. Fitted
            // to the picture's rectangle as it is *now*, so a zoom taken since
            // the snapshot compares like with like.
            if (snapshot case final shot?)
              Positioned.fill(
                child: ClipRect(
                  clipper: _From(snapshotFrom ?? 0),
                  child: Stack(
                    children: [
                      Positioned.fromRect(
                        rect: _snapshotRect(),
                        child: IgnorePointer(
                          child: RawImage(
                            key: const ValueKey('viewer-snapshot-overlay'),
                            image: shot,
                            fit: BoxFit.fill,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            // A grade's reference split beside the picture, over the marks
            // for the same reason.
            if (showPicture)
              ViewerReferenceLayer(
                  uiState: uiState,
                  comp: comp,
                  viewId: viewId,
                  fitted: fitted,
                  overMarks: true),
            // The notices sit over the tools, which would otherwise take
            // their clicks.
            _missingSlate(),
            _cutSlate(),
            _standInSlate(overlays.rulers ? viewerRulerBand : 0),
            // The selection's name, over the stage's own corner. Last
            // in the stack because it is chrome: it names what is selected
            // whatever is being drawn underneath, including a held snapshot.
            ViewerTag(
                uiState: uiState, band: overlays.rulers ? viewerRulerBand : 0),
            // And what is being *looked at*, when that is not the finished
            // composition. Its own file, so this is one line: the chip
            // is the Viewer's, but it follows the effect selection rather than
            // anything this panel knows.
            ViewerPrefixChip(
                uiState: uiState, top: overlays.rulers ? viewerRulerBand : 0),
            if (comp.internalid == uiState.selectedComp?.internalid)
              ViewerFollow(uiState: uiState),
          ],
        ),
      )),
    );
  }

  /// A notice when a footage layer in this comp has lost its file. The probe
  /// itself happens in the badge; this only places it.
  Widget _missingSlate() {
    if (footage.isEmpty) return const SizedBox.shrink();
    return Positioned(
      left: 8,
      bottom: 8,
      child: _MissingBadge(footage: footage),
    );
  }

  Widget _cutSlate() => Positioned(
        right: 8,
        bottom: 8,
        child: ValueListenableBuilder<bool>(
          valueListenable: uiState.cutOf(viewId),
          builder: (context, cut, _) {
            if (!cut) return const SizedBox.shrink();
            final t = ThemeScope.of(context).theme;
            // A small mark, not a button's worth of words: the sentence is
            // the tooltip.
            return LumitTooltip(
              message: l10n.viewerPictureCut,
              child: MouseRegion(
                cursor: SystemMouseCursors.click,
                child: GestureDetector(
                  key: const ValueKey('viewer-cut'),
                  behavior: HitTestBehavior.opaque,
                  onTap: () => unawaited(showSettingsWindowFrb(context,
                      initialPage: SettingsPage.previewAndCache,
                      row: l10n.settingsLargestPicture)),
                  child: GlassChip(
                    ring: t.warning,
                    child: Text(l10n.viewerPictureCutMark,
                        style: t.small.copyWith(color: t.warning)),
                  ),
                ),
              ),
            );
          },
        ),
      );

  Widget _standInSlate(double band) => Positioned(
        right: 8,
        top: 8 + band,
        child: ValueListenableBuilder<({bool nearest, bool preparing})>(
          valueListenable: uiState.standInOf(viewId),
          builder: (context, standIn, _) {
            if (!standIn.nearest && !standIn.preparing) {
              return const SizedBox.shrink();
            }
            final t = ThemeScope.of(context).theme;
            return GlassChip(
              key: const ValueKey('viewer-stand-in'),
              ring: t.textMuted,
              child: Text(
                  standIn.preparing
                      ? l10n.viewerPreparingEffectMark
                      : l10n.viewerNearestFrameMark,
                  style: t.small.copyWith(color: t.textMuted)),
            );
          },
        ),
      );
}

/// Whether [entry] is seen through the comp's camera: a 3D layer, or a light,
/// which is always somewhere in the scene.
bool _seenInDepth(BridgeLayerEntry entry) =>
    entry.info.switches.threeD || entry.info.kind == BridgeLayerKind.light;

/// [entry]'s map onto a picture whose corner is at [origin] and drawn
/// [viewScale] screen pixels a comp pixel. A 3D layer or a light goes through
/// [view], the engine's rows for whatever the picture is looked at through,
/// asked for only when the map is first used. A 2D one is flat. [time] gives
/// the comp time [read] reads at, which only a keyed Orientation asks for.
double Function(BridgeScalar, LayerReference, BridgeTransformProp) readInComp(
        AnimatedMaskPaths paths,
        BridgeRational Function(LayerReference layer) at,
        int? revision) =>
    (s, layer, prop) =>
        switch (s) {
          BridgeScalar_Static(:final field0) => field0,
          BridgeScalar_Expression() => sampledExpression(
              s, at(layer), layer, revision,
              row: BridgeExpressionRow.transform(prop)),
          _ => sampledScalar(s, at(layer)),
        } -
        paths.shiftIn(layer.internallayerId, prop);

/// A caption raised off the layer's place is drawn moved, so its box and its
/// click follow it there.
Offset wordsMoved(LumitUiState ui, BridgeLayerEntry entry, int frame,
    {bool keyed = true}) {
  if (entry.info.kind != BridgeLayerKind.text) return Offset.zero;
  final id = entry.layer.internallayerId;
  return
      (keyed ? ui.layerBounds.textShiftOf(id) : Offset.zero);
}

ViewerLayerMap mapMoved(ViewerLayerMap placed, Offset moved) =>
    moved == Offset.zero
        ? placed
        : placed.pivotedAt(placed.ax - moved.dx, placed.ay - moved.dy,
            position: Offset(placed.px, placed.py));

ViewerLayerMap layerMapOf(
  BridgeLayerEntry entry,
  Map<UuidValue, BridgeLayerEntry> byId,
  BridgeTransform Function(BridgeLayerEntry) transformOf,
  double Function(BridgeScalar, LayerReference, BridgeTransformProp) read, {
  required Offset origin,
  required double viewScale,
  required List<double> Function() view,
  BridgeCameraPose? Function(BridgeLayerEntry camera)? cameraPose,
  BridgeRational Function(LayerReference layer)? time,
  BridgeOrientTurn? Function(BridgeLayerEntry)? orientTurn,
}) {
  final tf = transformOf(entry);
  double at(BridgeScalar s, BridgeTransformProp p) => read(s, entry.layer, p);
  final parent = parentMatrix(entry, byId, transformOf, read,
      cameraPose: cameraPose, time: time, orientTurn: orientTurn);
  final turn = orientTurn?.call(entry);
  final m = parent?.storage;
  return ViewerLayerMap.of(
    positionX: at(tf.positionX, BridgeTransformProp.positionX),
    positionY: at(tf.positionY, BridgeTransformProp.positionY),
    anchorX: at(tf.anchorX, BridgeTransformProp.anchorX),
    anchorY: at(tf.anchorY, BridgeTransformProp.anchorY),
    scaleXPercent: at(tf.scaleX, BridgeTransformProp.scaleX),
    scaleYPercent: at(tf.scaleY, BridgeTransformProp.scaleY),
    rotationDegrees:
        at(tf.rotation, BridgeTransformProp.rotation) + (turn?.degrees ?? 0),
    origin: origin,
    viewScale: viewScale,
    parent: m == null
        ? null
        : (a: m[0], b: m[1], c: m[4], d: m[5], e: m[12], f: m[13]),
    depth: _seenInDepth(entry)
        ? ViewerDepth(
            view: view,
            parent: parent,
            z: at(tf.positionZ, BridgeTransformProp.positionZ),
            rotationX: at(tf.rotationX, BridgeTransformProp.rotationX),
            rotationY: at(tf.rotationY, BridgeTransformProp.rotationY),
            outside: _withTurn(
                turn,
                _outsideOf(
                    entry,
                    tf,
                    at,
                    outsideOf(orientationOf(tf, at,
                        time == null ? null : () => time(entry.layer))))),
            anchorZ: _depthAt(tf, at, BridgeTransformProp.anchorZ, 0),
            scaleZ: _depthAt(tf, at, BridgeTransformProp.scaleZ, 100),
            aeOrder: tf.depth?.afterEffectsOrder ?? false,
          )
        : null,
  );
}

/// [tf]'s Orientation, each angle read by [at], and turning from key to key as
/// one at the comp time [time] gives. Nought on a 2D layer, which has none.
Vec3 orientationOf(
    BridgeTransform tf,
    double Function(BridgeScalar, BridgeTransformProp) at,
    BridgeRational Function()? time) {
  final d = tf.depth;
  if (d == null) return (0, 0, 0);
  final keyed = time == null ||
          ![d.orientationX, d.orientationY, d.orientationZ]
              .any((s) => s is BridgeScalar_Keyframed)
      ? null
      : sampledOrientation(
          d.orientationX, d.orientationY, d.orientationZ, time());
  return keyed ??
      (
        at(d.orientationX, BridgeTransformProp.orientationX),
        at(d.orientationY, BridgeTransformProp.orientationY),
        at(d.orientationZ, BridgeTransformProp.orientationZ),
      );
}

/// [outside] with an aimed light's aim at its point of interest outside it,
/// as the engine places the light. Anything else comes back as it is.
List<double>? _outsideOf(
    BridgeLayerEntry entry,
    BridgeTransform tf,
    double Function(BridgeScalar, BridgeTransformProp) at,
    List<double>? outside) {
  final light = tf.light;
  if (!(entry.info.light?.twoNode ?? false) || light == null) return outside;
  final d = (
    at(light.poiX, BridgeTransformProp.poiX) -
        at(tf.positionX, BridgeTransformProp.positionX),
    at(light.poiY, BridgeTransformProp.poiY) -
        at(tf.positionY, BridgeTransformProp.positionY),
    at(light.poiZ, BridgeTransformProp.poiZ) -
        at(tf.positionZ, BridgeTransformProp.positionZ),
  );
  final len = math.sqrt(d.$1 * d.$1 + d.$2 * d.$2 + d.$3 * d.$3);
  if (len < 1e-9) return outside;
  // `lumit_core::camera::look_at`, with no turn of its own on top.
  final look = turnOf((
    math.asin((-d.$2 / len).clamp(-1.0, 1.0)) * 180 / math.pi,
    math.atan2(d.$1, d.$3) * 180 / math.pi,
    0,
  ));
  return outside == null ? look : mul3(look, outside);
}

List<double>? _withTurn(BridgeOrientTurn? turn, List<double>? outside) {
  final rows = turn?.rows;
  if (rows == null) return outside;
  return outside == null ? rows : mul3(rows, outside);
}

/// [rows]' turn, row by row, in the order [tf]'s layer turns in.
List<double> rowsTurnOf(BridgeTransform tf, Vec3 rows) =>
    rowsTurn(rows, ae: tf.depth?.afterEffectsOrder ?? false);

List<double>? outsideOf(Vec3 orientation) =>
    orientation == (0.0, 0.0, 0.0) ? null : turnOfAe(orientation);

/// Anchor Z or Scale Z, [none] on a layer that has neither.
double _depthAt(BridgeTransform tf,
    double Function(BridgeScalar, BridgeTransformProp) at,
    BridgeTransformProp prop, double none) {
  final d = tf.depth;
  if (d == null) return none;
  return at(prop == BridgeTransformProp.anchorZ ? d.anchorZ : d.scaleZ, prop);
}

/// Where [entry]'s parents put its Position space in the comp, null when it
/// has none: the engine's `parent_world_placement`, each ancestor placed as
/// `place_matrix` places it, and a 2D ancestor placed flat. Without it a
/// parented layer's box stays behind while its picture follows the parent. A
/// 2D layer is drawn flat, so it takes this flattened to the picture.
///
/// A camera or a light has no anchor or scale of its own. A camera parent is
/// placed by [cameraPose], the engine's own placement for it with its aim and
/// solve in, and an aimed light parent faces its point of interest.
Matrix4? parentMatrix(
  BridgeLayerEntry entry,
  Map<UuidValue, BridgeLayerEntry> byId,
  BridgeTransform Function(BridgeLayerEntry) transformOf,
  double Function(BridgeScalar, LayerReference, BridgeTransformProp) read, {
  BridgeCameraPose? Function(BridgeLayerEntry camera)? cameraPose,
  BridgeRational Function(LayerReference layer)? time,
  BridgeOrientTurn? Function(BridgeLayerEntry)? orientTurn,
}) {
  Matrix4? world;
  final seen = {entry.layer.internallayerId};
  for (var id = entry.info.parent; id != null && seen.add(id);) {
    final up = byId[id];
    if (up == null) break;
    final eye = up.info.kind == BridgeLayerKind.camera ||
        up.info.kind == BridgeLayerKind.light;
    final pose = up.info.kind == BridgeLayerKind.camera
        ? cameraPose?.call(up)
        : null;
    if (pose != null) {
      final placed = Matrix4.translationValues(pose.x, pose.y, pose.z)
        ..rotateY(pose.rotationY * math.pi / 180)
        ..rotateX(pose.rotationX * math.pi / 180)
        ..rotateZ(pose.rotationZ * math.pi / 180);
      world = world == null ? placed : placed.multiplied(world);
      id = up.info.parent;
      continue;
    }
    final tf = transformOf(up);
    double at(BridgeScalar s, BridgeTransformProp p) => read(s, up.layer, p);
    // A 2D parent's hidden z and X/Y rotation count as 0, as the engine
    // places it. Cameras and lights have no 3D switch, so theirs count.
    final flat = !up.info.switches.threeD &&
        up.info.kind != BridgeLayerKind.camera &&
        up.info.kind != BridgeLayerKind.light;
    final position = (
      at(tf.positionX, BridgeTransformProp.positionX),
      at(tf.positionY, BridgeTransformProp.positionY),
      flat ? 0.0 : at(tf.positionZ, BridgeTransformProp.positionZ),
    );
    final turn = orientTurn?.call(up);
    final Vec3 rows = (
      flat ? 0.0 : at(tf.rotationX, BridgeTransformProp.rotationX),
      flat ? 0.0 : at(tf.rotationY, BridgeTransformProp.rotationY),
      at(tf.rotation, BridgeTransformProp.rotation) + (turn?.degrees ?? 0),
    );
    // An Orient's turn, an aimed light's aim, then the Orientation, outside
    // the rotations.
    final outside = flat
        ? null
        : _withTurn(
            turn,
            _outsideOf(
                up,
                tf,
                at,
                outsideOf(orientationOf(
                    tf, at, time == null ? null : () => time(up.layer)))));
    final r = rowsTurnOf(tf, rows);
    final m = outside == null ? r : mul3(outside, r);
    final own = Matrix4.translationValues(position.$1, position.$2, position.$3)
      ..multiply(Matrix4(m[0], m[3], m[6], 0, m[1], m[4], m[7], 0, m[2], m[5],
          m[8], 0, 0, 0, 0, 1));
    if (!eye) {
      own
        ..scaleByDouble(
            at(tf.scaleX, BridgeTransformProp.scaleX) / 100,
            at(tf.scaleY, BridgeTransformProp.scaleY) / 100,
            flat ? 1 : _depthAt(tf, at, BridgeTransformProp.scaleZ, 100) / 100,
            1)
        ..translateByDouble(
            -at(tf.anchorX, BridgeTransformProp.anchorX),
            -at(tf.anchorY, BridgeTransformProp.anchorY),
            flat ? 0 : -_depthAt(tf, at, BridgeTransformProp.anchorZ, 0),
            1);
    }
    world = world == null ? own : own.multiplied(world);
    id = up.info.parent;
  }
  return world;
}

/// The layer a click on [comp]'s picture would select at [frame], with [at]
/// in composition pixels: the gizmo's own rule ([layerAtPoint], over boxes
/// built as [ViewerStage._boxes] builds them), for a composition and a frame
/// that need not be the ones on screen.
///
/// It is what a review comment's pin is looked up with, and two things differ
/// from a click. A layer that is not in the picture at [frame], before its in
/// point or after its out, is passed over. So is one with no picture of its
/// own, a Camera, Adjustment, Null, Light or Audio layer, because a comment
/// points at something that was seen.
///
/// It reads the composition from the engine and samples what is keyed, so it
/// is for a handler and never for a build.
BridgeLayerEntry? layerAtCompPoint(
    LumitUiState uiState,
    CompositionReference comp,
    List<BridgeLayerEntry> layers,
    BridgeCompSettings settings,
    int frame,
    Offset at) {
  final (:boxes, :entries) = compLayerBoxes(uiState, comp, frame,
      layers: layers, settings: settings);
  return entries[layerAtPoint(boxes, at)?.id];
}

({List<LayerBox> boxes, Map<UuidValue, BridgeLayerEntry> entries})
    compLayerBoxes(LumitUiState uiState, CompositionReference comp, int frame,
        {List<BridgeLayerEntry>? layers, BridgeCompSettings? settings}) {
  layers ??= comp.getModel().layers;
  settings ??= comp.getSettings();
  final size = BridgeCompSize(width: settings.width, height: settings.height);
  final revision = comp.documentRevision();
  final time = timeOfFrame(comp, frame);
  final seconds = frame / (settings.fpsNum > 0 && settings.fpsDen > 0
        ? settings.fpsNum / settings.fpsDen
        : 60.0);
  double read(BridgeScalar s, LayerReference layer, BridgeTransformProp prop) =>
      switch (s) {
        BridgeScalar_Static(:final field0) => field0,
        BridgeScalar_Expression() => sampledExpression(s, time, layer, revision,
            row: BridgeExpressionRow.transform(prop)),
        _ => sampledScalar(s, time),
      };
  const pictureless = {
    BridgeLayerKind.camera,
    BridgeLayerKind.adjustment,
    BridgeLayerKind.nullLayer,
    ...sceneKinds,
    BridgeLayerKind.light,
    BridgeLayerKind.audio,
    BridgeLayerKind.bus,
  };
  final byId = {
    for (final entry in layers) entry.layer.internallayerId: entry
  };
  // What a pin points at was seen through the comp's own camera.
  late final List<double> rows = () {
    try {
      return comp.viewProjection(frame: frame, view: null);
    } catch (_) {
      return flatView;
    }
  }();
  final boxes = <LayerBox>[];
  final entries = <UuidValue, BridgeLayerEntry>{};
  for (final entry in layers) {
    final info = entry.info;
    if (pictureless.contains(info.kind) || !info.switches.visible) continue;
    if (!uiState.covers(entry, frame)) continue;
    final id = entry.layer.internallayerId;
    entries[id] = entry;
    final caption = uiState.captionTracks.owns(entry.layer.internalcompId.toString())
        ? captionGeometry(info.textSource, info.textSource?.text ?? '') : null;
    final source = caption?.raster ?? uiState.layerBounds.boundsOf(entry,
        compSize: size, revision: revision, t: seconds);
    boxes.add(LayerBox(
      layer: entry.layer,
      id: id,
      // No fitting and no pan: a "screen" pixel here is a composition pixel.
      map: layerMapOf(entry, byId, (a) => a.info.transform, read,
          origin: Offset.zero,
          viewScale: 1,
          view: () => rows,
          time: (layer) => uiState.timeOn(layer,comp),
          orientTurn: (e) => uiState.orientTurns.of(e,
              frame: frame,
              revision: revision,
              generation: uiState.solveLanded.value),
          cameraPose: (camera) {
            try {
              return camera.layer.cameraOwnPoseAt(frame: frame);
            } catch (_) {
              return null;
            }
          }),
      bounds: source,
      frameBounds: transformCropRect(entry, source, () => time, revision) ?? caption?.paragraph,
      draggable: false,
      scalable: false,
      rotationDegrees: read(info.transform.rotation, entry.layer,
          BridgeTransformProp.rotation),
    ));
  }
  return (boxes: boxes, entries: entries);
}
class _From extends CustomClipper<Rect> {
  final double fraction;
  const _From(this.fraction);

  @override
  Rect getClip(Size size) => Rect.fromLTRB(
      size.width * fraction.clamp(0.0, 1.0), 0, size.width, size.height);

  @override
  bool shouldReclip(_From old) => old.fraction != fraction;
}

class _MissingBadge extends StatefulWidget {
  final List<FootageReference> footage;
  const _MissingBadge({required this.footage});

  @override
  State<_MissingBadge> createState() => _MissingBadgeState();
}

class _MissingBadgeState extends State<_MissingBadge> {
  int _missing = 0;
  int _round = 0;
  StreamSubscription? _changes;

  @override
  void initState() {
    super.initState();
    _probe();
    // A relink changes the count without changing the layers.
    _changes = Provider.of<LumitState>(context, listen: false)
        .onChange
        .listen((event) {
      if (event.items) {
        _probe();
      }
    });
  }

  @override
  void dispose() {
    _changes?.cancel();
    super.dispose();
  }

  @override
  void didUpdateWidget(_MissingBadge old) {
    super.didUpdateWidget(old);
    Set<UuidValue> ids(_MissingBadge of) =>
        {for (final f in of.footage) f.internalid};
    if (!setEquals(ids(old), ids(widget))) _probe();
  }

  Future<void> _probe() async {
    final round = ++_round;
    var count = 0;
    final each = {for (final f in widget.footage) f.internalid: f};
    for (final f in each.values) {
      // A probe outlives the document it was started for: opening a project
      // clears the engine's registry, and every reference held from the
      // outgoing one throws from here on. There is no missing media in a
      // document that is gone — drop the count and wait to be rebuilt with the
      // new project's footage.
      try {
        if (await f.getStatus() == LumitMediaStatus.missing) count++;
      } catch (_) {
        return;
      }
    }
    // An older count that lands late is dropped.
    if (!mounted || round != _round) return;
    if (count != _missing) setState(() => _missing = count);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    if (_missing == 0) return const SizedBox.shrink();
    return GlassChip(
      key: const ValueKey('viewer-missing'),
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          lumitIcon(LumitIcon.unlink, size: iconSize, color: t.warning),
          const SizedBox(width: 6),
          Text(
            l10n.missingFileCount(_missing),
            style: t.small.copyWith(color: t.warning),
          ),
        ],
      ),
    );
  }
}

/// The message the Viewer shows in place of a picture when the picture is on
/// one graphics card and Flutter is drawing with another.
///
/// In plain terms: a laptop with two graphics cards can give the renderer one
/// and the window the other, and NVIDIA's driver can't share a picture with
/// another card. The Linux runner refuses that hand-off, since taking it
/// crashed the application, and this says so where the picture would have
/// been, with what to do about it. Nothing is drawn on any machine where the
/// runner hasn't refused, which is every Windows and macOS machine and nearly
/// every Linux one.
class ViewerGpuMismatchNotice extends StatelessWidget {
  const ViewerGpuMismatchNotice({super.key});

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<bool>(
        valueListenable: ViewerTextureController.gpuMismatch,
        builder: (context, refused, _) {
          if (!refused) return const SizedBox.shrink();
          final t = ThemeScope.of(context).theme;
          return IgnorePointer(
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 440),
                child: Padding(
                  key: const ValueKey('viewer-gpu-mismatch'),
                  padding: const EdgeInsets.all(12),
                  child: GlassChip(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                  child: Text(
                    l10n.viewerGpuMismatch,
                    textAlign: TextAlign.center,
                    style: t.small.copyWith(color: t.warning),
                  ),
                  ),
                ),
              ),
            ),
          );
        },
      );
}

/// How the picture's texture is sampled, given how much of it lands on how
/// many screen pixels.
///
/// Three sizes decide this, and only their product matters. [shownScale] is the
/// picture's width on screen as a share of the comp's — the percentage the bar
/// reads out. [tier] is the preview divisor the frame was actually made at
/// (1 Full, 2 Half, 4 Quarter), so the texture is that many times smaller than
/// the comp. [devicePixelRatio] turns the first, which is in logical pixels,
/// into the real ones the rasteriser samples into. Multiply them and the answer
/// is how many screen pixels each texture pixel gets.
///
/// **Below one, the texture is being minified, and nearest sampling is wrong.**
/// It keeps one source pixel out of every few and throws the rest away, which
/// is not a smaller picture but a different one — edges break up, fine detail
/// crawls, and the whole frame reads as soft and faintly busy. That is what a
/// Viewer below 100 % was doing. [FilterQuality.medium] mipmaps instead, which
/// is the cheap, clean equivalent of the Lanczos the exporter resizes with:
/// one prefiltered sample rather than a pile of taps.
///
/// At or past 1:1 the picture is *magnified*, and nearest is the honest answer:
/// a zoomed pixel should be a square, because the reason to zoom in is to look
/// at the pixels. [smooth] is the Settings toggle that hands the blending back.
///
/// Note the product: a half-resolution frame shown at 80 % is not 0.56 of
/// native, because the engine renders to the *panel's* fit rather than the
/// zoom. It is 0.8 × 2 = 1.6 texture pixels per screen pixel — magnified, and
/// filtered as such. The two never multiply behind the bar's back.
FilterQuality viewerPictureFilter({
  required double shownScale,
  required int tier,
  required double devicePixelRatio,
  required bool smooth,
}) {
  final perTexel = shownScale * (tier < 1 ? 1 : tier) * devicePixelRatio;
  if (perTexel < 0.999) return FilterQuality.medium;
  return smooth ? FilterQuality.low : FilterQuality.none;
}

/// Whatever the worker last published, in the chosen channel — always a
/// platform texture: frames only ever arrive as GPU handles.
class _Picture extends StatelessWidget {
  final LumitUiState uiState;
  final ViewerChannel channel;

  final double shownScale;

  /// Which view's picture this is. Several views can be on screen at once,
  /// each with its own texture (docs/impl/multi-viewer.md §3.3).
  final int viewId;

  const _Picture({
    required this.uiState,
    required this.channel,
    required this.shownScale,
    required this.viewId,
  });

  @override
  Widget build(BuildContext context) {
    final dpr = MediaQuery.devicePixelRatioOf(context);
    return ValueListenableBuilder<int?>(
      valueListenable: uiState.textureOf(viewId),
      builder: (context, textureId, _) => ValueListenableBuilder<int>(
        valueListenable: uiState.previewTier,
        builder: (context, tier, _) => ValueListenableBuilder<int?>(
          valueListenable: uiState.draftView,
          builder: (context, draft, _) {
            final picture = textureId != null
                ? viewerPicture(
                    textureId,
                    filterQuality: viewerPictureFilter(
                      shownScale: shownScale,
                      tier: tier,
                      devicePixelRatio: dpr,
                      // A draft reads as soft, never as blocks.
                      smooth: uiState.workspace.smoothZoomedViewer ||
                          draft == viewId,
                    ),
                  )
                : const SizedBox.expand();
            return Stack(
              fit: StackFit.passthrough,
              children: [
                pictureChannelFilter(channel, picture),
                ValueListenableBuilder<bool>(
                  valueListenable: uiState.viewerSuspended,
                  builder: (context, suspended, _) {
                    if (!suspended) return const SizedBox.shrink();
                    final t = ThemeScope.of(context).theme;
                    return Positioned(
                      left: 0,
                      right: 0,
                      bottom: 0,
                      child: IgnorePointer(
                        child: Container(
                          key: const ValueKey('viewer-suspended'),
                          color: t.error,
                          padding: const EdgeInsets.symmetric(vertical: 2),
                          alignment: Alignment.center,
                          child: Text(l10n.viewerUpdatesSuspended,
                              style: t.small.copyWith(color: t.surface0)),
                        ),
                      ),
                    );
                  },
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}

/// [picture] shown in [channel] — clipped, which is the whole point.
///
/// The channel matrices below force alpha opaque, so they turn transparent
/// black into solid black. A filter that changes transparent pixels cannot be
/// confined to where its child painted — the rasteriser has to run it over
/// every pixel the current clip allows. Without a clip of its own that is the
/// whole window, which is why picking Red painted the toolbar and the side
/// panel flat black along with the Viewer's surround.
Widget pictureChannelFilter(ViewerChannel channel, Widget picture) {
  final filter = channelFilterFor(channel);
  if (filter == null) return picture;
  return ClipRect(child: ColorFiltered(colorFilter: filter, child: picture));
}

/// The matrix that isolates one channel, or null for the full picture.
///
/// A single channel is shown as grey rather than tinted — the point of looking
/// at one is to judge its *values*, and a red picture is harder to read than a
/// grey one. Alpha is copied into all three, which is what makes a matte
/// legible.
ColorFilter? channelFilterFor(ViewerChannel channel) => switch (channel) {
      ViewerChannel.rgb => null,
      ViewerChannel.red => const ColorFilter.matrix(<double>[
          1, 0, 0, 0, 0,
          1, 0, 0, 0, 0,
          1, 0, 0, 0, 0,
          0, 0, 0, 0, 255,
        ]),
      ViewerChannel.green => const ColorFilter.matrix(<double>[
          0, 1, 0, 0, 0,
          0, 1, 0, 0, 0,
          0, 1, 0, 0, 0,
          0, 0, 0, 0, 255,
        ]),
      ViewerChannel.blue => const ColorFilter.matrix(<double>[
          0, 0, 1, 0, 0,
          0, 0, 1, 0, 0,
          0, 0, 1, 0, 0,
          0, 0, 0, 0, 255,
        ]),
      ViewerChannel.alpha => const ColorFilter.matrix(<double>[
          0, 0, 0, 1, 0,
          0, 0, 0, 1, 0,
          0, 0, 0, 1, 0,
          0, 0, 0, 0, 255,
        ]),
    };

/// The part of the transparency board worth painting: what is both picture and
/// panel.
///
/// The board used to be a widget the size of the *picture*, which at 800 % on an
/// HD composition is 15360 pixels across — an 8-pixel grid over that is half a
/// million rectangles a paint, for the few thousand that are on screen. Bounding
/// it by the panel is what keeps the cost of the board the same at every
/// magnification.
Rect checkerArea(Rect picture, Size panel) =>
    picture.intersect(Offset.zero & panel);

/// [rect] with every edge on a whole device pixel.
///
/// The picture and its checkerboard are given the same rectangle, but they
/// rasterise it differently — the board through an anti-aliased canvas, the
/// platform texture without — so a fractional edge showed as a soft row of
/// board sticking out under the picture. Snapping the shared rectangle is
/// what makes "the same rectangle" true on screen and not just in the layout.
Rect snapToDevicePixels(Rect rect, double dpr) {
  double snap(double v) => (v * dpr).roundToDouble() / dpr;
  return Rect.fromLTRB(
      snap(rect.left), snap(rect.top), snap(rect.right), snap(rect.bottom));
}

/// The wireframes over the picture in a 3D view (docs/impl/camera.md §6): every
/// 3D layer's rectangle, every camera's frustum, every light, and the ground,
/// the comp's frame and the axes.
///
/// **Asked for once per change, never in a build.** The engine gathers them and
/// projects them through the view's own matrix, which is a walk of the whole
/// composition; the frame, the document, the view and what is asked for can
/// change the answer, and this asks when one of them does and holds the reply.
class ViewerWireframeLayer extends StatefulWidget {
  final CompositionReference comp;

  /// The pose the picture is being drawn through, which is also the pose the
  /// wireframes are projected through. Null for the comp's own camera.
  final BridgeCameraPose? view;

  final bool ask;

  final bool ground;
  final bool grid;

  final List<double>? axes;

  final List<UuidValue>? only;

  final int frame;
  final int? revision;

  /// The footage sizes the frontend has already probed. The engine's own probe
  /// lives on the worker and this call does not, so what is known travels with
  /// the ask.
  final List<BridgeMediaSize> mediaSizes;

  final Rect fitted;
  final Size compSize;

  final Set<UuidValue> selected;

  final Color layerLine;
  final Color selectedLine;
  final Color cameraLine;
  final Color lightLine;
  final Color groundLine;
  final Color frameLine;

  const ViewerWireframeLayer({
    super.key,
    required this.comp,
    required this.view,
    required this.ask,
    required this.ground,
    this.grid = true,
    required this.axes,
    required this.only,
    required this.frame,
    required this.revision,
    required this.mediaSizes,
    required this.fitted,
    required this.compSize,
    required this.selected,
    required this.layerLine,
    required this.selectedLine,
    required this.cameraLine,
    required this.lightLine,
    required this.groundLine,
    required this.frameLine,
  });

  @override
  State<ViewerWireframeLayer> createState() => _ViewerWireframeLayerState();
}

class _ViewerWireframeLayerState extends State<ViewerWireframeLayer> {
  BridgeWireframes? _wires;

  @override
  void initState() {
    super.initState();
    _fetch();
  }

  @override
  void didUpdateWidget(ViewerWireframeLayer old) {
    super.didUpdateWidget(old);
    // The rectangle, the selection and the colours move with the panel, the
    // Timeline and the theme, and none of them changes what the engine would
    // answer.
    if (old.comp != widget.comp ||
        old.view != widget.view ||
        old.ask != widget.ask ||
        old.ground != widget.ground ||
        old.grid != widget.grid ||
        !listEquals(old.only, widget.only) ||
        old.frame != widget.frame ||
        !listEquals(old.mediaSizes, widget.mediaSizes) ||
        old.revision != widget.revision) {
      _fetch();
    }
  }

  /// Assigned rather than set: this runs from [initState] and
  /// [didUpdateWidget], both of which are followed by a build anyway.
  void _fetch() {
    if (!widget.ask) {
      _wires = null;
      return;
    }
    try {
      _wires = widget.comp.wireframes(
        frame: widget.frame,
        view: widget.view,
        ground: widget.ground,
        grid: widget.grid,
        only: widget.only,
        mediaSizes: widget.mediaSizes,
      );
    } catch (_) {
      _wires = null;
    }
  }

  @override
  Widget build(BuildContext context) => SelectionPaint<UuidValue>(
    selected: {...widget.selected},
    builder: (motion) => CustomPaint(
      painter: ViewerWireframePainter(
        motion: motion,
        wires: _wires,
        fitted: widget.fitted,
        compSize: widget.compSize,
        selected: widget.selected,
        ground: widget.ground,
        axes: widget.axes,
        layerLine: widget.layerLine,
        selectedLine: widget.selectedLine,
        cameraLine: widget.cameraLine,
        lightLine: widget.lightLine,
        groundLine: widget.groundLine,
        frameLine: widget.frameLine,
      ),
    ),
  );
}

/// Which way the world's x, y and z point as the view with [rows] sees them,
/// three numbers each: across, down, and away from the eye. Each is a column
/// of the view's turn, read off the rows `ViewProjections` holds.
List<double> viewAxes(List<double> rows, Size comp) => [
  for (var k = 0; k < 3; k++)
    ...() {
      final x = rows[k] - comp.width / 2 * rows[8 + k];
      final y = rows[4 + k] - comp.height / 2 * rows[8 + k];
      return [
        x,
        y,
        rows[8 + k].sign * math.sqrt(math.max(0.0, 1 - x * x - y * y)),
      ];
    }(),
];

/// How far in from the panel's bottom left corner the corner axes' middle
/// sits, and how long their arms are, in screen pixels.
const double _triadInset = 30;
const double _triadArm = 18;

/// The wireframes themselves, in comp pixels taken through the picture's own
/// rectangle. The engine has already cut every line at the eye.
class ViewerWireframePainter extends CustomPainter {
  final BridgeWireframes? wires;
  final Rect fitted;
  final Size compSize;
  final Set<UuidValue> selected;
  final bool ground;
  final List<double>? axes;
  final Color layerLine;
  final Color selectedLine;
  final Color cameraLine;
  final Color lightLine;
  final Color groundLine;
  final Color frameLine;

  final SelectionMotion<UuidValue> motion;

  ViewerWireframePainter({
    required this.motion,
    required this.wires,
    required this.fitted,
    required this.compSize,
    required this.selected,
    required this.ground,
    required this.axes,
    required this.layerLine,
    required this.selectedLine,
    required this.cameraLine,
    required this.lightLine,
    required this.groundLine,
    required this.frameLine,
  }) : super(repaint: motion);

  double get _sx => compSize.width == 0 ? 0 : fitted.width / compSize.width;
  double get _sy => compSize.height == 0 ? 0 : fitted.height / compSize.height;

  Offset _at(double x, double y) =>
      Offset(fitted.left + x * _sx, fitted.top + y * _sy);

  /// Every line in [lines], [stride] numbers to a line, the first four its
  /// two ends.
  void _lines(Canvas canvas, Float64List lines, Paint paint, {int stride = 4}) {
    for (var i = 0; i + 3 < lines.length; i += stride) {
      canvas.drawLine(
        _at(lines[i], lines[i + 1]),
        _at(lines[i + 2], lines[i + 3]),
        paint,
      );
    }
  }

  Paint _stroke(Color colour, [double width = 1]) => Paint()
    ..color = colour
    ..style = PaintingStyle.stroke
    ..strokeWidth = width;

  @override
  void paint(Canvas canvas, Size size) {
    if (axes case final axes?) _triad(canvas, size, axes);
    final wires = this.wires;
    if (wires == null) return;

    if (ground) {
      final g = wires.ground;
      final paint = _stroke(groundLine);
      for (var i = 0; i + 4 < g.length; i += 5) {
        paint.color = groundLine.withValues(alpha: groundLine.a * g[i + 4]);
        canvas.drawLine(_at(g[i], g[i + 1]), _at(g[i + 2], g[i + 3]), paint);
      }
      _lines(canvas, wires.frame, _stroke(frameLine));
      final a = wires.axes;
      for (var i = 0; i + 4 < a.length; i += 5) {
        canvas.drawLine(
          _at(a[i], a[i + 1]),
          _at(a[i + 2], a[i + 3]),
          _stroke(gizmoAxisColours[a[i + 4].round().clamp(0, 2)], 1.5),
        );
      }
    }

    Color colour(UuidValue id, Color quiet) => Color.lerp(
      quiet,
      selectedLine,
      motion.amount(id, selected.contains(id)),
    )!;
    for (final layer in wires.layers) {
      _lines(canvas, layer.lines, _stroke(colour(layer.layer, layerLine)));
    }
    for (final camera in wires.cameras) {
      _lines(canvas, camera.lines, _stroke(colour(camera.layer, cameraLine)));
    }
    for (final light in wires.lights) {
      final paint = _stroke(colour(light.layer, lightLine));
      _lines(canvas, light.lines, paint);
      // A selected light already wears the layer controls' mark.
      if (light.at.inFront && !selected.contains(light.layer)) {
        _lightMark(canvas, _at(light.at.x, light.at.y), light.kind, paint);
      }
    }
  }

  void _lightMark(
    Canvas canvas,
    Offset at,
    BridgeWireLightKind kind,
    Paint paint,
  ) {
    canvas.drawCircle(at, 3.5, paint);
    if (kind != BridgeWireLightKind.point) return;
    for (var i = 0; i < 8; i++) {
      final d = Offset(math.cos(i * math.pi / 4), math.sin(i * math.pi / 4));
      canvas.drawLine(at + d * 6, at + d * 9, paint);
    }
  }

  void _triad(Canvas canvas, Size size, List<double> o) {
    if (o.length < 9) return;
    final centre = Offset(_triadInset, size.height - _triadInset);
    final order = [0, 1, 2]..sort((a, b) => o[b * 3 + 2].compareTo(o[a * 3 + 2]));
    for (final k in order) {
      final end = centre + Offset(o[k * 3], o[k * 3 + 1]) * _triadArm;
      final colour = o[k * 3 + 2] > 0
          ? gizmoAxisColours[k].withValues(alpha: 0.5)
          : gizmoAxisColours[k];
      canvas.drawLine(centre, end, _stroke(colour, 2));
      canvas.drawCircle(end, 2.5, Paint()..color = colour);
    }
  }

  @override
  bool shouldRepaint(ViewerWireframePainter old) =>
      old.wires != wires ||
      old.fitted != fitted ||
      old.compSize != compSize ||
      !setEquals(old.selected, selected) ||
      old.ground != ground ||
      !listEquals(old.axes, axes) ||
      old.layerLine != layerLine ||
      old.selectedLine != selectedLine ||
      old.cameraLine != cameraLine ||
      old.lightLine != lightLine ||
      old.groundLine != groundLine ||
      old.frameLine != frameLine;
}

class _PointersPainter extends CustomPainter {
  final ShareState share;
  final CompositionReference comp;
  final Rect fitted;
  final Size compSize;
  final LumitTheme theme;

  _PointersPainter({
    required this.share,
    required this.comp,
    required this.fitted,
    required this.compSize,
    required this.theme,
  }) : super(repaint: share);

  static const double _dot = 4;
  static const double _gap = 4;

  static const double _padX = 4;
  static const double _padY = 1;

  @override
  void paint(Canvas canvas, Size size) {
    final space = ShapeSpace.ofComp(fitted: fitted, compSize: compSize);
    for (final person in share.inComp(comp)) {
      final x = person.cursorX, y = person.cursorY;
      if (x == null || y == null) continue;
      final at = space.toScreen(x, y);
      final colour = theme.personColour(person.colour);
      // Ringed in the darkest surface, so the dot reads over any picture.
      canvas.drawCircle(at, _dot + 1, Paint()..color = theme.surface0);
      canvas.drawCircle(at, _dot, Paint()..color = colour);
      // The name on a plate of its own, edged in the person's colour: the
      // theme's own text on the theme's own ground stays legible whatever the
      // picture underneath is.
      final name = TextPainter(
        text: TextSpan(
          text: person.name,
          style: theme.small.copyWith(color: theme.textPrimary),
        ),
        textDirection: TextDirection.ltr,
        maxLines: 1,
      )..layout();
      final plate = RRect.fromRectAndRadius(
        Rect.fromLTWH(at.dx + _dot + _gap, at.dy + _dot,
            name.width + _padX * 2, name.height + _padY * 2),
        Radius.circular(theme.m.rSm),
      );
      canvas.drawRRect(plate, Paint()..color = theme.m.glass);
      canvas.drawRRect(
        plate,
        Paint()
          ..color = colour
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1,
      );
      name.paint(canvas, plate.outerRect.topLeft + const Offset(_padX, _padY));
      name.dispose();
    }
  }

  @override
  bool shouldRepaint(_PointersPainter old) =>
      old.share != share ||
      old.comp != comp ||
      old.fitted != fitted ||
      old.compSize != compSize ||
      old.theme != theme;
}

/// The transparency checkerboard behind the picture.
///
/// [picture] is where the picture is drawn in the panel; the board fills that
/// and no more, and only the part of it that is on screen is ever painted. The
/// squares stay pinned to the picture's own top-left, so panning slides the
/// board with the picture instead of the picture swimming over a fixed grid.
class TransparencyGridPainter extends CustomPainter {
  final LumitTheme theme;
  final Rect picture;
  const TransparencyGridPainter(this.theme, this.picture);

  static const double _square = 8;

  @override
  void paint(Canvas canvas, Size size) {
    final area = checkerArea(picture, size);
    if (area.isEmpty) return;
    final light = Paint()..color = theme.surface2;
    final dark = Paint()..color = theme.surface1;
    canvas.save();
    canvas.clipRect(area);
    canvas.drawRect(area, dark);
    // Start on the square the picture's own grid has at this corner, so the
    // pattern does not shift as the picture is panned across the panel.
    double alignedStart(double edge, double origin) =>
        origin + ((edge - origin) / _square).floorToDouble() * _square;
    final startX = alignedStart(area.left, picture.left);
    final startY = alignedStart(area.top, picture.top);
    for (var y = startY; y < area.bottom; y += _square) {
      for (var x = startX; x < area.right; x += _square) {
        final odd = (((x - picture.left) / _square).round() +
                ((y - picture.top) / _square).round())
            .isOdd;
        if (odd) continue;
        canvas.drawRect(Rect.fromLTWH(x, y, _square, _square), light);
      }
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(TransparencyGridPainter old) =>
      old.theme != theme || old.picture != picture;
}

const double viewerTagLeft = 16;
const double viewerTagTop = 8;

/// The selection's name over the picture's corner (the mockup's TITLE
/// chip).
///
/// **Why it is worth a mark on the picture.** Selection is agreed in four
/// places — the Timeline, the graph, the properties and the Viewer — and until
/// now the Viewer was the one that only showed it as a box. A box says *where*;
/// the chip says *what*, which is the question a comp with six similar layers
/// actually raises.
///
/// It is `animated`, not `accent` (§3.1): the closed list gives that colour to
/// "this is selected or in hand", which is exactly what this says, and it is
/// the colour of the box it names.
class ViewerTag extends StatelessWidget {
  final LumitUiState uiState;

  final double band;

  const ViewerTag({super.key, required this.uiState, this.band = 0});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // Off the read model and the selection, both of which move without this
    // panel being rebuilt.
    return ListenableBuilder(
      listenable: Listenable.merge([uiState.model, uiState.selectedLayers]),
      builder: (context, _) {
        final picked = uiState.selectedLayerIds;
        String? name;
        for (final entry in uiState.model.heldLayers) {
          if (picked.contains(entry.layer.internallayerId)) {
            // The tag names the box, and a sound has none.
            if ((entry.info.kind == BridgeLayerKind.nullLayer || uiState.model.media.hasPicture(entry))) name = shownLayerName(entry.info);
            break;
          }
        }
        if (name == null || name.isEmpty) return const SizedBox.shrink();
        final more = picked.length - 1;
        return Positioned(
          left: viewerTagLeft + band,
          top: viewerTagTop + band,
          child: IgnorePointer(
            child: GlassChip(
              key: const ValueKey('viewer-tag'),
              constraints: const BoxConstraints(maxWidth: viewerTagMaxWidth),
              child: Row(mainAxisSize: MainAxisSize.min, children: [
                Flexible(
                  child: Text(
                    name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.small.copyWith(color: t.textPrimary),
                  ),
                ),
                if (more > 0) ...[
                  const SizedBox(width: 4),
                  Text(
                    '+$more',
                    style: t.mono.copyWith(
                        fontSize: barValueTextSize, color: t.textMuted),
                  ),
                ],
              ]),
            ),
          ),
        );
      },
    );
  }
}

const double viewerTagMaxWidth = 220;
