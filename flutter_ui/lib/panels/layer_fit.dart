// Fit to comp: Scale and Position written so a layer's box meets the frame.
//
// Worked from the box the Viewer draws, through the parent chain, flat. A 3D
// layer is fitted on its own plane as if seen square on, since a camera may
// see it from anywhere.

import 'package:lumit_flutter/state/group_clock.dart' show onClock;
import 'dart:math' as math;

import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show MenuEntry;
import '../shell/menu_layer_frb.dart' show onSelection;
import '../state/animated_mask_paths.dart';
import '../state/comp_time.dart';
import '../state/layer_bounds.dart' show captionGeometry;
import '../state/scene_layers.dart';
import '../state/view_projection.dart' show flatView;
import 'graph_maths.dart' show rationalSeconds;
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'picture_crop.dart';
import 'transform_rows_frb.dart' show writeTransforms;
import 'viewer_artwork.dart' show clipPlacementMap;
import 'viewer_layer_map.dart';
import 'viewer_stage.dart' show layerMapOf, mapMoved, parentMatrix, readInComp, wordsMoved;
import 'package:lumit_flutter/state/group_clock.dart';

enum LayerFit { inside, fill, width, height }

bool canFit(BridgeLayerEntry entry) {
  final tf = entry.info.transform;
  return !const {
        BridgeLayerKind.camera,
        BridgeLayerKind.light,
        BridgeLayerKind.audio,
        BridgeLayerKind.bus,
        BridgeLayerKind.nullLayer,
        ...sceneKinds,
      }.contains(entry.info.kind) &&
      !(entry.info.follows?.pinned ?? false) &&
      ![tf.scaleX, tf.scaleY, tf.positionX, tf.positionY]
          .any((s) => s is BridgeScalar_Expression);
}

({Size size, Offset shift}) pictureBox(
    BridgeLayerEntry entry, LumitUiState ui, CompositionReference comp) {
  final frame = ui.playheadFrame.value;
  final paths = AnimatedMaskPaths.at(comp, frame, [entry]);
  final size = ui.layerBounds.boundsOf(entry,
      compSize: comp.getSize(),
      revision: ui.model.heldRevision,
      t: rationalSeconds(ui.timeOn(entry.layer, comp)),
      frame: frame,
      art: paths.artOf(entry));
  final (dx, dy) = paths.shiftOf(entry.layer.internallayerId);
  return (size: size, shift: Offset(dx, dy) + wordsMoved(ui, entry, frame));
}

Rect _frameOf(
    BridgeLayerEntry entry, LumitUiState ui, CompositionReference comp) {
  final caption = ui.captionTracks.owns(entry.layer.internalcompId.toString())
      ? captionGeometry(entry.info.textSource, entry.info.textSource?.text ?? '') : null;
  final bounds = caption?.raster ?? pictureBox(entry, ui, comp).size;
  return transformCropRect(entry, bounds, () => ui.timeOn(entry.layer, comp),
          ui.model.heldRevision) ??
      caption?.paragraph ??
      Offset.zero & bounds;
}

Rect shownFrame(
    BridgeLayerEntry entry, LumitUiState ui, CompositionReference comp) {
  final whole =
      _frameOf(entry, ui, comp).shift(pictureBox(entry, ui, comp).shift);
  if (entry.info.kind != BridgeLayerKind.sequence) return whole;
  final (frame, time) = (ui.frameOn(entry.layer), ui.timeOn(entry.layer, comp));
  final clip = entry.info.clips
      .where((c) => frame >= c.startFrame && frame < c.endFrame)
      .firstOrNull;
  if (clip == null || clip.sourceIsAdjustment) return whole;
  final content = clip.placementTransform;
  final (width, height) = content == null
      ? entry.layer.clipPictureSize(clip: clip.id)
      : (content.width, content.height);
  final size = Size(width, height);
  final revision = ui.model.heldRevision;
  var shown = transformCropRect(entry, size, () => time, revision, clip: clip) ??
      Offset.zero & size;
  if (content != null) {
    final map = clipPlacementMap(content, content.transform, time);
    final corners = [
      map.toScreen(shown.left, shown.top),
      map.toScreen(shown.right, shown.top),
      map.toScreen(shown.right, shown.bottom),
      map.toScreen(shown.left, shown.bottom),
    ];
    shown = corners.fold(Rect.fromPoints(corners.first, corners.first),
        (box, at) => box.expandToInclude(Rect.fromPoints(at, at)));
  }
  final cut = transformCropRect(
      entry, pictureBox(entry, ui, comp).size, () => time, revision);
  return cut == null || !cut.overlaps(shown) ? shown : cut.intersect(shown);
}

ViewerLayerMap mapInComp(
    BridgeLayerEntry entry, LumitUiState ui, CompositionReference comp) {
  final frame = ui.playheadFrame.value;
  BridgeRational at(LayerReference layer) => ui.timeOn(layer, comp);
  final revision = ui.model.heldRevision;
  final placed = layerMapOf(
    entry,
    {for (final e in ui.model.heldLayers) e.layer.internallayerId: e},
    (e) => e.info.transform,
    readInComp(AnimatedMaskPaths.at(comp, frame, ui.model.heldLayers), at,
        revision),
    origin: Offset.zero,
    viewScale: 1,
    view: () => flatView,
    time: at,
    orientTurn: (e) => ui.orientTurns.of(e,
        frame: frame, revision: revision, generation: ui.solveLanded.value),
    carried: (e) => ui.pointTracking.carried(e, frame),
    cameraPose: (camera) => ui.cameraPoses.ownOf(camera.layer,
        id: camera.layer.internallayerId,
        frame: frame,
        revision: revision,
        generation: ui.solveLanded.value),
  );
  return mapMoved(placed, wordsMoved(ui, entry, frame));
}

void _fit(
  BridgeLayerEntry entry,
  LayerFit how,
  LumitUiState ui,
  CompositionReference comp,
) {
  final frame = ui.playheadFrame.value;
  BridgeRational at(LayerReference layer) => ui.timeOn(layer, comp);
  final revision = ui.model.heldRevision;
  final read = readInComp(
      AnimatedMaskPaths.at(comp, frame, ui.model.heldLayers), at, revision);
  final byId = <UuidValue, BridgeLayerEntry>{
    for (final e in ui.model.heldLayers) e.layer.internallayerId: e
  };
  BridgeOrientTurn? turnOf(BridgeLayerEntry e) => ui.orientTurns.of(e,
      frame: frame, revision: revision, generation: ui.solveLanded.value);
  final parent = parentMatrix(entry, byId, (e) => e.info.transform, read,
          time: at,
          orientTurn: turnOf,
          carried: (e) => ui.pointTracking.carried(e, frame));
  final tf = entry.info.transform;
  double value(BridgeScalar s, BridgeTransformProp p) =>
      read(s, entry.layer, p);
  final (sx, sy) = (
    value(tf.scaleX, BridgeTransformProp.scaleX),
    value(tf.scaleY, BridgeTransformProp.scaleY),
  );
  final (px, py) = (
    value(tf.positionX, BridgeTransformProp.positionX),
    value(tf.positionY, BridgeTransformProp.positionY),
  );
  final moved = wordsMoved(ui, entry, frame);
  // Comp pixels: the view at one to one, from the frame's corner.
  final map = ViewerLayerMap.of(
    positionX: px,
    positionY: py,
    anchorX: value(tf.anchorX, BridgeTransformProp.anchorX) - moved.dx,
    anchorY: value(tf.anchorY, BridgeTransformProp.anchorY) - moved.dy,
    scaleXPercent: sx * (turnOf(entry)?.size ?? 1),
    scaleYPercent: sy * (turnOf(entry)?.size ?? 1),
    rotationDegrees: value(tf.rotation, BridgeTransformProp.rotation) +
        (turnOf(entry)?.degrees ?? 0),
    origin: Offset.zero,
    viewScale: 1,
    parent: parent == null ? null : flattened(parent),
  );
  final size = comp.getSize();
  final clocked = onClock(comp,entry.layer);
  final r = _frameOf(entry, ui, comp);
  if (r.isEmpty) return;
  final corners = [
    map.toScreen(r.left, r.top),
    map.toScreen(r.right, r.top),
    map.toScreen(r.right, r.bottom),
    map.toScreen(r.left, r.bottom),
  ];
  final xs = corners.map((c) => c.dx);
  final ys = corners.map((c) => c.dy);
  final box = Rect.fromLTRB(xs.reduce(math.min), ys.reduce(math.min),
      xs.reduce(math.max), ys.reduce(math.max));
  if (box.width <= 0 || box.height <= 0) return;
  final (across, down) = (
    size.width / box.width,
    size.height / box.height,
  );
  final k = switch (how) {
    LayerFit.inside => math.min(across, down),
    LayerFit.fill => math.max(across, down),
    LayerFit.width => across,
    LayerFit.height => down,
  };
  // The box grows about the anchor, so the anchor goes where it needs to be
  // for the grown box to sit in the middle of the frame.
  final anchor = map.parentToScreen(px, py);
  final middle = Offset(size.width / 2, size.height / 2);
  final place = map.parentOf(middle - (box.center - anchor) * k);
  writeTransforms(entry.layer, tf,
    props: const [
      BridgeTransformProp.scaleX,
      BridgeTransformProp.scaleY,
      BridgeTransformProp.positionX,
      BridgeTransformProp.positionY,
    ],
    values: [
      scalarWithValueAt(tf.scaleX, sx * k, clocked, ui.playheadFrame.value),
      scalarWithValueAt(tf.scaleY, sy * k, clocked, ui.playheadFrame.value),
      scalarWithValueAt(tf.positionX, place.dx, clocked, ui.playheadFrame.value),
      scalarWithValueAt(tf.positionY, place.dy, clocked, ui.playheadFrame.value),
    ],
  );
}

List<MenuEntry> fitRows(LumitState app, LumitUiState ui) {
  final comp = ui.selectedComp;
  VoidCallback? fit(LayerFit Function() how) => comp == null
      ? null
      : onSelection(app, ui, (entry) => _fit(entry, how(), ui, comp),
          when: canFit, parentsFirst: true);
  return [
    MenuEntry(
      l10n.menuFitToComp,
      fit(() {
        final keys = HardwareKeyboard.instance;
        final shiftAlone =
            keys.isShiftPressed && keys.physicalKeysPressed.length == 1;
        return shiftAlone ? LayerFit.fill : LayerFit.inside;
      }),
      action: 'layer.fit',
    ),
    MenuEntry(l10n.menuFillComp, fit(() => LayerFit.fill)),
    MenuEntry(l10n.menuFitToCompWidth, fit(() => LayerFit.width),
        action: 'layer.fit.width'),
    MenuEntry(l10n.menuFitToCompHeight, fit(() => LayerFit.height),
        action: 'layer.fit.height'),
  ];
}
