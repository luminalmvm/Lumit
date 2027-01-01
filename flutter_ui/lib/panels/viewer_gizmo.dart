// The Viewer's layer controls: the wireframe boxes, the handles that scale and
// rotate, the click that selects, the drag that moves, and the marquee that
// selects several at once (docs/07 §2.3).
//
// **Whose transform is whose.** Every box is built from the comp read model,
// so drawing costs no bridge calls. Edits go through the layer's own
// reference handle, as everywhere else. A layer whose position is animated also
// has its **motion path** drawn over the picture (docs/07 §2.4) — the line the
// engine sampled, a dot per frame, a box per key — and dragging a key's box
// moves that key.

import '../state/effect_target.dart';
import '../shell/model_settings_dialog.dart' show modelLightNames;
import '../state/os_keys.dart';
import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' show PointMode;

import 'package:flutter/foundation.dart' show listEquals, setEquals;
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart' show BridgeKeyContext;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/lib.dart' show F64Array2;
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/copies.dart';
import '../state/dock.dart' show Panel;
import '../state/film_draw.dart' show filmFollows;
import '../state/mask_colour.dart';
import '../state/motion_paths.dart' show motionPathWith, motionPointAt;
import '../state/settings.dart' show BoxSelect;
import '../state/staged_edit.dart';
import '../theme/materials.dart' show Materials;
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import '../widgets/share_marks.dart';
import '../shell/menu_bar_frb.dart' show menuEntriesFlyout;
import '../shell/menu_layer_frb.dart' show transformRows;
import '../shell/theme_name_dialog.dart' show askThemeName;
import 'motion_keys.dart';
import 'timeline_extras_frb.dart' show DoubleTap, showMenuAt;
import 'timeline_snap.dart' show snapSuspended;
import 'transform_rows_frb.dart' show writeScalar;
import 'viewer_anchor.dart';
import 'viewer_artwork.dart' show ViewerArtwork;
import 'viewer_gizmo_3d.dart';
import 'viewer_layer_map.dart';
import 'viewer_menus.dart';
import 'viewer_motion_grips.dart' show MotionGripHooks;
import 'viewer_overlays.dart' show ViewerOverlayPainter;
import 'viewer_shapes.dart' show bezierPath, stillHalfFeather;
import 'viewer_snap.dart' show snapViewerDrag, viewerSnapTargets;
import '../widgets/marquee.dart';
import 'viewer_tool_cursor.dart' show paintAnchorMark;
import 'viewer_type.dart' show viewerTypeEditRequest;
import 'graph_maths.dart'
    show
        maxInfluence,
        minTangentReach,
        rationalSeconds;
import 'viewer_animation.dart';
import 'layer_fold_frb.dart';
import '../state/property_changes.dart';
import '../state/comp_time.dart' show timeOfFrame;
import 'shape_entries.dart';

const _pointSweepAction = 'viewer.points.sweep';

/// How big a scale handle is drawn, and how far from it a press still counts.
///
/// The handle is a dense-surface control by 15-DESIGN §7.2's reckoning — eight
/// of them on a box that can be small — so it draws at 9px and hit-tests at 32,
/// exactly as the Timeline's keyframes do.
const double gizmoHandleSize = 9;
const double gizmoHandleSlop = 32;

/// How far the rotation bar stands off the top of the box, in screen pixels.
const double gizmoRotateReach = 28;

/// How close a press has to be to the **anchor** handle to grab it, rather than
/// starting a move of the layer.
///
/// Much tighter than [gizmoHandleSlop], and deliberately: the anchor usually
/// sits in the middle of the box, which is also the easiest place to grab a
/// layer to move it. A generous slop there would turn every body drag into a
/// pan-behind — the pivot would slide and the layer would not, which reads as
/// the drag being broken. So the pivot has to be *aimed at*.
const double gizmoAnchorSlop = 16;

/// How far a light's mark reaches either side of its place, in screen pixels.
const double gizmoMarkerReach = 7;

/// The eight scale handles and the rotation knob.
///
/// The scale handles are named for where they sit on the layer's own box, so
/// "topLeft" stays the top left of the *layer* however the layer is turned —
/// which is what makes a rotated box's handles keep dragging the edge you
/// grabbed rather than the one that happens to be uppermost on screen.
enum GizmoHandle {
  topLeft,
  top,
  topRight,
  right,
  bottomRight,
  bottom,
  bottomLeft,
  left,
  rotate,

  /// The anchor point itself: dragging it pans behind — the pivot moves
  /// and the picture stays put, exactly as the Anchor point tool does.
  /// It sits wherever the layer's anchor is, which is usually but not always
  /// the middle of the box.
  anchor;

  /// Where this handle sits on the unit box (0..1 in each axis). The rotation
  /// knob shares the top edge's midpoint and is pushed off the box in screen
  /// space, because its distance is a fixed number of *screen* pixels — it must
  /// stay grabbable however far the picture is zoomed out.
  (double, double) get unit => switch (this) {
        GizmoHandle.topLeft => (0, 0),
        GizmoHandle.top || GizmoHandle.rotate => (0.5, 0),
        GizmoHandle.topRight => (1, 0),
        GizmoHandle.right => (1, 0.5),
        GizmoHandle.bottomRight => (1, 1),
        GizmoHandle.bottom => (0.5, 1),
        GizmoHandle.bottomLeft => (0, 1),
        GizmoHandle.left => (0, 0.5),
        // Not a corner of the box at all — [LayerBox.handleAt] answers this one
        // from the layer's own anchor.
        GizmoHandle.anchor => (0.5, 0.5),
      };

  static const List<GizmoHandle> scaling = [
    GizmoHandle.topLeft,
    GizmoHandle.top,
    GizmoHandle.topRight,
    GizmoHandle.right,
    GizmoHandle.bottomRight,
    GizmoHandle.bottom,
    GizmoHandle.bottomLeft,
    GizmoHandle.left,
  ];
}

/// One layer as the Viewer sees it: its transform, how big its content is, and
/// everything that follows from those two.
class LayerBox {
  final LayerReference layer;
  final UuidValue id;
  final ViewerLayerMap map;
  final ViewerArtwork? placement;
  final UuidValue? clipId;
  final (double, double) sizing;
  final UuidValue? transformEffect;

  static const channels = {
    BridgeTransformProp.anchorX: 'anchor_x',
    BridgeTransformProp.anchorY: 'anchor_y',
    BridgeTransformProp.positionX: 'position_x',
    BridgeTransformProp.positionY: 'position_y',
    BridgeTransformProp.scaleX: 'scale_x',
    BridgeTransformProp.scaleY: 'scale_y',
    BridgeTransformProp.rotation: 'rotation',
  };

  void writeTransform(LayerReference writer, {
    required List<BridgeTransformProp> props,
    required List<BridgeScalar> values,
  }) {
    final effect = transformEffect;
    if (effect == null) {
      writer.setTransforms(clip: clipId, props: props, values: values);
      return;
    }
    final EffectTarget target = (layer: writer.forGraph(null), clip: clipId);
    final stack = target.instances();
    final selected = stack.where((fx) => fx.id() == effect).singleOrNull;
    if (selected == null) return;
    for (final (i, prop) in props.indexed) {
      final id = channels[prop];
      if (id == null) return;
      selected.setValue(id: id, value: BridgeEffectValue.float(values[i]));
    }
    target.layer.setEffects(effects: stack, lightNames: modelLightNames());
  }

  bool get isClip => placement != null || clipId != null;
  BridgeTransform get currentTransform => clipId == null && transformEffect == null ? layer.getTransform() : transform!;

  /// The content's size in layer pixels (see state/layer_bounds.dart).
  final Size bounds;
  final Rect? frameBounds;

  Rect get frameRect => frameBounds ?? Offset.zero & bounds;

  Offset framePoint(double x, double y) {
    final rect = frameRect;
    return Offset(rect.left + x * rect.width, rect.top + y * rect.height);
  }

  /// Whether the layer can be dragged. False where an expression drives the
  /// position, which leaves it no value for a drag to set.
  final bool draggable;

  /// The same for scale and rotation, which is what the handles write.
  final bool scalable;

  /// The layer's masks, so the Viewer can outline them. Read from the
  /// model with everything else, so drawing them costs no bridge calls.
  final List<BridgeMask> masks;

  /// A shape layer's own art, for the same reason and from the same
  /// read. Empty for every other kind of layer.
  ///
  /// A mask and a shape item hold the *same* path type — `BezierPath`, in
  /// `lumit_core::mask` — which is why the points of both can be aimed at,
  /// swept up and dragged by one piece of code. What differs is only where the
  /// edit is written back to: masks one at a time, art via `setShapeContents`.
  final List<BridgeShapeEntry> shapeContents;

  final bool isShape;

  /// The shape item picked in the Timeline, or null. While one is picked its
  /// points are the only ones offered, so one piece of the art can be worked
  /// on without the rest getting in the way.
  final UuidValue? pickedItem;

  /// The items whose points are drawn and can be aimed at: only the one whose
  /// Path row is picked, so a click on the art moves the layer until its path
  /// is asked for.
  Iterable<BridgeShapeItem> get offeredItems => pickedItem == null
      ? const []
      : shapeContents.items.where((i) => i.id == pickedItem);

  /// Where the art's bounding box starts, in the art's own coordinates.
  ///
  /// A shape layer's picture **is** that box, so the layer's pixel (0, 0) is
  /// this corner: a vertex at art (x, y) is drawn at layer pixel
  /// (x − artOrigin.dx, y − artOrigin.dy). Without the subtraction the points
  /// sat a whole bounding box away from the art they belong to — which is what
  /// [shapePoint] exists to stop anyone forgetting.
  final Offset artOrigin;
  final Offset anchorShift;

  /// The layer's rotation in degrees, as the document holds it.
  ///
  /// Carried rather than recovered from [map]'s sine and cosine, which only
  /// ever answer between -180 and 180: a layer wound round twice would snap
  /// back to its first turn the moment the knob was touched.
  final double rotationDegrees;

  final double orientDegrees;
  final double orientSize;

  /// The layer's puppet, or null on a layer nobody has pinned — which
  /// is most layers. Read from the model with everything else, so drawing the
  /// pins over the picture costs no bridge calls.
  final BridgePuppet? puppet;

  /// The layer's motion path, as the engine sampled it, or null on a layer
  /// whose Position is still or whose outline is not drawn. In comp pixels,
  /// because Position is where the anchor lands in the comp.
  final BridgeMotionPath? motionPath;

  /// Whether the layer is a point rather than a box: a light, which has a
  /// place in the scene and no picture. It is drawn as a small mark at its
  /// Position and picked by that.
  final bool marker;

  /// The transform the box was built from, which a 3D handle drag keys or
  /// sets, or null where nothing on the box writes it.
  final BridgeTransform? transform;

  final Vec3? aim;

  /// A Model layer's box: eight corners of three numbers in layer pixels per
  /// box, numbered by the bits of x, y and z. Null on every other layer.
  final List<double>? cube;

  /// The comp frame [cube] was read at, which a click meets the model at.
  final int cubeFrame;

  final List<UuidValue> cubeOwners;
  final Set<UuidValue> litOwners;

  final bool shown;

  const LayerBox({
    required this.layer,
    required this.id,
    required this.map,
    required this.bounds,
    this.frameBounds,
    this.transformEffect,
    required this.draggable,
    required this.scalable,
    required this.rotationDegrees,
    this.placement,
    this.clipId,
    this.sizing = (1, 1),
    this.orientDegrees = 0,
    this.orientSize = 1,
    this.masks = const [],
    this.shapeContents = const [],
    this.isShape = false,
    this.pickedItem,
    this.artOrigin = Offset.zero,
    this.anchorShift = Offset.zero,
    this.puppet,
    this.motionPath,
    this.marker = false,
    this.transform,
    this.aim,
    this.cube,
    this.cubeFrame = 0,
    this.cubeOwners = const [],
    this.litOwners = const {},
    this.shown = true,
  });

  CompositionReference compositionIn(CompositionReference comp) =>
      onClock(placement?.source ?? comp, layer);

  int frameIn(int frame) => placement?.sourceFrame(frame) ?? frame;

  String pointKey(UuidValue path, int index, {bool shape = false}) {
    final address = placement?.editTarget.address;
    final owner = address?.placement.clip ?? clipId ?? id;
    final member = address?.members.stable(path) ?? path;
    return shape
        ? shapePointKey(owner, member, index)
        : maskPointKey(owner, member, index);
  }

  LayerReference get toolOwner => clipId == null ? layer : layer.forGraph(clipId);
  String get transformProperty {
    if (transformEffect case final id?) return effectPath(propertyRoot, id.toString());
    final path = clipId == null ? transformPath(id.toString()) : effectPath(propertyRoot, clipId.toString());
    return placement?.editTarget.propertyPath(path) ?? path;
  }
  String get animationOwner => transformEffect != null
      ? transformProperty
      : placement?.editTarget.propertyRoot ?? propertyRoot;

  String get propertyRoot => clipId == null ? '$id' : clipFoldPrefix(clipId!);

  UuidValue member(LayerReference writer, UuidValue id) =>
      placement?.editTarget.member(writer, id) ?? id;

  void writeShapes(LayerReference writer, List<BridgeShapeEntry> contents,
      {BridgeRational? at}) {
    final ids = placement?.editTarget.idsFor(writer);
    writer.setShapeContents(
        contents: ids == null ? contents : withShapeIds(contents, ids), at: at);
  }

  bool edit(LumitUiState ui, void Function(LayerReference) write) {
    final artwork = placement;
    if (artwork == null) {
      write(toolOwner);
      return true;
    }
    if (ui.selectedComp != artwork.host || ui.cutClip.value != artwork.target) {
      return false;
    }
    return artwork.editTarget.edit(write);
  }

  bool editMask(LumitUiState ui, UuidValue id,
      void Function(LayerReference, UuidValue) write) {
    final artwork = placement;
    if (artwork == null) {
      write(toolOwner, id);
      return true;
    }
    if (ui.selectedComp != artwork.host || ui.cutClip.value != artwork.target) {
      return false;
    }
    return artwork.editTarget.editMask(id, write);
  }

  /// A point of the layer's **art** on screen.
  ///
  /// A mask's vertex is already in layer pixels and goes straight through
  /// [map]; a shape item's is in the art's own coordinates, which sit a
  /// bounding box away. Everything that draws or aims at a shape point comes
  /// through here, so there is one place for that subtraction to live.
  Offset shapePoint(double x, double y) =>
      map.toScreen(x - artOrigin.dx, y - artOrigin.dy);

  /// The same box with some of its view-state replaced — what the in-flight
  /// gestures below are built from. Everything not named is carried, so a copy
  /// can never silently drop a field.
  LayerBox copyWith(
          {LayerReference? layer,
          ViewerArtwork? placement,
          Rect? frameBounds,
          ViewerLayerMap? map,
          double? rotationDegrees,
          BridgeMotionPath? motionPath}) =>
      LayerBox(
        layer: layer ?? this.layer,
        placement: placement ?? this.placement,
        clipId: clipId,
        sizing: sizing,
        id: id,
        map: map ?? this.map,
        bounds: bounds,
        frameBounds: frameBounds ?? this.frameBounds,
        transformEffect: transformEffect,
        draggable: draggable,
        scalable: scalable,
        rotationDegrees: rotationDegrees ?? this.rotationDegrees,
        orientDegrees: orientDegrees,
        orientSize: orientSize,
        masks: masks,
        shapeContents: shapeContents,
        isShape: isShape,
        pickedItem: pickedItem,
        artOrigin: artOrigin,
        anchorShift: anchorShift,
        puppet: puppet,
        motionPath: motionPath ?? this.motionPath,
        marker: marker,
        transform: transform,
        aim: aim,
        cube: cube,
        cubeFrame: cubeFrame,
        cubeOwners: cubeOwners,
        litOwners: litOwners,
        shown: shown,
      );

  /// The same box with the layer scaled to [sxPercent] / [syPercent] — the
  /// shape a scale in flight has, before it is committed. Negative is
  /// allowed and means what it says: the layer is turned over.
  LayerBox scaledTo(double sxPercent, double syPercent) =>
      copyWith(map: map.scaledTo(sxPercent * orientSize, syPercent * orientSize));

  /// The same box with the pivot moved and Position compensating — the shape a
  /// pan-behind in flight has. The box does not move; the anchor mark
  /// on it does, which is the whole of what panning behind looks like.
  LayerBox pivotedAt(Offset anchor, Offset position, {double? z}) => copyWith(
      map: map.pivotedAt(anchor.dx, anchor.dy, position: position, z: z));

  LayerBox turnedTo(double degrees) =>
      copyWith(
          map: map.turnedTo(degrees + orientDegrees), rotationDegrees: degrees);

  /// The box's four corners in screen space, clockwise from the layer's own
  /// top-left. A rotated layer therefore gives a rotated quad, not an
  /// axis-aligned rectangle — the box turns with the layer. Seen through a
  /// camera it is the four corners in perspective, and a marker's are a small
  /// diamond round its place.
  List<Offset> get corners {
    if (cube != null) return _hull;
    if (marker) {
      final at = anchorScreen;
      return [
        at + const Offset(0, -gizmoMarkerReach),
        at + const Offset(gizmoMarkerReach, 0),
        at + const Offset(0, gizmoMarkerReach),
        at + const Offset(-gizmoMarkerReach, 0),
      ];
    }
    final r = frameRect;
    return [
      map.toScreen(r.left, r.top),
      map.toScreen(r.right, r.top),
      map.toScreen(r.right, r.bottom),
      map.toScreen(r.left, r.bottom),
    ];
  }

  /// Whether every corner is in front of the eye, which a 2D layer always is.
  /// A box reaching behind it has no sensible place for its handles.
  bool get wholeInFront => cube != null
      ? _hull.isNotEmpty
      : marker
          ? map.inFront(map.ax, map.ay)
          : !frameRect.isEmpty &&
              map.inFront(frameRect.left, frameRect.top) &&
              map.inFront(frameRect.right, frameRect.top) &&
              map.inFront(frameRect.right, frameRect.bottom) &&
              map.inFront(frameRect.left, frameRect.bottom);

  /// The outline drawn round the layer: [corners], less any part behind the
  /// eye, which a camera cannot see and has no screen point for.
  List<Offset> get outline {
    if (cube != null || marker) return wholeInFront ? corners : const [];
    final r = frameRect;
    if (r.isEmpty) return const [];
    if (!map.projected) return corners;
    final quad = [
      (r.left, r.top),
      (r.right, r.top),
      (r.right, r.bottom),
      (r.left, r.bottom),
    ];
    // Cut on the layer itself, a hair in front of the eye.
    final kept = <(double, double)>[];
    for (var i = 0; i < quad.length; i++) {
      final a = quad[i];
      final b = quad[(i + 1) % quad.length];
      final da = map.depthOf(a.$1, a.$2) - viewerNear;
      final db = map.depthOf(b.$1, b.$2) - viewerNear;
      if (da >= 0) kept.add(a);
      if ((da >= 0) != (db >= 0)) {
        final t = da / (da - db);
        kept.add((a.$1 + (b.$1 - a.$1) * t, a.$2 + (b.$2 - a.$2) * t));
      }
    }
    return [for (final p in kept) map.toScreen(p.$1, p.$2)];
  }

  /// The model box's outline on screen, the hull round its eight corners, or
  /// empty when any of them is behind the eye.
  List<Offset> get _hull {
    final c = cube!;
    final points = <Offset>[];
    for (var i = 0; i + 2 < c.length; i += 3) {
      final p = map.inParent(c[i], c[i + 1], c[i + 2]);
      if (!map.parentInFront(p.$1, p.$2, p.$3)) return const [];
      points.add(map.parentToScreen(p.$1, p.$2, p.$3));
    }
    return convexHull(points);
  }

  /// A model box's twelve edges on screen, each joining two corners one bit
  /// of x, y or z apart, less any with a corner behind the eye, and whether
  /// it meets its box's corner farthest from the eye. Null on other layers.
  List<(Offset, Offset, bool, int)>? get edges {
    final c = cube;
    if (c == null) return null;
    final placed = [
      for (var i = 0; i + 2 < c.length; i += 3)
        map.inParent(c[i], c[i + 1], c[i + 2]),
    ];
    final depths = [for (final p in placed) map.parentDepthOf(p.$1, p.$2, p.$3)];
    final far = <int>[];
    for (var i = 0; i < depths.length; i++) {
      if (i >> 3 == far.length) {
        far.add(i);
      } else if (depths[i] > depths[far[i >> 3]]) {
        far[i >> 3] = i;
      }
    }
    final at = <Offset?>[
      for (var i = 0; i < placed.length; i++)
        depths[i] > viewerNear
            ? map.parentToScreen(placed[i].$1, placed[i].$2, placed[i].$3)
            : null,
    ];
    return [
      for (var i = 0; i < at.length; i++)
        for (final b in const [1, 2, 4])
          if (i & b == 0 && i | b < at.length)
            if ((at[i], at[i | b]) case (final p?, final q?))
              (p, q, i == far[i >> 3] || (i | b) == far[i >> 3], i >> 3),
    ];
  }

  Offset get anchorScreen => map.parentToScreen(map.px, map.py);

  /// Whether [point] (screen space) is inside the layer's own rectangle.
  ///
  /// Answered in *layer* space rather than by a polygon test on screen, which
  /// is both simpler and exact under rotation, scale and pan: the inverse map
  /// already undoes all three. Seen through a camera the layer has to be in
  /// front of the eye there too. A marker is hit near its place.
  bool contains(Offset point) {
    // A model by its box's outline. A click asks after the model itself
    // ([modelDepthAt]).
    if (cube != null) {
      return wholeInFront && (Path()..addPolygon(_hull, true)).contains(point);
    }
    if (marker) {
      return wholeInFront &&
          (anchorScreen - point).distance <= gizmoAnchorSlop / 2;
    }
    if (map.depthAt(point) == null) return false;
    final p = map.layerOf(point);
    final r = frameRect;
    return !r.isEmpty && p.dx >= r.left && p.dy >= r.top &&
        p.dx <= r.right && p.dy <= r.bottom;
  }

  bool insideRect(Rect rect) => wholeInFront && corners.every(rect.contains);

  bool touchesRect(Rect rect) {
    final shape = outline;
    if (shape.isEmpty) {
      return edges?.any((edge) => _segmentMeets(edge.$1, edge.$2, rect)) ??
          false;
    }
    for (var i = 0; i < shape.length; i++) {
      if (_segmentMeets(shape[i], shape[(i + 1) % shape.length], rect)) {
        return true;
      }
    }
    return (Path()..addPolygon(shape, true)).contains(rect.center);
  }

  Offset handleAt(GizmoHandle handle) {
    if (handle == GizmoHandle.anchor) return anchorScreen;
    final (ux, uy) = handle.unit;
    final local = framePoint(ux, uy);
    final point = map.toScreen(local.dx, local.dy);
    if (handle != GizmoHandle.rotate) return point;
    // The knob stands off the top edge along the box's own "up", so it turns
    // with the layer exactly as After Effects' does.
    final up = _up;
    return point + up * gizmoRotateReach;
  }

  /// Which axes dragging [handle] scales. An edge scales only its own. An
  /// axis where the handle sits on the anchor scales nothing either: the
  /// factor is the pointer's offset over the handle's, and over a fraction
  /// of a pixel a hair of travel threw the layer across the comp.
  (bool, bool) scalesAlong(GizmoHandle handle) {
    final (ux, uy) = handle.unit;
    bool clear(double x, double y) =>
        (map.toScreen(x, y) - anchorScreen).distance >= gizmoHandleSize / 2;
    final local = framePoint(ux, uy);
    return (
      ux != 0.5 && clear(local.dx, map.ay),
      uy != 0.5 && clear(map.ax, local.dy),
    );
  }

  /// The box's own upward direction on screen, as a unit vector: the top edge's
  /// midpoint minus the bottom edge's, normalised. Falls back to straight up
  /// for a degenerate (zero-height) box.
  Offset get _up {
    final r = frameRect;
    final top = map.toScreen(r.center.dx, r.top);
    final bottom = map.toScreen(r.center.dx, r.bottom);
    final d = top - bottom;
    final len = d.distance;
    return len < 1e-6 ? const Offset(0, -1) : d / len;
  }

  /// Whether [handle] has room on this box as it's drawn. On a small box the
  /// handles along an edge go first, so they don't pile onto its corners. On a
  /// sliver its two ends stand in for the corners, and on a tiny box one corner
  /// stands for them all. What isn't drawn takes no press either.
  bool showsHandle(GizmoHandle handle) {
    if (handle == GizmoHandle.anchor) return true;
    final across = (corners[1] - corners[0]).distance;
    final down = (corners[3] - corners[0]).distance;
    const room = gizmoHandleSize * 4;
    const tiny = gizmoHandleSize * 2;
    final narrow = across < tiny, flat = down < tiny;
    if (narrow && flat) return handle == GizmoHandle.bottomRight;
    return switch (handle) {
      GizmoHandle.top || GizmoHandle.bottom =>
        narrow || (!flat && across >= room),
      GizmoHandle.left || GizmoHandle.right =>
        flat || (!narrow && down >= room),
      GizmoHandle.rotate => !narrow,
      _ => !narrow && !flat,
    };
  }

  /// The handle under [point], or null when none is. Nearest wins, so two
  /// handles whose slop overlaps on a small box do not fight.
  GizmoHandle? handleHit(Offset point) {
    if (marker || !wholeInFront) return null;
    GizmoHandle? best;
    var bestDistance = gizmoHandleSlop / 2;
    // The anchor first in the list only matters for ties; nearest still wins.
    for (final handle in [
      GizmoHandle.anchor,
      ...GizmoHandle.scaling,
      GizmoHandle.rotate,
    ]) {
      if (!showsHandle(handle)) continue;
      final slop = handle == GizmoHandle.anchor
          ? gizmoAnchorSlop / 2
          : gizmoHandleSlop / 2;
      final d = (handleAt(handle) - point).distance;
      if (d > slop || d > bestDistance) continue;
      // A handle on the anchor scales nothing, so the press is the anchor's.
      if (GizmoHandle.scaling.contains(handle) &&
          scalesAlong(handle) == (false, false)) {
        continue;
      }
      bestDistance = d;
      best = handle;
    }
    return best;
  }
}

List<Offset> convexHull(List<Offset> points) {
  final sorted = [...points]..sort((a, b) =>
      a.dx != b.dx ? a.dx.compareTo(b.dx) : a.dy.compareTo(b.dy));
  if (sorted.length < 3) return sorted;
  double turn(Offset o, Offset a, Offset b) =>
      (a.dx - o.dx) * (b.dy - o.dy) - (a.dy - o.dy) * (b.dx - o.dx);
  final hull = <Offset>[];
  for (final side in [sorted, sorted.reversed]) {
    final start = hull.length;
    for (final p in side) {
      while (hull.length >= start + 2 &&
          turn(hull[hull.length - 2], hull.last, p) <= 0) {
        hull.removeLast();
      }
      hull.add(p);
    }
    hull.removeLast();
  }
  return hull;
}

/// The box a drawing tool works on: the first of [boxes] — which are top first
/// — whose layer is in [selectedIds].
///
/// Every tool that draws onto a layer rather than at the composition needs the
/// same answer, and "the primary selection" has to mean the same thing in all
/// of them: the topmost selected layer, not whichever the selection set happens
/// to iterate first.
LayerBox? primarySelectedBox(List<LayerBox> boxes, Set<UuidValue> selectedIds) {
  if (selectedIds.isEmpty) return null;
  for (final box in boxes) {
    if (box.isClip || selectedIds.contains(box.id)) return box;
  }
  return null;
}

String? whyNotDrawnOn(LumitUiState ui) {
  for (final BridgeLayerEntry(:layer, :info) in ui.model.layers) {
    if (!ui.selectedLayerIds.contains(layer.internallayerId) ||
        info.kind == BridgeLayerKind.camera ||
        info.kind == BridgeLayerKind.audio ||
        info.kind == BridgeLayerKind.bus) {
      continue;
    }
    if (info.switches.locked) return l10n.layerIsLocked;
    if (!info.switches.visible) return l10n.layerIsHidden;
  }
  return null;
}

/// One vertex of one mask, named so a selection can hold it: which layer, which
/// mask, and which point along it.
///
/// A plain string rather than a record, because it is a *set* key: two points
/// are the same point when their names match, and a string says that without a
/// hashCode to write.
String maskPointKey(UuidValue layerId, UuidValue maskId, int index) =>
    '$layerId#$maskId#$index';

/// The same for a shape item's vertex.
///
/// Prefixed, because a mask and a shape item are told apart by nothing else: a
/// layer could hold both, their ids are both UUIDs, and the two are written
/// back to the document by different calls. The prefix is what carries that
/// difference through a `Set<String>` of selected points.
String shapePointKey(UuidValue layerId, UuidValue itemId, int index) =>
    'shape#$layerId#$itemId#$index';

typedef PathPoint = ({
  String key,
  Offset at,
  UuidValue pathId,
  int index,
  bool shape,
});

/// Every vertex of [box] that can be aimed at — its masks' and, for a shape
/// layer, its own art's.
///
/// With [only], the layer and path whose Path row is picked, that layer offers
/// that path's points alone, so a layer of many paths shows just the one being
/// edited.
List<PathPoint> pathPointsOf(LayerBox box,
    {(UuidValue, UuidValue)? only, bool allArt = false}) {
  final out = <PathPoint>[];
  bool shown(UuidValue path) => showsPath(box, path, only);
  for (final mask in box.masks) {
    if (!shown(mask.id)) continue;
    for (var i = 0; i < mask.vertices.length; i++) {
      final v = mask.vertices[i];
      // Behind the eye a point is not drawn, so it can't be aimed at.
      if (!box.map.inFront(v.x, v.y)) continue;
      out.add((
        key: box.pointKey(mask.id, i),
        at: box.map.toScreen(v.x, v.y),
        pathId: mask.id,
        index: i,
        shape: false,
      ));
    }
  }
  final art =
      allArt ? box.shapeContents.visibleDrawnPaths : box.offeredItems;
  for (final item in art) {
    if (!shown(item.id)) continue;
    for (var i = 0; i < item.vertices.length; i++) {
      final v = item.vertices[i];
      if (!box.map.inFront(v.x - box.artOrigin.dx, v.y - box.artOrigin.dy)) {
        continue;
      }
      out.add((
        key: box.pointKey(item.id, i, shape: true),
        at: box.shapePoint(v.x, v.y),
        pathId: item.id,
        index: i,
        shape: true,
      ));
    }
  }
  return out;
}

/// The editable point under [point] across [boxes], or null when none is near
/// enough. Nearest wins, so two points close together do not fight.
({LayerBox box, String key, UuidValue pathId, int index, bool shape})?
    pathPointAt(
  List<LayerBox> boxes,
  Offset point, {
  double slop = gizmoAnchorSlop / 2,
  (UuidValue, UuidValue)? only,
  bool allArt = false,
}) {
  ({LayerBox box, String key, UuidValue pathId, int index, bool shape})? best;
  var bestDistance = slop;
  for (final box in boxes) {
    for (final p in pathPointsOf(box, only: only, allArt: allArt)) {
      final d = (p.at - point).distance;
      if (d <= bestDistance) {
        bestDistance = d;
        best = (
          box: box,
          key: p.key,
          pathId: p.pathId,
          index: p.index,
          shape: p.shape,
        );
      }
    }
  }
  return best;
}

Set<String> pathPointsInRect(List<LayerBox> boxes, Rect rect,
        {(UuidValue, UuidValue)? only}) =>
    {
      for (final box in boxes)
        for (final p in pathPointsOf(box, only: only))
          if (rect.contains(p.at)) p.key,
    };

({UuidValue layer, List<PathPoint> points})? fullestPathInRect(
    List<LayerBox> boxes, Rect rect) {
  ({UuidValue layer, List<PathPoint> points})? best;
  for (final box in boxes) {
    final byPath = <UuidValue, List<PathPoint>>{};
    for (final p in pathPointsOf(box, allArt: true)) {
      if (rect.contains(p.at)) (byPath[p.pathId] ??= []).add(p);
    }
    for (final points in byPath.values) {
      if (points.length > (best?.points.length ?? 0)) {
        best = (layer: box.id, points: points);
      }
    }
  }
  return best;
}

/// The mask or shape item whose **Path** row is picked, if one is — the shape
/// the author is editing, so it is the one whose points are offered even when
/// the layer itself was never clicked, and its layer's box steps aside.
(UuidValue, UuidValue)? pathBeingEdited(Iterable<String> selectedProperties, {Iterable<LayerBox> boxes = const []}) {
  for (final path in selectedProperties) {
    final parts = path.split('/');
    // <layer>/masks/<mask>/path or <layer>/contents/<item>/path
    if ((parts.length == 4 &&
            parts[1] == 'masks' &&
            parts[3] == MaskValue.path.name) ||
        (parts.length == 4 &&
            parts[1] == 'contents' &&
            parts[3] == ShapeValue.path.name)) {
      try {
        final owner = parts[0].startsWith('c:')
            ? boxes.where((b) => b.propertyRoot == parts[0]).firstOrNull?.id
            : UuidValue.fromString(parts[0]);
        if (owner == null) continue;
        return (
          owner,
          UuidValue.fromString(parts[2])
        );
      } catch (_) {
        return null;
      }
    }
  }
  return null;
}

/// Whether [box]'s path [path] is drawn and offered: always, unless [only]
/// names another path of the same layer.
bool showsPath(LayerBox box, UuidValue path, (UuidValue, UuidValue)? only) =>
    only == null || only.$1 != box.id || only.$2 == path;

typedef PathOnBox = ({
  UuidValue id,
  List<BridgeVertex> vertices,
  bool closed,
  bool shape,
  String Function(int index) keyOf,
  Offset Function(double x, double y) screen,
});

/// Every path of [box], masks first then the art, as [pathPointsOf] walks them.
List<PathOnBox> pathsOf(LayerBox box, {(UuidValue, UuidValue)? only}) => [
      for (final mask in box.masks)
        if (showsPath(box, mask.id, only))
          (
            id: mask.id,
            vertices: mask.vertices,
            closed: mask.closed,
            shape: false,
            keyOf: (int i) => box.pointKey(mask.id, i),
            screen: box.map.toScreen,
          ),
      for (final item in box.offeredItems)
        if (showsPath(box, item.id, only))
          (
            id: item.id,
            vertices: item.vertices,
            closed: item.closed,
            shape: true,
            keyOf: (int i) => box.pointKey(item.id, i, shape: true),
            screen: box.shapePoint,
          ),
    ];

enum HandleSide { arriving, leaving }

typedef PathHandle = ({
  LayerBox box,
  String key,
  int index,
  HandleSide side,
});

/// A vertex's handle on [side], in its own path's coordinates.
Offset handleOf(BridgeVertex v, HandleSide side) => side == HandleSide.arriving
    ? Offset(v.tanInX, v.tanInY)
    : Offset(v.tanOutX, v.tanOutY);

/// The handle of a **selected** point under [point], or null. Only selected
/// points show their handles, so only theirs can be grabbed. A handle folded
/// into its point has no end of its own and is left to the point.
PathHandle? pathHandleAt(
  List<LayerBox> boxes,
  Offset point,
  Set<String> selected, {
  double slop = gizmoAnchorSlop / 2,
  (UuidValue, UuidValue)? only,
}) {
  PathHandle? best;
  var bestDistance = slop;
  for (final box in boxes) {
    for (final path in pathsOf(box, only: only)) {
      for (var i = 0; i < path.vertices.length; i++) {
        final key = path.keyOf(i);
        if (!selected.contains(key)) continue;
        final v = path.vertices[i];
        for (final side in HandleSide.values) {
          final h = handleOf(v, side);
          if (h.distance < 1e-9) continue;
          final d = (path.screen(v.x + h.dx, v.y + h.dy) - point).distance;
          if (d <= bestDistance) {
            bestDistance = d;
            best = (box: box, key: key, index: i, side: side);
          }
        }
      }
    }
  }
  return best;
}

/// Whether [v] is a smooth point: two handles in one line, pointing apart.
/// Dragging one of a smooth point's handles turns the other with it.
bool isSmoothVertex(BridgeVertex v) {
  final a = handleOf(v, HandleSide.arriving);
  final b = handleOf(v, HandleSide.leaving);
  if (a.distance < 1e-9 || b.distance < 1e-9) return false;
  final cos = (a.dx * b.dx + a.dy * b.dy) / (a.distance * b.distance);
  return cos < -0.995;
}

BridgeVertex _vertexWith(BridgeVertex v, {Offset? arriving, Offset? leaving}) =>
    BridgeVertex(
      x: v.x,
      y: v.y,
      tanInX: arriving?.dx ?? v.tanInX,
      tanInY: arriving?.dy ?? v.tanInY,
      tanOutX: leaving?.dx ?? v.tanOutX,
      tanOutY: leaving?.dy ?? v.tanOutY,
    );

enum HandleLink {
  /// Left where it is: the point becomes, or stays, a corner.
  broken,

  /// Turned to stay in line, at its own length: a smooth point stays smooth.
  turned,

  /// The mirror of the dragged one, length and all: handles pulled out of a
  /// point.
  mirrored,
}

List<BridgeVertex> verticesWithHandle(
  List<BridgeVertex> vertices,
  int index,
  HandleSide side,
  Offset handle,
  HandleLink link,
) {
  final v = vertices[index];
  final otherSide =
      side == HandleSide.arriving ? HandleSide.leaving : HandleSide.arriving;
  final other = handleOf(v, otherSide);
  final Offset? turned = switch (link) {
    HandleLink.broken => null,
    HandleLink.mirrored => -handle,
    HandleLink.turned => handle.distance < 1e-9
        ? null
        : -handle / handle.distance * other.distance,
  };
  final (arriving, leaving) =
      side == HandleSide.arriving ? (handle, turned) : (turned, handle);
  return [
    for (var i = 0; i < vertices.length; i++)
      if (i == index)
        _vertexWith(v, arriving: arriving, leaving: leaving)
      else
        vertices[i],
  ];
}

/// [vertices] with point [index] turned from smooth to a corner, or from a
/// corner to smooth: a point with any handle loses both, and a point with
/// none grows a pair along the line between its neighbours, each a third of
/// the way to its own neighbour, as After Effects' Convert Vertex does.
List<BridgeVertex> verticesConverted(
  List<BridgeVertex> vertices,
  int index,
  bool closed,
) {
  final v = vertices[index];
  final n = vertices.length;
  final hasHandles = handleOf(v, HandleSide.arriving).distance > 1e-9 ||
      handleOf(v, HandleSide.leaving).distance > 1e-9;
  BridgeVertex converted;
  if (hasHandles) {
    converted = _vertexWith(v, arriving: Offset.zero, leaving: Offset.zero);
  } else {
    final here = Offset(v.x, v.y);
    final prev = index > 0 || closed ? vertices[(index - 1 + n) % n] : null;
    final next = index < n - 1 || closed ? vertices[(index + 1) % n] : null;
    final p = prev == null ? here : Offset(prev.x, prev.y);
    final q = next == null ? here : Offset(next.x, next.y);
    final run = q - p;
    if (run.distance < 1e-9) return vertices;
    final dir = run / run.distance;
    converted = _vertexWith(
      v,
      arriving: -dir * ((here - p).distance / 3),
      leaving: dir * ((q - here).distance / 3),
    );
  }
  return [
    for (var i = 0; i < n; i++) i == index ? converted : vertices[i],
  ];
}

/// [vertices] without point [index], or null when it is the path's last.
List<BridgeVertex>? verticesWithoutPoint(
  List<BridgeVertex> vertices,
  int index,
) {
  if (vertices.length <= 1) return null;
  return [
    for (var i = 0; i < vertices.length; i++)
      if (i != index) vertices[i],
  ];
}

/// [vertices] with a point added at [t] along the edge leaving point
/// [segment]. The edge is split where it lies, handles and all, so the path's
/// shape does not change.
List<BridgeVertex> verticesWithPointAdded(
  List<BridgeVertex> vertices,
  int segment,
  double t,
) {
  final n = vertices.length;
  final a = vertices[segment];
  final b = vertices[(segment + 1) % n];
  final p0 = Offset(a.x, a.y);
  final p1 = p0 + handleOf(a, HandleSide.leaving);
  final p3 = Offset(b.x, b.y);
  final p2 = p3 + handleOf(b, HandleSide.arriving);
  // De Casteljau: the two halves of the cubic, and the point between them.
  Offset lerp(Offset u, Offset w) => u + (w - u) * t;
  final q0 = lerp(p0, p1), q1 = lerp(p1, p2), q2 = lerp(p2, p3);
  final r0 = lerp(q0, q1), r1 = lerp(q1, q2);
  final s = lerp(r0, r1);
  final added = BridgeVertex(
    x: s.dx,
    y: s.dy,
    tanInX: r0.dx - s.dx,
    tanInY: r0.dy - s.dy,
    tanOutX: r1.dx - s.dx,
    tanOutY: r1.dy - s.dy,
  );
  final out = <BridgeVertex>[];
  for (var i = 0; i < n; i++) {
    if (i == segment) {
      out.add(_vertexWith(a, leaving: q0 - p0));
      out.add(added);
    } else if (i == (segment + 1) % n) {
      out.add(_vertexWith(b, arriving: q2 - p3));
    } else {
      out.add(vertices[i]);
    }
  }
  return out;
}

/// The edge of a path under [point], and how far along it, or null when no
/// edge is near enough. Each edge is walked on the layer and put on screen a
/// step at a time, so a layer seen through a camera is aimed at as drawn.
({LayerBox box, PathOnBox path, int segment, double t})? pathEdgeAt(
  List<LayerBox> boxes,
  Offset point, {
  double slop = gizmoAnchorSlop / 2,
  (UuidValue, UuidValue)? only,
}) {
  ({LayerBox box, PathOnBox path, int segment, double t})? best;
  var bestDistance = slop;
  for (final box in boxes) {
    for (final path in pathsOf(box, only: only)) {
      final v = path.vertices;
      final edges = path.closed ? v.length : v.length - 1;
      for (var s = 0; s < edges; s++) {
        final a = v[s], b = v[(s + 1) % v.length];
        final p0 = Offset(a.x, a.y);
        final p1 = p0 + handleOf(a, HandleSide.leaving);
        final p3 = Offset(b.x, b.y);
        final p2 = p3 + handleOf(b, HandleSide.arriving);
        const steps = 48;
        for (var k = 1; k < steps; k++) {
          final t = k / steps;
          final u = 1 - t;
          final p = p0 * (u * u * u) +
              p1 * (3 * u * u * t) +
              p2 * (3 * u * t * t) +
              p3 * (t * t * t);
          final d = (path.screen(p.dx, p.dy) - point).distance;
          if (d <= bestDistance) {
            bestDistance = d;
            best = (box: box, path: path, segment: s, t: t);
          }
        }
      }
    }
  }
  return best;
}

/// A drag's screen delta in [box]'s own coordinates.
///
/// Two points on the picture, subtracted, so the layer's scale and rotation are
/// undone exactly — which is what lets a selection spanning two layers with
/// different transforms still move together on screen. Seen through a camera
/// a step depends on where it is taken, so it is taken from [from], the
/// press, which keeps the grabbed point under the pointer.
Offset pointDeltaIn(LayerBox box, Offset screenDelta, {Offset? from}) {
  final base = box.map.projected ? from ?? box.anchorScreen : Offset.zero;
  return box.map.layerOf(base + screenDelta) - box.map.layerOf(base);
}

Vec3 _flat(Offset step) => (step.dx, step.dy, 0);

/// An arrow key's nudge, as the change it makes to Position. A 2D layer
/// moves [by] on screen. A 3D layer takes a whole step of [by]'s length on
/// the Position axis that runs most nearly the arrow's way on screen, with
/// that axis's sign, however near or far the layer is: z where z runs that
/// way, as Up does in a Top view. Null when no axis runs anywhere near it.
Vec3? nudgeStep(LayerBox box, Offset by) {
  if (!box.map.projected) return _flat(box.map.positionStep(by));
  final m = box.map;
  if (!m.inFront(m.ax, m.ay)) return null;
  final z = m.depth!.z;
  final at = m.parentToScreen(m.px, m.py);
  final arrow = by / by.distance;
  Vec3? best;
  var nearest = 0.5;
  for (final (axis, run) in [
    ((1.0, 0.0, 0.0), m.parentToScreen(m.px + 1, m.py) - at),
    ((0.0, 1.0, 0.0), m.parentToScreen(m.px, m.py + 1) - at),
    ((0.0, 0.0, 1.0), m.parentToScreen(m.px, m.py, z + 1) - at),
  ]) {
    if (run.distance < 1e-9) continue;
    final along = (run.dx * arrow.dx + run.dy * arrow.dy) / run.distance;
    if (along.abs() > nearest) {
      nearest = along.abs();
      final k = along.sign * by.distance;
      best = (axis.$1 * k, axis.$2 * k, axis.$3 * k);
    }
  }
  return best;
}

/// A Position-space point on screen. A motion path is in the parent's pixels
/// (the comp's, with no parent) rather than layer pixels, because Position is
/// where the layer's anchor lands there, so it goes through none of the
/// layer's own scale or rotation. [z] is a 3D layer's depth there.
Offset compToScreen(LayerBox box, double x, double y, [double? z]) =>
    box.map.parentToScreen(x, y, z);

/// [box]'s motion path in its parent's space, one point per comp frame, with
/// a 3D layer's depth; empty when the layer has none.
List<(double, double, double?)> _motionPathSamples(LayerBox box) {
  final path = box.motionPath;
  if (path == null) return const [];
  final depths = path.depths;
  return [
    for (var i = 0; i + 1 < path.samples.length; i += 2)
      (
        path.samples[i],
        path.samples[i + 1],
        i ~/ 2 < depths.length ? depths[i ~/ 2] : null,
      ),
  ];
}

List<Offset> motionPathScreen(LayerBox box) => [
      for (final (x, y, z) in _motionPathSamples(box))
        if (box.map.parentInFront(x, y, z)) compToScreen(box, x, y, z),
    ];

/// [box]'s motion path as lines on screen, cut where it passes behind the
/// eye: a path flying past the camera is drawn up to the eye and on again
/// after it.
List<List<Offset>> motionPathRuns(LayerBox box) {
  final samples = _motionPathSamples(box);
  final runs = <List<Offset>>[];
  var run = <Offset>[];
  for (var i = 0; i < samples.length; i++) {
    final (x, y, z) = samples[i];
    final da = box.map.parentDepthOf(x, y, z) - viewerNear;
    if (da >= 0) run.add(compToScreen(box, x, y, z));
    if (i + 1 == samples.length) break;
    final (nx, ny, nz) = samples[i + 1];
    final db = box.map.parentDepthOf(nx, ny, nz) - viewerNear;
    if ((da >= 0) == (db >= 0)) continue;
    final t = da / (da - db);
    final az = z ?? 0;
    run.add(compToScreen(box, x + (nx - x) * t, y + (ny - y) * t,
        z == null ? null : az + ((nz ?? az) - az) * t));
    if (da >= 0) {
      runs.add(run);
      run = <Offset>[];
    }
  }
  if (run.isNotEmpty) runs.add(run);
  return runs;
}

Offset motionKeyScreen(LayerBox box, BridgeMotionKey key) =>
    compToScreen(box, key.x, key.y, box.map.projected ? key.z : null);

bool _keyInFront(LayerBox box, BridgeMotionKey key) =>
    box.map.parentInFront(key.x, key.y, box.map.projected ? key.z : null);

typedef MotionGrip = ({LayerBox box, int index, HandleSide? side});

const double motionKeyBox = 4;
const double motionToolReach = 6;
const double motionHandleStub = 20;

Offset? motionHandleScreen(LayerBox box, int index, HandleSide side) {
  final keys = box.motionPath?.keys;
  if (keys == null) return null;
  final key = keys[index];
  final h = motionHandleOf(key, side);
  final z = box.map.projected ? key.z : null;
  if (h == null ||
      !_keyInFront(box, key) ||
      !box.map.parentInFront(h[0], h[1], z)) {
    return null;
  }
  final at = motionKeyScreen(box, key);
  final end = compToScreen(box, h[0], h[1], z);
  final arm = end - at;
  if (arm.distance >= motionHandleStub) return end;
  final drawn = arm.distance < motionKeyBox ? null : end;
  final j = side == HandleSide.arriving ? index - 1 : index + 1;
  if (j < 0 || j >= keys.length || !_keyInFront(box, keys[j])) return drawn;
  final chord = motionKeyScreen(box, keys[j]) - at;
  if (chord.distance < motionHandleStub * 2.5) return drawn;
  final way = arm.distance > .5 ? arm : chord;
  return at + way / way.distance * motionHandleStub;
}

MotionGrip? motionGripAt(
  List<LayerBox> boxes,
  Offset point, {
  double slop = gizmoAnchorSlop / 2,
}) {
  MotionGrip? key;
  MotionGrip? handle;
  var keyAway = slop;
  var handleAway = slop;
  for (final box in boxes) {
    final keys = box.motionPath?.keys;
    if (keys == null) continue;
    for (var i = 0; i < keys.length; i++) {
      if (!_keyInFront(box, keys[i])) continue;
      final at = motionKeyScreen(box, keys[i]);
      final d = (at - point).distance;
      if (d <= keyAway) {
        keyAway = d;
        key = (box: box, index: i, side: null);
      }
      for (final side in HandleSide.values) {
        final end = motionHandleScreen(box, i, side);
        if (end == null) continue;
        final d = (end - point).distance;
        if (d <= handleAway) {
          handleAway = d;
          handle = (box: box, index: i, side: side);
        }
      }
    }
  }
  if (key != null && (keyAway <= motionKeyBox || keyAway <= handleAway)) {
    return key;
  }
  return handle ?? key;
}

F64Array2? motionHandleOf(BridgeMotionKey key, HandleSide side) =>
    side == HandleSide.arriving ? key.handleIn : key.handleOut;

/// The ease on one side of key [i] whose handle reaches [reach] (that axis'
/// units) from the key: the bezier speed that puts it there, at the side's
/// own influence, or a third for a side that had none.
BridgeSideInterp _sideReaching(List<BridgeKeyframe> keys, int i, double reach,
    {required bool out}) {
  final side = out ? keys[i].interpOut : keys[i].interpIn;
  final j = out ? i + 1 : i - 1;
  if (j < 0 || j >= keys.length) return side;
  final dt =
      (rationalSeconds(keys[j].time) - rationalSeconds(keys[i].time)).abs();
  if (dt <= 0) return side;
  final influence = switch (side) {
    BridgeSideInterp_Bezier(:final field0) =>
      field0.influence.clamp(minTangentReach, maxInfluence),
    BridgeSideInterp_Auto(:final field0) =>
      field0.influence.clamp(minTangentReach, maxInfluence),
    _ => 1 / 3,
  };
  return BridgeSideInterp.bezier(BridgeBezierSide(
      speed: (out ? reach : -reach) / (influence * dt), influence: influence));
}

/// [tf] with [key]'s tangent handle on [side] moved to [to] (comp pixels),
/// the other one doing what [link] says, as on a path point. A handle is the
/// two axes' eases seen together, so each axis' side takes the speed that
/// reaches there. An automatic or straight side becomes an eased one.
BridgeTransform transformWithMotionHandle(
  BridgeTransform tf,
  BridgeMotionKey key,
  HandleSide side,
  Offset to,
  HandleLink link,
) {
  final at = Offset(key.x, key.y);
  Offset? reach(HandleSide s) => switch (motionHandleOf(key, s)) {
        null => null,
        final h => Offset(h[0], h[1]) - at,
      };
  final (into, out) = (reach(HandleSide.arriving), reach(HandleSide.leaving));
  final v = verticesWithHandle([
    BridgeVertex(
      x: key.x,
      y: key.y,
      tanInX: into?.dx ?? 0,
      tanInY: into?.dy ?? 0,
      tanOutX: out?.dx ?? 0,
      tanOutY: out?.dy ?? 0,
    ),
  ], 0, side, to - at, link)
      .single;
  // The side in hand, and the other one only when it turns with it.
  final writesIn = into != null &&
      (side == HandleSide.arriving || link != HandleLink.broken);
  final writesOut = out != null &&
      (side == HandleSide.leaving || link != HandleLink.broken);

  BridgeScalar eased(BridgeScalar scalar, int? index, double inR, double outR) {
    if (index == null || scalar is! BridgeScalar_Keyframed) return scalar;
    final keys = scalar.field0;
    if (index >= keys.length) return scalar;
    return BridgeScalar.keyframed([
      for (var i = 0; i < keys.length; i++)
        if (i == index)
          BridgeKeyframe(
            time: keys[i].time,
            value: keys[i].value,
            interpIn: writesIn
                ? _sideReaching(keys, i, inR, out: false)
                : keys[i].interpIn,
            interpOut: writesOut
                ? _sideReaching(keys, i, outR, out: true)
                : keys[i].interpOut,
          )
        else
          keys[i],
    ]);
  }

  return withPath(
    tf,
    x: eased(tf.positionX, key.xIndex, v.tanInX, v.tanOutX),
    y: eased(tf.positionY, key.yIndex, v.tanInY, v.tanOutY),
  );
}

/// [tf] with the motion-path key [key] moved to [to] (comp pixels): the
/// keyframe each axis has at that time takes the new value, an axis keyed only
/// elsewhere gains one there, and a still axis is left. Both preview and commit
/// come through here, so the picture cannot land anywhere but where the dot did.
BridgeTransform transformWithMotionKey(
  BridgeTransform tf,
  BridgeMotionKey key,
  Offset to, {
  double? z,
  PathKeys across = const [],
}) {
  BridgeScalar moved(BridgeScalar scalar, double value) =>
      scalar is BridgeScalar_Static && z == null
          ? scalar
          : keyedAt(scalar, across, key, value);

  return withPath(
    tf,
    x: moved(tf.positionX, to.dx),
    y: moved(tf.positionY, to.dy),
    z: z == null ? null : moved(tf.positionZ, z),
  );
}

List<BridgeVertex> _verticesMoved(
  List<BridgeVertex> vertices,
  bool Function(int index) moved,
  Offset d,
) =>
    [
      for (var i = 0; i < vertices.length; i++)
        if (moved(i))
          BridgeVertex(
            x: vertices[i].x + d.dx,
            y: vertices[i].y + d.dy,
            tanInX: vertices[i].tanInX,
            tanInY: vertices[i].tanInY,
            tanOutX: vertices[i].tanOutX,
            tanOutY: vertices[i].tanOutY,
          )
        else
          vertices[i],
    ];

/// What an edit does to one path: its vertices afterwards, or null when the
/// edit does not touch that path. [keyOf] names the path's points, so an edit
/// can tell which of them are selected or in hand.
typedef VertexEdit = List<BridgeVertex>? Function(
  String Function(int index) keyOf,
  List<BridgeVertex> vertices,
  bool closed,
);

VertexEdit _pointsMoved(Set<String> points, Offset d) =>
    (keyOf, vertices, closed) {
      bool moved(int i) => points.contains(keyOf(i));
      if (!Iterable<int>.generate(vertices.length).any(moved)) return null;
      return _verticesMoved(vertices, moved, d);
    };

Offset Function(Offset) turnedOnScreen(Offset centre, double angle) {
  final (s, c) = (math.sin(angle), math.cos(angle));
  return (p) {
    final d = p - centre;
    return centre + Offset(d.dx * c - d.dy * s, d.dx * s + d.dy * c);
  };
}

/// Every point of [box]'s paths in [points] taken through [map], a change made
/// on screen, its handles taken with it.
///
/// Mapped on screen and taken back into the layer point by point, so a
/// selection across layers with different transforms moves, turns or scales as
/// one on screen, as a drag moves it.
VertexEdit pointsMapped(
        LayerBox box, Set<String> points, Offset Function(Offset) map) =>
    (keyOf, vertices, closed) {
      bool turned(int i) => points.contains(keyOf(i));
      if (!Iterable<int>.generate(vertices.length).any(turned)) return null;
      // A shape item's points sit a bounding box away from the layer's own.
      final art = keyOf(0).startsWith('shape#');
      Offset screen(double x, double y) =>
          art ? box.shapePoint(x, y) : box.map.toScreen(x, y);
      Offset back(Offset s) =>
          art ? box.map.layerOf(s) + box.artOrigin : box.map.layerOf(s);
      Offset turnedAt(double x, double y) => back(map(screen(x, y)));
      return [
        for (var i = 0; i < vertices.length; i++)
          if (turned(i))
            () {
              final v = vertices[i];
              final at = turnedAt(v.x, v.y);
              final into = turnedAt(v.x + v.tanInX, v.y + v.tanInY) - at;
              final out = turnedAt(v.x + v.tanOutX, v.y + v.tanOutY) - at;
              return BridgeVertex(
                x: at.dx,
                y: at.dy,
                tanInX: into.dx,
                tanInY: into.dy,
                tanOutX: out.dx,
                tanOutY: out.dy,
              );
            }()
          else
            vertices[i],
      ];
    };

const double pointsBoxMargin = 8;

class PointsFrame {
  const PointsFrame(this.corners, this.across, this.down);

  final List<Offset> corners;

  final Offset across, down;

  Offset at(double u, double v) =>
      corners[0] + (corners[1] - corners[0]) * u + (corners[3] - corners[0]) * v;

  Offset get centre => at(0.5, 0.5);

  bool get mirrored => across.dx * down.dy - across.dy * down.dx < 0;

  static const handleUv = [
    (0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0),
    (0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5),
  ];

  List<Offset> get outline {
    Offset unit(Offset d) =>
        d.distance < 1e-9 ? Offset.zero : d / d.distance * pointsBoxMargin;
    final a = unit(across), d = unit(down);
    return [
      corners[0] - a - d,
      corners[1] + a - d,
      corners[2] + a + d,
      corners[3] - a + d,
    ];
  }

  List<Offset> get handles {
    final o = outline;
    return [
      ...o,
      for (var i = 0; i < 4; i++) (o[i] + o[(i + 1) % 4]) / 2,
    ];
  }

  int? handleAt(Offset at, double reach) {
    int? best;
    var bestDistance = reach;
    final hs = handles;
    for (var i = 0; i < hs.length; i++) {
      final d = (hs[i] - at).distance;
      if (d <= bestDistance) (best, bestDistance) = (i, d);
    }
    return best;
  }

  bool contains(Offset at) {
    final o = outline;
    final path = Path()..addPolygon(o, true);
    return path.contains(at);
  }

  PointsFrame mapped(Offset Function(Offset) map) {
    final c = [for (final p in corners) map(p)];
    final o = map(corners[0]);
    var a = map(corners[0] + across) - o, d = map(corners[0] + down) - o;
    if (a.distance < 1e-9) a = across;
    if (d.distance < 1e-9) d = down;
    return PointsFrame(c, a, d);
  }
}

PointsFrame? pickedPointsFrame(
  List<LayerBox> boxes,
  Set<String> points,
  LayerBox owner,
  double angle, {
  (UuidValue, UuidValue)? only,
}) {
  final at = [
    for (final box in boxes)
      for (final p in pathPointsOf(box, only: only))
        if (points.contains(p.key)) p.at,
  ];
  if (at.length < 2) return null;
  final (s, c) = (math.sin(angle), math.cos(angle));
  var (x0, y0, x1, y1) = (double.infinity, double.infinity,
      double.negativeInfinity, double.negativeInfinity);
  for (final p in at) {
    final l = owner.map.layerOf(p);
    final (x, y) = (l.dx * c + l.dy * s, -l.dx * s + l.dy * c);
    x0 = math.min(x0, x);
    y0 = math.min(y0, y);
    x1 = math.max(x1, x);
    y1 = math.max(y1, y);
  }
  if (![x0, y0, x1, y1].every((v) => v.isFinite)) return null;
  Offset layer(double x, double y) => Offset(x * c - y * s, x * s + y * c);
  Offset screen(Offset l) => owner.map.toScreen(l.dx, l.dy);
  final corners = [
    for (final (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
      screen(layer(x, y)),
  ];
  final origin = layer(x0, y0);
  final across = screen(origin + Offset(c, s)) - corners[0];
  final down = screen(origin + Offset(-s, c)) - corners[0];
  if (across.distance < 1e-9 || down.distance < 1e-9) return null;
  return PointsFrame(corners, across, down);
}

Offset Function(Offset) pointsScaled(
  PointsFrame frame,
  int handle,
  Offset from,
  Offset to, {
  bool uniform = false,
  bool fromCentre = false,
}) {
  final (hu, hv) = PointsFrame.handleUv[handle];
  final pivot = fromCentre ? frame.centre : frame.at(1 - hu, 1 - hv);
  final a = frame.across, b = frame.down;
  final det = a.dx * b.dy - a.dy * b.dx;
  if (det.abs() < 1e-12) return (p) => p;
  Offset local(Offset p) {
    final d = p - pivot;
    return Offset(
        (d.dx * b.dy - d.dy * b.dx) / det, (a.dx * d.dy - a.dy * d.dx) / det);
  }

  final (f, t) = (local(from), local(to));
  double ratio(double t, double f) => f.abs() < 1e-9 ? 1 : t / f;
  var sx = hu == 0.5 ? 1.0 : ratio(t.dx, f.dx);
  var sy = hv == 0.5 ? 1.0 : ratio(t.dy, f.dy);
  if (uniform) {
    final k = hu == 0.5
        ? sy
        : hv == 0.5
            ? sx
            : (f.dx * t.dx + f.dy * t.dy) / math.max(f.dx * f.dx + f.dy * f.dy, 1e-12);
    (sx, sy) = (k, k);
  }
  return (p) {
    final l = local(p);
    return pivot + a * (l.dx * sx) + b * (l.dy * sy);
  };
}

BridgeMask? maskEdited(LayerBox box, BridgeMask mask, VertexEdit edit) {
  final vertices = edit(
      (i) => box.pointKey(mask.id, i), mask.vertices, mask.closed);
  if (vertices == null) return null;
  return maskWith(mask,
      vertices: vertices, vertexFeather: featherFollowing(mask, vertices));
}

BridgeMask maskWith(
  BridgeMask mask, {
  UuidValue? id,
  String? name,
  List<BridgeVertex>? vertices,
  List<BridgeScalar>? vertexFeather,
  bool? closed,
}) =>
    BridgeMask(
      id: id ?? mask.id,
      name: name ?? mask.name,
      vertices: vertices ?? mask.vertices,
      closed: closed ?? mask.closed,
      inverted: mask.inverted,
      opacity: mask.opacity,
      mode: mask.mode,
      feather: mask.feather,
      vertexFeather: vertexFeather ?? mask.vertexFeather,
      expansion: mask.expansion,
      colour: mask.colour,
      pathKeys: mask.pathKeys,
    );

/// [mask]'s per-point widths for the path [to]. A width belongs to its point
/// by position, so when points are added or removed each width follows its
/// point, found where it sits, and a new point takes the width before it.
List<BridgeScalar> featherFollowing(BridgeMask mask, List<BridgeVertex> to) {
  final from = mask.vertices;
  final widths = mask.vertexFeather;
  if (widths.isEmpty || to.length == from.length) return widths;
  BridgeScalar widthAt(int i) => i < widths.length ? widths[i] : mask.feather;
  final out = <BridgeScalar>[];
  var j = 0;
  for (final v in to) {
    var k = j;
    while (k < from.length && (from[k].x != v.x || from[k].y != v.y)) {
      k++;
    }
    if (k < from.length) {
      out.add(widthAt(k));
      j = k + 1;
    } else {
      out.add(out.isEmpty ? widthAt(0) : out.last);
    }
  }
  return out;
}

double? stillFeatherAt(BridgeMask mask, int index) {
  final s = index < mask.vertexFeather.length
      ? mask.vertexFeather[index]
      : mask.feather;
  return s is BridgeScalar_Static ? s.field0 : null;
}

/// [mask] with point [index]'s soft edge set to [width]. A mask with one width
/// all the way round gets a width per point first, each the one it had.
BridgeMask maskWithFeatherAt(BridgeMask mask, int index, double width) {
  final n = mask.vertices.length;
  return maskWith(mask, vertexFeather: [
    for (var i = 0; i < n; i++)
      if (i == index)
        BridgeScalar.static_(width)
      else if (i < mask.vertexFeather.length)
        mask.vertexFeather[i]
      else
        mask.feather,
  ]);
}

/// Which way is square to [mask]'s path at point [index], in its layer: the
/// way a soft edge is measured.
Offset featherNormalAt(BridgeMask mask, int index) {
  final v = mask.vertices;
  final n = v.length;
  final here = v[index];
  var run = handleOf(here, HandleSide.leaving) - handleOf(here, HandleSide.arriving);
  if (run.distance < 1e-9) {
    final prev = v[(index - 1 + n) % n], next = v[(index + 1) % n];
    run = Offset(next.x - prev.x, next.y - prev.y);
  }
  if (run.distance < 1e-9) return const Offset(0, 1);
  return Offset(-run.dy, run.dx) / run.distance;
}

/// [box]'s whole contents with [edit] made to each path, or null when the
/// edit touches none of them. The modifiers and groups go through as they
/// are: an edit changes geometry and nothing else.
List<BridgeShapeEntry>? shapeContentsEdited(LayerBox box, VertexEdit edit,
    {bool deleteEmpty = false}) {
  var touched = false;
  final gone = <UuidValue>[];
  var contents = <BridgeShapeEntry>[];
  for (final entry in box.shapeContents) {
    if (entry.kind case BridgeShapeEntryKind_Item(field0: final item)) {
      final vertices = edit((i) => box.pointKey(item.id, i, shape: true),
          item.vertices, item.closed);
      if (vertices != null) {
        touched = true;
        if (deleteEmpty && vertices.isEmpty) gone.add(item.id);
        contents.add(BridgeShapeEntry(
            depth: entry.depth,
            kind: BridgeShapeEntryKind.item(
                shapeItemWith(item, vertices: vertices))));
        continue;
      }
    }
    contents.add(entry);
  }
  for (final id in gone) {
    contents = contents.without(id);
  }
  return touched ? contents : null;
}

List<BridgeShapeItem> rebuiltItems(
        List<BridgeShapeEntry> before, List<BridgeShapeEntry> after) =>
    [
      for (final entry in after)
        if (!before.any((was) => identical(was, entry)))
          if (entry.kind case BridgeShapeEntryKind_Item(:final field0)) field0,
    ];

/// The shape item of [layerId] that [selected] property paths pick, if any:
/// its own row or one of the rows under it (`<layer>/contents/<item>/...`).
UuidValue? pickedShapeItem(List<String> selected, UuidValue layerId) {
  for (final path in selected) {
    final parts = path.split('/');
    if (parts.length == 4 &&
        parts[0] == layerId.toString() &&
        parts[1] == 'contents' &&
        parts[3] == ShapeValue.path.name) {
      try {
        return UuidValue.fromString(parts[2]);
      } catch (_) {
        return null;
      }
    }
  }
  return null;
}

/// Which layer a click at [point] lands on: the topmost whose box contains it.
///
/// [boxes] is in stacking order, top first — the order the read model reports
/// layers in — so the first hit is the one a user would say is "on top".
///
/// 3D layers next to each other in the stack are one run, as After Effects
/// sorts them, and within a run the one nearest the eye under the pointer
/// wins. A 2D layer ends a run. [exact], for a click, takes a model only where
/// the model itself is under the pointer, so the space round it inside its
/// box picks what is behind.
LayerBox? layerAtPoint(List<LayerBox> boxes, Offset point,
        {bool exact = false}) =>
    layerAndDepthAt(boxes, point, exact: exact)?.box;

/// [layerAtPoint], with how far in front of the eye it was met, as the
/// depth over the camera's zoom. Infinite for a 2D layer.
({LayerBox box, double depth})? layerAndDepthAt(
    List<LayerBox> boxes, Offset point,
    {bool exact = false}) {
  LayerBox? nearest;
  var nearestDepth = double.infinity;
  for (final box in boxes) {
    if (!box.shown) continue;
    if (!box.map.projected) {
      if (nearest != null) return (box: nearest, depth: nearestDepth);
      if (box.contains(point)) return (box: box, depth: double.infinity);
      continue;
    }
    if (!box.contains(point)) continue;
    // A light's mark is as far away as the light is.
    final depth = box.marker
        ? box.map.depthOf(box.map.ax, box.map.ay)
        : exact && box.cube != null
            ? modelDepthAt(box, point)
            : box.map.depthAt(point) ?? double.infinity;
    if (depth != null && depth < nearestDepth) {
      nearest = box;
      nearestDepth = depth;
    }
  }
  return nearest == null ? null : (box: nearest, depth: nearestDepth);
}

/// Which layer a *drag* at [point] picks up.
///
/// A press inside something already selected grabs **that**, even when a layer
/// higher in the stack overlaps the same spot. Without this rule a layer chosen
/// in the Timeline could not be dragged wherever anything covered it: the press
/// silently swapped the selection for whatever was on top and moved that
/// instead, which is the drag doing something the user never asked for.
///
/// A plain click still takes the topmost ([layerAtPoint]) — that is how a layer
/// underneath gets chosen with the mouse in the first place.
LayerBox? layerToDragAt(
  List<LayerBox> boxes,
  Offset point,
  Set<UuidValue> selectedIds,
) {
  for (final box in boxes) {
    if (box.shown && selectedIds.contains(box.id) && box.contains(point)) {
      return box;
    }
  }
  return layerAtPoint(boxes, point, exact: true);
}

/// How far in front of the eye a Model layer's model is where the pointer at
/// [point] first meets it, as the depth over the camera's zoom, null where it
/// misses. The engine meets the ray with the model's triangles, so this is
/// asked once a click, never on a hover.
double? modelDepthAt(LayerBox box, Offset point) {
  final ray = _modelRay(box, point);
  if (ray == null) return null;
  final (eye, d, away, w) = ray;
  final double? t;
  try {
    t = box.layer.getModelHit(
        origin: [eye.$1, eye.$2, eye.$3],
        direction: [d.$1, d.$2, d.$3],
        atFrame: box.cubeFrame);
  } catch (_) {
    return null;
  }
  if (t == null) return null;
  final hit = (eye.$1 + d.$1 * t, eye.$2 + d.$2 * t, eye.$3 + d.$3 * t);
  return away.$1 * hit.$1 + away.$2 * hit.$2 + away.$3 * hit.$3 + w;
}

/// The part of a Model layer's model the pointer at [point] first meets, as
/// its rows' id, null where it misses. Asked once a double-click.
String? modelPartAt(LayerBox box, Offset point) {
  final ray = _modelRay(box, point);
  if (ray == null) return null;
  final (eye, d, _, _) = ray;
  try {
    return box.layer
        .getModelPartAt(
            origin: [eye.$1, eye.$2, eye.$3],
            direction: [d.$1, d.$2, d.$3],
            atFrame: box.cubeFrame)
        ?.toString();
  } catch (_) {
    return null;
  }
}

/// The ray through the pointer at [point] in [box]'s own pixels: from the eye,
/// where it goes, the way depth runs away from the eye, and that depth's
/// nought. Null off a Model layer seen through a camera.
(Vec3, Vec3, Vec3, double)? _modelRay(LayerBox box, Offset point) {
  final map = box.map;
  if (box.cube == null || !map.projected) return null;
  // The layer's own pixels (x, y, z, 1) to the picture's (X, Y, W), row by
  // row: the parents and the view after the layer's own placement.
  final r = map.parentRows;
  final o = map.inParent(0, 0, 0);
  final ends = [
    map.inParent(1, 0, 0),
    map.inParent(0, 1, 0),
    map.inParent(0, 0, 1),
  ];
  List<double> row(int k) {
    double at(Vec3 p) =>
        r[k * 4] * p.$1 + r[k * 4 + 1] * p.$2 + r[k * 4 + 2] * p.$3 + r[k * 4 + 3];
    return [for (final e in ends) at(e) - at(o), at(o)];
  }

  final m = [row(0), row(1), row(2)];
  final c = (point - map.origin) / map.viewScale;
  // The ray is where two planes meet: X over W is the pointer's x, and Y over
  // W its y.
  final p = [for (var i = 0; i < 4; i++) m[0][i] - c.dx * m[2][i]];
  final q = [for (var i = 0; i < 4; i++) m[1][i] - c.dy * m[2][i]];
  Vec3 cross(Vec3 a, Vec3 b) => (
        a.$2 * b.$3 - a.$3 * b.$2,
        a.$3 * b.$1 - a.$1 * b.$3,
        a.$1 * b.$2 - a.$2 * b.$1,
      );
  double dot(Vec3 a, Vec3 b) => a.$1 * b.$1 + a.$2 * b.$2 + a.$3 * b.$3;
  final pn = (p[0], p[1], p[2]), qn = (q[0], q[1], q[2]);
  final away = (m[2][0], m[2][1], m[2][2]);
  var d = cross(pn, qn);
  if (dot(d, away) < 0) d = (-d.$1, -d.$2, -d.$3);
  // A point on it, the one where it crosses the plane through the layer's
  // origin square to it.
  final det = dot(pn, cross(qn, d));
  if (det.abs() < 1e-12) return null;
  final (u, v) = (cross(qn, d), cross(d, pn));
  final from = (
    (-p[3] * u.$1 - q[3] * v.$1) / det,
    (-p[3] * u.$2 - q[3] * v.$2) / det,
    (-p[3] * u.$3 - q[3] * v.$3) / det,
  );
  // From the eye, where the depth is nought, so the first face the ray
  // meets is the one in front.
  final rate = dot(away, d);
  if (rate.abs() < 1e-12) return null;
  final back = -(dot(away, from) + m[2][3]) / rate;
  final eye = (from.$1 + d.$1 * back, from.$2 + d.$2 * back, from.$3 + d.$3 * back);
  return (eye, d, away, m[2][3]);
}

List<LayerBox> layersInRect(
        List<LayerBox> boxes, Rect rect, BoxSelect how) =>
    [
      for (final box in boxes)
        if (box.shown &&
            switch (how) {
              BoxSelect.window => box.insideRect(rect),
              BoxSelect.crossing => box.touchesRect(rect),
            })
          box
    ];

bool _segmentMeets(Offset a, Offset b, Rect rect) {
  final d = b - a;
  var from = 0.0, to = 1.0;
  for (final (step, room) in [
    (-d.dx, a.dx - rect.left),
    (d.dx, rect.right - a.dx),
    (-d.dy, a.dy - rect.top),
    (d.dy, rect.bottom - a.dy),
  ]) {
    if (step == 0) {
      if (room < 0) return false;
    } else if (step < 0) {
      from = math.max(from, room / step);
    } else {
      to = math.min(to, room / step);
    }
  }
  return from <= to;
}

/// The scale percentages a handle drag implies.
///
/// [uniform] is the Shift rule: both axes take the same factor, so the layer
/// keeps its proportions. The shared factor is the mean of what each axis asked
/// for, which is what makes a corner drag follow the pointer's diagonal rather
/// than snapping to whichever axis moved more.
///
/// Only the axes [LayerBox.scalesAlong] allows move, so under [uniform] an
/// edge's own axis drives both.
(double, double) scaleForGizmoHandle({
  required LayerBox box,
  required GizmoHandle handle,
  required Offset pointer,
  required bool uniform,
}) {
  final (ux, uy) = handle.unit;
  final map = box.map;
  final (alongX, alongY) = box.scalesAlong(handle);
  // A zero offset is how the map is told to leave an axis alone.
  final local = box.framePoint(ux, uy);
  final dx = alongX ? local.dx - map.ax : 0.0;
  final dy = alongY ? local.dy - map.ay : 0.0;
  final (sx, sy) = map.scaleForHandle(
    dxFromAnchor: dx,
    dyFromAnchor: dy,
    pointer: pointer,
  );
  if (!uniform) return (sx, sy);

  final currentX = map.sx * 100.0;
  final currentY = map.sy * 100.0;
  // Deciding which axes speak from the geometry rather than from "did the
  // number move?" keeps a corner drag that happens to leave one axis where it
  // was from being read as an edge drag.
  final ratios = <double>[
    if (alongX && currentX.abs() > 1e-9) sx / currentX,
    if (alongY && currentY.abs() > 1e-9) sy / currentY,
  ];
  if (ratios.isEmpty) return (sx, sy);
  final factor = ratios.reduce((a, b) => a + b) / ratios.length;
  return (currentX * factor, currentY * factor);
}

/// How far a drag has turned about [anchor] in degrees: the turn nearest [last].
double sweptAbout(
  Offset anchor, {
  required Offset from,
  required Offset to,
  required double last,
}) {
  final turn =
      ((to - anchor).direction - (from - anchor).direction) * 180.0 / math.pi;
  return turn + 360.0 * ((last - turn) / 360.0).roundToDouble();
}

/// The rotation, in degrees, a drag of [swept] gives a layer at [current].
///
/// [uniform] is Shift again, snapping to 45° steps as After Effects does.
double rotationForDrag({
  required double swept,
  required double current,
  required bool uniform,
}) {
  final result = current + swept;
  if (!uniform) return result;
  return (result / 45.0).roundToDouble() * 45.0;
}

class Handles3d {
  final LayerBox box;
  final Gizmo3d gizmo;

  /// x, y and z: Position, or a two-node camera's point of interest.
  final List<BridgeTransformProp> props;

  /// An expression writes one of [props], so the set is drawn but not held,
  /// all but its scale knobs.
  final bool driven;

  final int? key;
  final Gizmo3d? ring;

  const Handles3d(this.box, this.gizmo, this.props,
      {this.driven = false, this.key, this.ring});

  Vec3 get at => gizmo.at;
}

BridgeScalar? scalarOf(BridgeTransform tf, BridgeTransformProp prop) =>
    switch (prop) {
      BridgeTransformProp.positionX => tf.positionX,
      BridgeTransformProp.positionY => tf.positionY,
      BridgeTransformProp.positionZ => tf.positionZ,
      BridgeTransformProp.scaleX => tf.scaleX,
      BridgeTransformProp.scaleY => tf.scaleY,
      BridgeTransformProp.scaleZ => tf.depth?.scaleZ,
      BridgeTransformProp.rotation => tf.rotation,
      BridgeTransformProp.rotationX => tf.rotationX,
      BridgeTransformProp.rotationY => tf.rotationY,
      BridgeTransformProp.poiX => tf.camera?.poiX,
      BridgeTransformProp.poiY => tf.camera?.poiY,
      BridgeTransformProp.poiZ => tf.camera?.poiZ,
      BridgeTransformProp.orientationX => tf.depth?.orientationX,
      BridgeTransformProp.orientationY => tf.depth?.orientationY,
      BridgeTransformProp.orientationZ => tf.depth?.orientationZ,
      _ => null,
    };

/// [box]'s own axes in its parent's space: the columns of its whole turn,
/// its Orientation and any aim outside its rotations included.
List<Vec3> localAxesOfBox(LayerBox box, [Vec3? turn]) {
  final depth = box.map.depth;
  final m = rowsTurn(turn ?? turnOfBox(box), ae: depth?.aeOrder ?? false);
  final o = depth?.outside;
  final whole = o == null ? m : mul3(o, m);
  return [
    for (var c = 0; c < 3; c++) (whole[c], whole[3 + c], whole[6 + c]),
  ];
}

/// How [box] is turned, X, Y and Z Rotation in degrees.
Vec3 turnOfBox(LayerBox box) => (
      box.map.depth?.rotationX ?? 0,
      box.map.depth?.rotationY ?? 0,
      box.rotationDegrees,
    );

/// Those of [ids] with an ancestor also among them. They follow that
/// ancestor, so moving or turning them as well would do it twice.
Set<UuidValue> ridingAlong(Set<UuidValue> ids, List<BridgeLayerEntry> layers) {
  final parentOf = {
    for (final entry in layers) entry.layer.internallayerId: entry.info.parent
  };
  bool rides(UuidValue id) {
    final seen = {id};
    for (var up = parentOf[id]; up != null && seen.add(up); up = parentOf[up]) {
      if (ids.contains(up)) return true;
    }
    return false;
  }

  return {
    for (final id in ids)
      if (rides(id)) id
  };
}

/// The box the 3D handles sit on among [boxes]: the layer picked first, as
/// [LumitUiState.selectedLayer] has it, while that one is seen in depth,
/// otherwise the first that is.
LayerBox? primary3d(List<LayerBox> boxes, UuidValue? first) {
  final deep = [
    for (final box in boxes)
      if (box.map.projected) box
  ];
  for (final box in deep) {
    if (box.id == first) return box;
  }
  return deep.firstOrNull;
}

/// The move handles of a 3D layer, a light or a camera: one set at its
/// anchor, and a second at a two-node camera's point of interest. None where
/// the place is behind the eye, and [Handles3d.driven] where a value it writes
/// is an expression's.
List<Handles3d> handles3dOf(LayerBox box, GizmoAxes mode) {
  final tf = box.transform;
  final map = box.map;
  if (tf == null || !map.projected) return const [];
  final local = localAxesOfBox(box);
  final out = <Handles3d>[];
  for (final (at, props) in [
    (
      (map.px, map.py, map.depth!.z),
      const [
        BridgeTransformProp.positionX,
        BridgeTransformProp.positionY,
        BridgeTransformProp.positionZ,
      ]
    ),
    if (box.aim case final aim?)
      (
        aim,
        const [
          BridgeTransformProp.poiX,
          BridgeTransformProp.poiY,
          BridgeTransformProp.poiZ,
        ]
      ),
  ]) {
    final values = [for (final p in props) scalarOf(tf, p)];
    if (values.contains(null)) continue;
    final scales = props.first == BridgeTransformProp.positionX &&
        _hasScale(box);
    final gizmo =
        Gizmo3d.of(map, at: at, local: local, mode: mode, scales: scales);
    if (gizmo != null) {
      out.add(Handles3d(box, gizmo, props,
          driven: values.any((s) => s is BridgeScalar_Expression)));
    }
  }
  return out;
}

/// Whether [box] has a Scale for the 3D knobs to write: not a light, a
/// camera, or a Scale an expression drives.
bool _hasScale(LayerBox box) {
  final tf = box.transform;
  return tf != null &&
      !box.marker &&
      tf.camera == null &&
      _scaleProps.every((p) => switch (scalarOf(tf, p)) {
            null || BridgeScalar_Expression() => false,
            _ => true,
          });
}

const _scaleProps = [
  BridgeTransformProp.scaleX,
  BridgeTransformProp.scaleY,
  BridgeTransformProp.scaleZ,
];

/// [box]'s Scale, x, y and z in percent.
Vec3 _scaleOf(LayerBox box) =>
    (box.map.sx * 100, box.map.sy * 100, box.map.depth?.scaleZ ?? 100);

enum _GizmoDrag {
  none,
  move,
  scale,
  rotate,
  anchor,
  points,

  turnPoints,
  scalePoints,
  movePoints,

  handle,

  feather,
  marquee,

  motionKey,

  axis3d,
}

/// Where the right-click menu's Align puts a layer's box against the
/// composition's: an edge to an edge, or a middle to a middle. [x] and [y]
/// are that point across and down, null on the axis left alone.
enum _Align {
  left(0, null),
  centre(0.5, null),
  right(1, null),
  top(null, 0),
  middle(null, 0.5),
  bottom(null, 1);

  const _Align(this.x, this.y);
  final double? x;
  final double? y;

  String get title => switch (this) {
        _Align.left => l10n.viewerAlignLeft,
        _Align.centre => l10n.viewerAlignCentre,
        _Align.right => l10n.viewerAlignRight,
        _Align.top => l10n.viewerAlignTop,
        _Align.middle => l10n.viewerAlignMiddle,
        _Align.bottom => l10n.viewerAlignBottom,
      };
}

class ViewerGizmoLayer extends StatefulWidget {
  final CompositionReference comp;
  final LumitUiState uiState;

  /// Every layer of the fronted comp, top first, with its box.
  final List<LayerBox> boxes;

  /// The selected cameras, as marks at their eyes: not on the picture to
  /// click, but moved by their 3D handles once picked in the Timeline.
  final List<LayerBox> cameras;

  /// Whether the boxes, handles and hover highlight are drawn at all — the
  /// Viewer bar's wireframe switch. Gestures still work when they are off:
  /// hiding the controls is about the *picture* being unobstructed, not about
  /// giving up the mouse (After Effects' Show Layer Controls is the same).
  final bool showControls;

  /// The armed tool. Selection edits; Hand only ever draws.
  final ToolMode tool;

  /// Whether each selected layer's anchor point is marked — the pin it turns
  /// on. Drawn while the Rotation tool is armed, where "about what?" is
  /// the question the picture has to answer.
  final bool showAnchors;

  final bool showMotionPaths;

  /// Where the picture is drawn, and how big the comp is — the two halves of
  /// putting a guide, which is kept in comp pixels, on screen. Only
  /// snapping reads them.
  final Rect picture;
  final Size compSize;

  final VoidCallback onChanged;

  /// The engine's id for the view this is drawn over. With several views up,
  /// only the active one answers the arrow keys and a double-click.
  final int? viewId;

  /// What the picture's menu asks of the panel, and where this layer leaves
  /// the way to open it for the tools that don't take a right click themselves.
  final ViewerMenuHost menus;

  const ViewerGizmoLayer({
    super.key,
    required this.comp,
    required this.uiState,
    required this.boxes,
    required this.showControls,
    required this.tool,
    required this.onChanged,
    required this.picture,
    required this.compSize,
    this.showAnchors = false,
    this.showMotionPaths = true,
    this.viewId,
    required this.menus,
    this.cameras = const [],
  });

  @override
  State<ViewerGizmoLayer> createState() => _ViewerGizmoLayerState();
}

enum _ViewerFocus { idle, transform, path, both, tool }

class _ViewerGizmoLayerState extends State<ViewerGizmoLayer> {
  CompositionReference _compositionOf(LayerBox box) =>
      box.compositionIn(widget.comp);

  int _frameOf(LayerBox box) => box.frameIn(widget.uiState.playheadFrame.value);

  void _editLayer(LayerBox box, void Function(LayerReference) write) =>
      box.edit(widget.uiState, write);

  /// The pointer's own gesture, decided when a drag starts and held until it
  /// ends — so a drag that began on a handle keeps scaling even once the
  /// pointer has left the handle's slop.
  _GizmoDrag _drag = _GizmoDrag.none;
  final DragEscape _escape = DragEscape();

  /// The drag so far, in screen pixels (a move), or the pointer's current
  /// position (a scale, a rotation, a marquee).
  Offset _delta = Offset.zero;
  Offset _origin = Offset.zero;
  double _swept = 0;
  Offset _pointer = Offset.zero;

  GizmoHandle? _handle;

  /// Where the pointer went down.
  ///
  /// Not the same as where the drag *starts*: a pan is only recognised once the
  /// pointer has travelled the framework's slop, and `DragStartDetails` reports
  /// that later point. A handle is 9px across, so by then the press has left it
  /// and every handle drag was read as a drag of the layer's body. What the
  /// user grabbed is where they put the pointer down, so that is what the hit
  /// test uses.
  Offset? _downAt;

  /// The layer a scale or rotation is acting on, and its box as it was when the
  /// gesture started — the maths is all relative to that, so it must not be
  /// rebuilt from a document the drag is itself changing.
  LayerBox? _acting;

  int? _motionKey;
  HandleSide? _motionSide;
  ({UuidValue layer, BridgeRational time})? _pickedKey;
  Set<UuidValue> _pickedAmong = const {};
  PathSpot? _hotLine;
  RingTurn? _roll;

  UuidValue? _hover;

  /// Over a model's box, the wait for the pointer to rest before the click's
  /// own test says what is under it.
  Timer? _rest;

  /// The mask points that are selected, by [maskPointKey].
  ///
  /// Points, not layers: with a mask on the picture the same marquee that
  /// gathers layers gathers *vertices*, and a drag then moves them. Which of
  /// the two a gesture means is decided by what is under it — a press on a
  /// point edits the path, a press anywhere else is the layer's.
  final Set<String> _points = {};

  PathHandle? _handleInHand;
  HandleLink _link = HandleLink.broken;
  bool _pullingOut = false;

  ({LayerBox box, BridgeMask mask, int index})? _featherAt;

  /// The claim this layer displaced to take Delete for path points.
  bool Function()? _priorDeleteClaim;

  final StagedEdit _tick = StagedEdit();

  bool _staging = false;

  void _changed() {
    if (!_staging) widget.onChanged();
  }

  final Map<UuidValue, BridgeTransform> _echo = {};

  void _echoWrite(LayerBox box, List<BridgeTransformProp> props,
      List<BridgeScalar> values) {
    final tf = box.transform;
    if (!_staging || tf == null || box.transformEffect != null) return;
    var next = _echo[box.id] ?? tf;
    for (var i = 0; i < props.length; i++) {
      next = writeScalar(next, props[i], values[i]);
    }
    _echo[box.id] = next;
  }

  final DoubleTap _taps = DoubleTap();

  Handles3d? _set;
  GizmoPick? _part;

  /// Where the 3D drag last put its values, kept while the pointer is
  /// somewhere the axis cannot reach, such as past its vanishing point.
  Vec3? _last3d;

  /// The other selected layers a 3D or handle drag moves with it, as they
  /// stood when it began, and whether the one with the handles rides along on
  /// one of them rather than being written itself.
  List<LayerBox> _carried = const [];
  bool _handlesRide = false;

  Set<UuidValue> _riders = const {};

  (BridgeTransformProp, GizmoPick)? _hot3d;

  bool _driven3d = false;

  /// Whether a body drag moves a 3D layer across the screen (Alt) rather
  /// than across its parent's flat.
  bool _onScreen = false;

  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_onKey);
    _lifecycle = AppLifecycleListener(onStateChange: (state) {
      if (state == AppLifecycleState.resumed) return;
      _sweepPressed = false;
      if (_sweepHeld) setState(() => _sweepHeld = false);
    });
    maskColourInHand.addListener(_changedLook);
    _history = Provider.of<LumitState>(context, listen: false).historyMoving
      ..addListener(_onHistory);
    widget.uiState.alignRequest.addListener(_onAlignRequest);
    widget.uiState.pointsTurnRequest.addListener(_onPointsTurnRequest);
    widget.uiState.arrangeRequest.addListener(_onArrangeRequest);
    // Chained, as the panels chain theirs: Delete with path points selected
    // is about the points, and anything else goes on down the chain.
    _priorDeleteClaim = widget.uiState.deleteClaim;
    widget.uiState.deleteClaim = _deleteClaim;
    widget.menus.openPicture = _openMenu;
    widget.menus.motionGrip = _motionHooks;
  }

  late final Listenable _history;

  void _onHistory() {
    if (_points.isEmpty) return;
    final had = _pathSizes();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      final has = _pathSizes();
      final gone = [
        for (final key in _points)
          if (key.substring(0, key.lastIndexOf('#')) case final path
              when had[path] != has[path])
            key,
      ];
      if (gone.isNotEmpty) setState(() => _points.removeAll(gone));
    });
  }

  Map<String, int> _pathSizes() => {
        for (final box in _editablePointBoxes) ...{
          for (final mask in box.masks)
            '${box.id}#${mask.id}': mask.vertices.length,
          for (final item in box.shapeContents.visibleDrawnPaths)
            'shape#${box.id}#${item.id}': item.vertices.length,
        },
      };

  late final MotionGripHooks _motionHooks = (
    claims: _claimsMotion,
    start: _startMotion,
    update: _onPanUpdate,
    end: _onPanEnd,
    cancel: _onPanCancel,
  );

  /// The rows a drag on the picture writes, for the others in a shared
  /// project: by the handle, the transform rows of the layers it acts on.
  /// A path point is its whole layer, since a path's row is not known
  /// here. A band changes nothing.
  List<String> _rowsOf(_GizmoDrag drag) {
    final props = switch (drag) {
      _GizmoDrag.none || _GizmoDrag.marquee => null,
      _GizmoDrag.move ||
      _GizmoDrag.motionKey =>
        const [BridgeTransformProp.positionX],
      _GizmoDrag.scale => const [BridgeTransformProp.scaleX],
      _GizmoDrag.rotate => const [BridgeTransformProp.rotation],
      _GizmoDrag.anchor => const [
          BridgeTransformProp.anchorX,
          BridgeTransformProp.positionX
        ],
      _GizmoDrag.points ||
      _GizmoDrag.turnPoints ||
      _GizmoDrag.scalePoints ||
      _GizmoDrag.movePoints ||
      _GizmoDrag.handle ||
      _GizmoDrag.feather =>
        const <BridgeTransformProp>[],
      _GizmoDrag.axis3d => [
          _set?.props.first ?? BridgeTransformProp.positionX,
        ],
    };
    if (props == null) return const [];
    final acting = _acting ?? _set?.box;
    return [
      for (final box in acting == null ? _selected : [acting, ..._carried])
        if (props.isEmpty)
          box.propertyRoot
        else
          for (final prop in props)
            '${box.transformProperty}/${prop.name}',
    ];
  }

  // A drag begins and ends with a `setState` here, so this hears each one.
  // Its rows are in this person's hand while it is under way. One that
  // someone else is changing is not dragged.
  @override
  void setState(VoidCallback fn) {
    super.setState(fn);
    if (_drag == _GizmoDrag.none) {
      _escape.dispose();
    } else if (!_escape.running) {
      _escape.begin(_onPanCancel);
    }
    final rows = _rowsOf(_drag);
    if (rows.isNotEmpty &&
        !rows.every(valuesInHand.value.contains) &&
        heldByOthers(rows)) {
      return _onPanCancel();
    }
    sayInHand(this, rows);
  }

  @override
  void dispose() {
    _marquee.dispose();
    _rest?.cancel();
    _escape.dispose();
    widget.menus.openPicture = null;
    if (widget.menus.motionGrip == _motionHooks) widget.menus.motionGrip = null;
    sayInHand(this, const []);
    HardwareKeyboard.instance.removeHandler(_onKey);
    _lifecycle.dispose();
    maskColourInHand.removeListener(_changedLook);
    _history.removeListener(_onHistory);
    widget.uiState.alignRequest.removeListener(_onAlignRequest);
    widget.uiState.pointsTurnRequest.removeListener(_onPointsTurnRequest);
    widget.uiState.arrangeRequest.removeListener(_onArrangeRequest);
    if (widget.uiState.deleteClaim == _deleteClaim) {
      widget.uiState.deleteClaim = _priorDeleteClaim;
    }
    _tick.cancel();
    final echo = widget.uiState.gizmoTransforms;
    if (echo.value.isNotEmpty) {
      WidgetsBinding.instance
          .addPostFrameCallback((_) => echo.value = const {});
    }
    super.dispose();
  }

  @override
  void didUpdateWidget(ViewerGizmoLayer oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.tool != widget.tool ||
        oldWidget.showControls != widget.showControls) {
      _sweepHeld = _sweepChordHeld;
    }
  }

  bool get _selectionTool => widget.tool.group == ToolGroup.select;

  bool get _vertexTool =>
      widget.tool == ToolMode.penAddVertex ||
      widget.tool == ToolMode.penDeleteVertex ||
      widget.tool == ToolMode.penConvertVertex ||
      widget.tool == ToolMode.penMaskFeather;

  /// Ctrl+Alt (Cmd+Option on a Mac) with the Selection tool is Convert
  /// vertex for the click, as in After Effects.
  bool get _convertChord {
    final keys = HardwareKeyboard.instance;
    return (_selectionTool &&
            (keys.isControlPressed || keys.isMetaPressed) &&
            keys.isAltPressed) ||
        (_penOnPath && keys.isAltPressed);
  }

  bool get _sweepChordHeld =>
      _sweepPressed &&
      widget.showControls &&
      _selectionTool &&
      widget.uiState.keymap.actionHeld(_pointSweepAction) &&
      _keysAreOurs;

  bool _sweepingPoints = false;
  (LayerBox, PathPoint)? _sweptPath;

  bool _sweepPressed = false;

  bool _sweepHeld = false;

  bool _refreshSweep() {
    final held = _sweepChordHeld;
    if (held != _sweepHeld) {
      setState(() {
        _sweepHeld = held;
        if (held) _driven3d = false;
      });
    }
    return held;
  }

  void _pickPathRow(LayerBox box, UuidValue path, {required bool shape}) {
    final key = shape
        ? '${box.id}/contents/$path/${ShapeValue.path.name}'
        : '${box.propertyRoot}/masks/$path/${MaskValue.path.name}';
    widget.uiState.requestSelectProperty(box.placement?.editTarget.propertyPath(key) ?? key);
  }

  void _sweepClick(Offset at) {
    final boxes = _editablePointBoxes;
    final offered = pathPointAt(boxes, at, only: _pathBeingEdited);
    final point = offered ?? pathPointAt(boxes, at, allArt: true);
    if (offered == null && point != null) {
      _pickPathRow(point.box, point.pathId, shape: point.shape);
    }
    setState(() {
      _turnBox = null;
      _points
        ..clear()
        ..addAll([if (point != null) point.key]);
    });
  }

  /// The Pen with a Path row picked: a click on the path adds a point to it,
  /// and Alt on a point pulls out or folds its handles, where without a picked
  /// path the Pen draws a new one.
  bool get _penOnPath =>
      widget.tool == ToolMode.pen && _pathBeingEdited != null;

  _ViewerFocus _focus(LayerBox box) {
    if (box.transformEffect != null) return _ViewerFocus.transform;
    switch (widget.tool.group) {
      case ToolGroup.rotate || ToolGroup.anchor:
        return _ViewerFocus.transform;
      case ToolGroup.shape || ToolGroup.pen:
        return _ViewerFocus.path;
      case ToolGroup.puppet ||
            ToolGroup.paint ||
            ToolGroup.roto ||
            ToolGroup.track:
        return _ViewerFocus.tool;
      default:
        return _rowFocus(box);
    }
  }

  _ViewerFocus _rowFocus(LayerBox box) {
    final ui = widget.uiState;
    final target = ui.selectedEffectTarget;
    final clip = box.placement?.target.clip ?? box.clipId;
    if (target != null && ui.selectedEffects.value.isNotEmpty &&
        target.layer == (box.placement?.target.layer ?? box.layer) && target.clip == clip) {
      return _ViewerFocus.tool;
    }
    final art = box.placement?.editTarget;
    final root = art?.propertyRoot ?? box.propertyRoot;
    for (final path in ui.selectedProperties.value.reversed) {
      if (!path.startsWith('$root/')) continue;
      final local = art?.layerPath(path) ?? path;
      final part = local.substring(local.indexOf('/') + 1);
      if (part == 'transform' || part.startsWith('transform/') ||
          (clip != null && (part == 'effects/$clip' || part.startsWith('effects/$clip/')))) {
        return _ViewerFocus.transform;
      }
      if (part.startsWith('effects/') ||
          part == 'tracking' ||
          part.startsWith('tracking/')) {
        return _ViewerFocus.tool;
      }
      if (part == 'masks' || part.startsWith('masks/') || part.startsWith('contents/')) {
        return _ViewerFocus.path;
      }
    }
    if (box.masks.isNotEmpty || box.shapeContents.isNotEmpty) return _ViewerFocus.both;
    return _ViewerFocus.idle;
  }

  bool _showsBox(LayerBox box) => switch (_focus(box)) {
    _ViewerFocus.transform || _ViewerFocus.both => true,
    _ => false,
  };

  bool _showsMotion(LayerBox box) {
    final drawing = widget.uiState.filmDraw.value;
    if (drawing != null && drawing.layer.internallayerId == box.id) {
      return drawing.canFinish;
    }
    return _showsBox(box) ||
        _rowFocus(box) == _ViewerFocus.transform ||
        widget.uiState.selectedEffectTarget?.layer.internallayerId == box.id &&
            _followed(box, among: widget.uiState.selectedEffects.value);
  }

  bool _followed(LayerBox box, {List<UuidValue>? among}) =>
      !box.isClip &&
      box.motionPath != null &&
      (widget.uiState.model.byId(box.id)?.info.effects ?? const []).any(
          (fx) => filmFollows(fx) && (among == null || among.contains(fx.id)));

  void _focusTransforms() {
    final ui = widget.uiState;
    final idle = <String>[];
    final kept = <String>[];
    for (final box in _selected) {
      if (_focus(box) == _ViewerFocus.idle) {
        idle.add(box.transformProperty);
      } else {
        kept.addAll(ui.selectedProperties.value
            .where((row) => row.startsWith('${box.animationOwner}/')));
      }
    }
    if (idle.isEmpty) return;
    ui.focusPictureProperty(idle.last);
    if (idle.length + kept.length > 1) {
      ui.selectedProperties.value = [...kept, ...idle];
    }
  }

  bool _canMove(LayerBox box) => switch (_focus(box)) {
    _ViewerFocus.idle || _ViewerFocus.transform || _ViewerFocus.both => true,
    _ => false,
  };

  List<LayerBox> get _boxedSelection => [
    for (final box in _selected)
      if (_showsBox(box)) box
  ];

  /// Whether this is the view the keys and the double-click belong to. Every
  /// view on screen hears a key, and only one of them may answer it.
  bool get _activeView =>
      widget.viewId == null ||
      widget.uiState.views.active?.engineId == widget.viewId;

  bool get _keysAreOurs {
    if (lumitModalOpen ||
        lumitPopupOpen ||
        !_activeView ||
        widget.uiState.activePanel != Panel.viewer) {
      return false;
    }
    final focus = FocusManager.instance.primaryFocus;
    final focused = focus?.context;
    return focus is! ControlFocusNode &&
        (focused == null ||
            (focused.widget is! EditableText &&
                focused.findAncestorWidgetOfExactType<EditableText>() ==
                    null));
  }

  /// The arrow keys nudge the selected layers by one composition pixel, ten
  /// with Shift, one undo step a press. Only with the Selection tool in hand
  /// and the Viewer the active panel, and never while something is being typed.
  bool _onKey(KeyEvent event) {
    if (!mounted) return false;
    if (event is! KeyUpEvent &&
        _activeView &&
        widget.uiState.keymap.actionFor(BridgeKeyContext.viewer, event) ==
            _pointSweepAction) {
      _sweepPressed = true;
    }
    _refreshSweep();
    if (event is KeyUpEvent || !_selectionTool) return false;
    if (_turnBox != null &&
        event is KeyDownEvent &&
        !_sweepHeld &&
        _drag == _GizmoDrag.none &&
        (event.logicalKey == LogicalKeyboardKey.escape ||
            event.logicalKey == LogicalKeyboardKey.enter)) {
      setState(() => _turnBox = null);
      return true;
    }
    final step = switch (event.logicalKey) {
      LogicalKeyboardKey.arrowLeft => const Offset(-1, 0),
      LogicalKeyboardKey.arrowRight => const Offset(1, 0),
      LogicalKeyboardKey.arrowUp => const Offset(0, -1),
      LogicalKeyboardKey.arrowDown => const Offset(0, 1),
      _ => null,
    };
    if (step == null) return false;
    final keys = HardwareKeyboard.instance;
    if (keys.isControlPressed || keys.isMetaPressed || keys.isAltPressed) {
      return false;
    }
    if (_drag != _GizmoDrag.none || !_keysAreOurs) return false;
    final ui = widget.uiState;
    // A chord somebody has bound for themselves keeps its meaning.
    if (ui.keymap.actionFor(BridgeKeyContext.viewer, event) != null) {
      return false;
    }
    final by = step * (keys.isShiftPressed ? 10.0 : 1.0);
    if (_nudgeKey(by)) return true;
    final riders = ridingAlong(ui.selectedLayerIds, ui.model.heldLayers);
    final moves = [
      for (final box in _selected)
        if (box.draggable && !riders.contains(box.id) && _canMove(box))
          if (nudgeStep(box, by) case final step?)
            (
              box,
              box.map.px + step.$1,
              box.map.py + step.$2,
              step.$3 == 0 ? null : box.map.depth!.z + step.$3,
            ),
    ];
    if (moves.isEmpty) return false;
    _place(moves);
    return true;
  }

  bool _nudgeKey(Offset by) {
    final (box, index) = _picked ?? (null, 0);
    if (box == null) return false;
    final keys = box.motionPath!.keys;
    final key = keys[index];
    final deep = box.map.projected;
    final step = nudgeStep(
        deep
            ? box.pivotedAt(
                Offset(box.map.ax, box.map.ay), Offset(key.x, key.y),
                z: key.z)
            : box,
        by);
    if (step == null) return true;
    final was = box.currentTransform;
    final other = otherEnd(keys, index);
    var now = was;
    for (final k in [key, if (other != null) other]) {
      now = transformWithMotionKey(
          now, k, Offset(key.x + step.$1, key.y + step.$2),
          z: deep ? key.z + step.$3 : null, across: keys);
    }
    _writePath(box, was, now);
    return true;
  }

  List<LayerBox> get _selected {
    final ids = widget.uiState.selectedLayerIds;
    if (ids.isEmpty) return const [];
    return [
      for (final box in widget.boxes)
        if (ids.contains(box.id) || box.isClip) box
    ];
  }

  /// The boxes to **outline**: the selected layers, plus any layer a picked
  /// property row belongs to.
  ///
  /// Picking a property is saying which layer is being worked on, so the
  /// picture should say so too. Drawing only: what can be *dragged* stays the
  /// layer selection proper, so an outline never turns into a handle nobody
  /// asked for.
  List<LayerBox> get _outlined {
    final ids = widget.uiState.outlinedLayerIds;
    if (ids.isEmpty) return const [];
    return [
      for (final box in widget.boxes)
        if (ids.contains(box.id.toString()) || box.isClip) box
    ];
  }

  /// The boxes whose points may be aimed at: the selected layers, plus the
  /// layer owning a mask or shape whose Path row is picked. Picking that row is
  /// saying "this is the shape I am editing", so its points become reachable
  /// without having to click the layer first.
  List<LayerBox> get _editablePointBoxes {
    final owner = _pathBeingEdited?.$1;
    final editable = _selected.where(_pathsVisible);
    if (owner == null) return editable.toList();
    final out = [...editable];
    if (!out.any((b) => b.id == owner)) {
      for (final box in widget.boxes) {
        if (box.id == owner && _pathsVisible(box)) out.add(box);
      }
    }
    return out;
  }

  bool _pathsVisible(LayerBox box) => switch (_focus(box)) {
    _ViewerFocus.path || _ViewerFocus.both => true,
    _ => false,
  };

  (UuidValue, UuidValue)? get _pathBeingEdited {
    final paths = widget.uiState.selectedProperties.value;
    if (paths.isEmpty) return null;
    final artwork = widget.boxes
        .where((box) => box.placement != null).firstOrNull?.placement;
    return pathBeingEdited(artwork?.editTarget.toLayerPaths(paths) ?? paths, boxes: widget.boxes);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // The layer whose Path row is picked shows its path, not its box, until
    // another row is picked.
    final selected = [for (final box in _boxedSelection) _live(box)];
    final outlined = [for (final box in _outlined) _live(box)];
    final boxed = [for (final box in outlined) if (_showsBox(box)) box];
    final frame = _pointsFrame;
    if (frame == null && _turnBox != null) _turnBox = null;
    final chosen = widget.uiState.selectedLayerIds;
    if (!setEquals(chosen, _pickedAmong)) {
      _pickedAmong = chosen;
      _pickedKey = null;
    }
    if (!_motionBoxes.any((box) => box.id == _hotLine?.box.id)) {
      _hotLine = null;
    }
    final boxMap = _boxMap();
    final handled = [
      for (final box in selected)
        if (box.scalable) box
    ];
    final dragged = _move;
    final move = _drag == _GizmoDrag.move ? dragged : null;
    final sets =
        _drag == _GizmoDrag.move ? const <Handles3d>[] : _setsOf(selected);
    final held = _set;
    final part = _part;

    final painter = CustomPaint(
      key: const ValueKey('viewer-gizmo'),
      painter: _GizmoPainter(
        selected: widget.showControls && !_sweepHeld ? boxed : const [],
        motionPaths:
            widget.showMotionPaths && !_sweepHeld
                ? [for (final box in outlined) if (_showsMotion(box)) box]
                : const [],
        keyInHand: _drag == _GizmoDrag.motionKey &&
                _acting != null &&
                _motionKey != null
            ? (layer: _acting!.id, index: _motionKey!, side: _motionSide)
            : switch (_picked) {
                (final box, final index) => (
                    layer: box.id,
                    index: index,
                    side: null
                  ),
                null => null,
              },
        addsAt: _drag == _GizmoDrag.none && _selectionTool
            ? _hotLine?.at
            : null,
        hover: widget.showControls &&
                _hover != null &&
                _selectionTool &&
                !_sweepHeld
            ? _hoverBox()
            : null,
        handlesFor: widget.showControls && _selectionTool && !_sweepHeld ? handled : const [],
        maskedBoxes: widget.showControls ? (_sweepHeld ? outlined : outlined.where(_pathsVisible).toList()) : const [],
        selectedPoints: _points,
        pointNudge: _drag == _GizmoDrag.points ? dragged.delta : Offset.zero,
        pointFrom: _origin,
        pathEdit: _drag == _GizmoDrag.handle ? _handleEdit() : null,
        boxEdit: boxMap == null
            ? null
            : (box) => pointsMapped(box, _points, boxMap),
        pointsBox: _sweepHeld
            ? null
            : boxMap == null
                ? frame
                : frame?.mapped(boxMap),
        pointsBoxColour: frame == null ? null : _pickedMaskColour(t.animated),
        everyPathOf: _sweepHeld
            ? [for (final box in _editablePointBoxes) _live(box)]
            : const [],
        maskInHand: _drag == _GizmoDrag.feather ? _featherNow() : null,
        onlyPath: _pathBeingEdited,
        anchors: widget.showControls && widget.showAnchors && !_sweepHeld
            ? [
                for (final box in selected)
                  if (box.map.inFront(box.map.ax, box.map.ay))
                    box.anchorScreen +
                      (box.map.projected
                          ? Offset.zero
                          : move?.delta ?? Offset.zero),
              ]
            : const [],
        moved: move?.delta ?? Offset.zero,
        // What the move has caught, across the picture. The accent, as a
        // guide is: §3.2 lets a guide be the one saturated mark over the
        // picture, and this is the same kind of line.
        snapX: dragged.x,
        snapY: dragged.y,
        picture: widget.picture,
        snapLine: t.accent,
        // `animated`, not `accent` (§3.1): the closed list gives that
        // colour to "this is selected or in hand", and **selected gizmo
        // handles** are named in it. The approved drawing agrees — the box
        // round the picture's selected layer and the mark on its anchor are
        // both drawn in the amber, not the clay — and §3.2 bans the accent
        // inside the Viewer's neutrality zone in the first place.
        accent: t.animated,
        hairline: t.hairlineStrong,
        surface: t.surface0,
        handles3d: sets,
        hot3d: _drag == _GizmoDrag.none ? _hot3d : null,
        held3d: held != null && part != null ? (held.props.first, part) : null,
        neutral: t.textPrimary,
        driven: t.port.number,
        readout: switch (_drag) {
          _GizmoDrag.axis3d => _readout3d(),
          _GizmoDrag.motionKey when _set != null => _readoutKey(),
          _GizmoDrag.move when _onScreen => _readoutAcross(),
          _ => const [],
        },
        pointer: _pointer,
        readoutStyle: t.small.copyWith(color: t.textPrimary),
        plate: t.m,
      ),
    );

    // The Hand tool never edits: its boxes are a read-out, and the drag under
    // them belongs to the panel, which pans the picture with it.
    if (!_selectionTool && !_vertexTool && !_penOnPath) {
      return Positioned.fill(child: IgnorePointer(child: painter));
    }

    return Positioned.fill(
      child: MouseRegion(
        cursor: _driven3d
            ? SystemMouseCursors.forbidden
            : _hotLine != null && _selectionTool
                ? SystemMouseCursors.copy
                : MouseCursor.defer,
        onHover: _onHover,
        onExit: (_) {
          if (_hotLine != null) setState(() => _hotLine = null);
          _setHover(null);
        },
        child: Listener(
          onPointerDown: (event) => _downAt = event.localPosition,
          onPointerCancel: (_) => _marquee.cancel(),
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTapUp: _onTapUp,
            onSecondaryTapUp: _openMenu,
            onPanStart: _onPanStart,
            onPanUpdate: _onPanUpdate,
            onPanEnd: (_) => _onPanEnd(),
            onPanCancel: _onPanCancel,
            child: Stack(fit: StackFit.expand, children: [
              painter,
              MarqueeOverlay(box: _marquee.box),
            ]),
          ),
        ),
      ),
    );
  }

  /// [box] as the gesture in flight would have it.
  ///
  /// The picture underneath is previewed at the value being dragged towards
  /// while the document still holds the old one, so a box built from the
  /// document lags the picture and only catches up on release. The Rotation
  /// tool's turn arrives on [LumitUiState.liveRotations] from another layer of
  /// the Viewer's stack.
  LayerBox _live(LayerBox box) {
    // A move seen through a camera is drawn where it puts the layer, not slid
    // across the screen with the pointer.
    if (_drag == _GizmoDrag.move &&
        box.map.projected &&
        box.draggable &&
        !_riders.contains(box.id) &&
        widget.uiState.selectedLayerIds.contains(box.id)) {
      final (x, y, z) = _movedPosition(box);
      return box.pivotedAt(Offset(box.map.ax, box.map.ay), Offset(x, y), z: z);
    }
    if (_drag == _GizmoDrag.scale) {
      for (final (held, sx, sy) in _scales()) {
        if (held.id == box.id) return box.scaledTo(sx, sy);
      }
    }
    if (_drag == _GizmoDrag.rotate) {
      for (final (held, degrees) in _turns()) {
        if (held.id == box.id) return box.turnedTo(degrees);
      }
    }
    if (_acting?.id == box.id) {
      switch (_drag) {
        case _GizmoDrag.anchor:
          final anchor = _anchorNow();
          if (anchor != null) {
            final (:position, :z) = panBehindFor(box, anchor);
            return box.pivotedAt(anchor, position, z: z);
          }
        case _GizmoDrag.motionKey:
          final (path, tf, edit) =
              (_acting!.motionPath, box.transform, _motionEdit());
          if (path != null && tf != null && edit != null) {
            final moved = edit.$2(tf);
            final live =
                motionPathWith(path, moved, widget.uiState.model.heldFps);
            final frames = live.samples.length ~/ 2;
            final on = box.copyWith(motionPath: live);
            if (frames == 0) return on;
            final own =
                ownFrameOf(box.layer, widget.uiState.playheadFrame.value)
                    .clamp(live.firstFrame, live.firstFrame + frames - 1)
                    .toDouble();
            final (x, y, z) = motionPointAt(live, own)!;
            return on.pivotedAt(
                Offset(box.map.ax, box.map.ay), Offset(x, y), z: z);
          }
        default:
          break;
      }
    }
    final degrees = widget.uiState.liveRotations.value[box.id];
    return degrees == null ? box : box.turnedTo(degrees);
  }

  LayerBox? _hoverBox() {
    for (final box in widget.boxes) {
      if (box.id == _hover && _showsBox(box)) return box;
    }
    return null;
  }

  final _marquee = MarqueeDrag<Object>();
  Iterable<Object> Function(Rect)? _marqueeHits;

  // --- Snapping (docs/07 §2.2 item 6) ---------------------------------------
  //
  // The drag the *layer* takes, as against the travel the pointer asked for:
  // with the magnet on, the selection's box reaches for the guides — and for
  // the grid, while Snap to grid is ticked — in the Timeline magnet's own
  // grammar, measured in screen pixels so the magnification is the precision
  // control (`viewer_snap.dart`).
  //
  // **What caught it is drawn for as long as it holds.** A guide is a line on
  // the screen the whole time, so a layer arriving on one shows itself. A line
  // of the grid with the grid switched off, the frame's own edge and its
  // middle are not: nothing is there until something lands on it, which is
  // the Timeline's reason for marking its target, and it holds here too.

  /// The whole selection's box on screen, or null when nothing draggable is
  /// selected. Corners rather than sides, because a turned layer's box is a
  /// turned quad and what lines up with a guide is its extent.
  Rect? _selectionRect() => _rectOf(_boxedSelection.where((box) => box.draggable));

  Rect? _rectOf(Iterable<LayerBox> boxes) {
    var left = double.infinity;
    var top = double.infinity;
    var right = double.negativeInfinity;
    var bottom = double.negativeInfinity;
    var any = false;
    for (final box in boxes) {
      for (final corner in box.corners) {
        if (!corner.dx.isFinite || !corner.dy.isFinite) continue;
        any = true;
        left = math.min(left, corner.dx);
        top = math.min(top, corner.dy);
        right = math.max(right, corner.dx);
        bottom = math.max(bottom, corner.dy);
      }
    }
    return any ? Rect.fromLTRB(left, top, right, bottom) : null;
  }

  /// The boxes of the layers a drag can land on: the ones in the picture now,
  /// less what is being dragged, and less a locked layer or a guide layer.
  List<Rect> _snapBoxes() {
    final ui = widget.uiState;
    if (!ui.tools.snapToLayers) return const [];
    final dragged = {
      ...ui.selectedLayerIds,
      if (_drag != _GizmoDrag.move)
        for (final box in _editablePointBoxes) box.id,
    };
    final byId = {
      for (final e in ui.model.heldLayers) e.layer.internallayerId: e
    };
    return [
      for (final box in widget.boxes)
        if (!box.marker && !dragged.contains(box.id))
          if (byId[box.id] case final entry?
              when !entry.info.switches.locked &&
                  !entry.info.switches.guide &&
                  ui.covers(entry))
            if (_rectOf([box]) case final rect?) rect,
    ];
  }

  /// The travel the move actually uses, and the lines that took it: the
  /// pointer's own, kept to the axis it has gone furthest along while Shift is
  /// held, then pulled onto the nearest line within the magnet's reach.
  ({Offset delta, double? x, double? y}) get _move {
    final points = _drag == _GizmoDrag.points || _drag == _GizmoDrag.movePoints;
    if (_drag != _GizmoDrag.move && !points) {
      return (delta: _delta, x: null, y: null);
    }
    // Shift is the same lock it is on the anchor: one screen axis. As it
    // stood when the pointer last moved, which is the move that was drawn:
    // read as the button comes up, letting go of Shift a moment before the
    // mouse dropped the layer off the axis it had been shown on.
    final locked = _axisLocked;
    final delta = locked ? constrainToAxis(_delta) : _delta;
    final free = (delta: delta, x: null, y: null);
    if (delta == Offset.zero) return free;
    final tools = widget.uiState.tools;
    if (!tools.snapping ||
        snapSuspended(
            controlPressed: ctrlHeld())) {
      return free;
    }
    final picked = <Offset>[];
    final still = <Rect>[];
    if (points) {
      for (final box in _editablePointBoxes) {
        for (final p in pathPointsOf(box, only: _pathBeingEdited)) {
          if (_points.contains(p.key)) {
            picked.add(p.at);
          } else {
            still.add(p.at & Size.zero);
          }
        }
      }
    }
    final rect = _selectionRect();
    if (points ? picked.isEmpty : rect == null) return free;
    final boxes = [..._snapBoxes(), ...still];
    List<double> targets(bool vertical) => viewerSnapTargets(
          guides: widget.uiState.visibleGuides,
          vertical: vertical,
          picture: widget.picture,
          compSize: widget.compSize,
          grid: tools.snapToGrid,
          divisions: ViewerOverlayPainter.divisions,
          boxes: boxes,
        );
    return snapViewerDrag(
      box: rect ?? Rect.zero,
      points: points ? picked : null,
      delta: delta,
      // The axis Shift is holding reaches for nothing, or the magnet would
      // pull the layer off the line it is being kept to.
      verticals: locked && delta.dx == 0 ? const [] : targets(true),
      horizontals: locked && delta.dy == 0 ? const [] : targets(false),
    );
  }

  Offset get _moveDelta => _move.delta;

  void _setHover(UuidValue? id) {
    if (_hover == id) return;
    setState(() => _hover = id);
  }

  /// Track what a click would select. Only the layers that are *not* already
  /// selected highlight: a box already drawn in the accent needs no second
  /// mark, and highlighting it would read as a second state.
  void _onHover(PointerHoverEvent event) {
    if (_drag != _GizmoDrag.none) return;
    final hot = _pick3d(event.localPosition);
    // The scale knobs write Scale, so they still move a set whose place an
    // expression drives.
    final driven = hot != null &&
        hot.$1.driven &&
        hot.$2.kind != GizmoKind.scale &&
        hot.$2.kind != GizmoKind.ring;
    final named = hot == null || driven ? null : (hot.$1.props.first, hot.$2);
    if (named != _hot3d || driven != _driven3d) {
      setState(() {
        _hot3d = named;
        _driven3d = driven;
      });
    }
    _rest?.cancel();
    final at = event.localPosition;
    final line = hot != null ? null : _lineAt(at);
    if (line?.at != _hotLine?.at) setState(() => _hotLine = line);
    if (hot != null || line != null) return _setHover(null);
    final ids = widget.uiState.selectedLayerIds;
    void show(LayerBox? hit) =>
        _setHover(hit == null || ids.contains(hit.id) ? null : hit.id);
    // A model's box promises nothing on the move. Once the pointer rests,
    // the click's own test says whether it is the model or what is behind.
    if (widget.boxes.any((box) => box.cube != null && box.contains(at))) {
      _setHover(null);
      _rest = Timer(const Duration(milliseconds: 80), () {
        if (mounted) show(layerAtPoint(widget.boxes, at, exact: true));
      });
      return;
    }
    show(layerAtPoint(widget.boxes, at));
  }

  void _onTapUp(TapUpDetails details) {
    if (_refreshSweep()) return _sweepClick(details.localPosition);
    if (widget.showMotionPaths && _selectionTool) {
      if (motionGripAt(_motionBoxes, details.localPosition)
          case (:final box, :final index, side: null)) {
        return _pickKey(box, box.motionPath!.keys[index]);
      }
    }
    if (_pick3d(details.localPosition) != null) return;
    if (_lineAt(details.localPosition) case final spot?) return _addKey(spot);
    if (_pickedKey != null) setState(() => _pickedKey = null);
    if (_turnBox != null) setState(() => _turnBox = null);
    final shift = HardwareKeyboard.instance.isShiftPressed;
    if (widget.showControls &&
        (_vertexTool || _convertChord || _penOnPath) &&
        _vertexToolTap(details.localPosition)) {
      return;
    }
    if (widget.showControls &&
        pathHandleAt(_editablePointBoxes, details.localPosition, _points,
                only: _pathBeingEdited) !=
            null) {
      return;
    }
    // A mask point first: it sits on top of the layer it belongs to, and a
    // click on it means the point rather than the layer.
    final point = widget.showControls
        ? pathPointAt(_editablePointBoxes, details.localPosition,
            only: _pathBeingEdited)
        : null;
    if (point != null) {
      setState(() {
        if (!shift) {
          _points
            ..clear()
            ..add(point.key);
        } else if (!_points.remove(point.key)) {
          _points.add(point.key);
        }
      });
      return;
    }
    if (_penOnPath) return;

    final hit = layerAtPoint(widget.boxes, details.localPosition, exact: true);
    if (hit == null) {
      if (!shift) {
        setState(_points.clear);
        widget.uiState.clearSelection();
      }
      return;
    }
    if (hit.isClip) {
      if (!shift) _focusTransforms();
      if (_taps.tap(at: details.localPosition, slop: kDoubleTapSlop)) {
        _open(hit, details.localPosition);
      }
      return;
    }
    if (shift) {
      widget.uiState.toggleSelected(hit.layer);
      if (_boxedSelection.isNotEmpty) _focusTransforms();
    } else {
      widget.uiState.setSelection([hit.layer]);
      _focusTransforms();
      widget.uiState.revealRowRequest.value =
          (layer: hit.id, open: const [], row: null);
      if (_taps.tap(at: details.localPosition, slop: kDoubleTapSlop)) {
        _open(hit, details.localPosition);
      }
    }
    _setHover(null);
  }

  /// Make [clip] the clip Effect controls shows. The Cut timeline picks it
  /// too where it is on show. Another layer picked lets the clip go, so the
  /// panel follows the pick again.
  void _pickCopyClip(LumitUiState ui, LayerReference layer, UuidValue clip) {
    ui.selectTimelineClip(layer, clip);
  }

  /// A double-click opens what the layer holds: a text layer's words, for
  /// typing, as a click with the Type tool does, and a precomp layer's
  /// composition, as its bar in the Timeline does. No other kind has anything
  /// to open.
  void _open(LayerBox hit, Offset at) {
    final ui = widget.uiState;
    BridgeLayerKind? kind;
    BridgeLayerInfo? info;
    for (final entry in ui.model.heldLayers) {
      if (entry.layer.internallayerId == hit.id) {
        kind = entry.info.kind;
        info = entry.info;
      }
    }
    // A copy of a graphics template with words to type: the cursor goes to
    // its first text box in Effect controls. A Sequence layer answers for
    // the clip under the playhead, which becomes the picked clip.
    if (kind == BridgeLayerKind.precomp && copyHasWords(info?.copy)) {
      focusCopyWords(ui, hit.layer);
      return;
    }
    if (kind == BridgeLayerKind.sequence && info != null) {
      final frame = ui.frameOn(hit.layer);
      for (final clip in info.clips) {
        if (clip.angle != null || !copyHasWords(clip.copy)) continue;
        if (frame < clip.startFrame || frame >= clip.endFrame) continue;
        _pickCopyClip(ui, hit.layer, clip.id);
        focusCopyWords(ui, hit.layer, clip: clip.id);
        return;
      }
    }
    if (kind == BridgeLayerKind.text || hit.placement?.isText == true) {
      // The Type layer of this view takes the request as the tool arms. If
      // nothing took it by the end of the frame it is dropped, so it cannot
      // open an edit the next time the tool is picked up.
      viewerTypeEditRequest = (view: widget.viewId, layer: hit.layer, at: at);
      WidgetsBinding.instance
          .addPostFrameCallback((_) => viewerTypeEditRequest = null);
      ui.tools.select(ToolMode.typeHorizontal);
    } else if (kind == BridgeLayerKind.model) {
      if (modelPartAt(hit, at) case final part?) {
        ui.requestRevealProperty(hit.id, 'reveal.part/$part');
      }
    } else if (kind == BridgeLayerKind.precomp) {
      try {
        if (hit.layer.getSourceItem()
            case ItemReference_Composition(:final field0)) {
          ui.openNestedComp(hit.layer, field0);
        }
      } catch (_) {
      }
    }
  }

  void _openMenu(TapUpDetails details) {
    final ui = widget.uiState;
    // The press moved a 3D viewport's view, so it was no click.
    if (ui.viewerNavigated) return;
    final at = details.localPosition;
    if (widget.showControls && _pathMenu(details)) return;
    if (widget.showMotionPaths) {
      if (motionGripAt(_motionBoxes, at)
          case (:final box, :final index, side: null)) {
        _motionKeyMenu(box, index, details.globalPosition);
        return;
      }
    }
    if (widget.showControls && _pick3d(at) != null) {
      _axesMenu(details.globalPosition);
      return;
    }
    final under = [
      for (final box in widget.boxes)
        if (box.shown && box.contains(at)) box
    ];
    // The layer on top is the one the click is about, and the menu acts on the
    // selection, so it joins it unless it's in it already.
    final top = layerAtPoint(widget.boxes, at, exact: true);
    if (top != null && !top.isClip && !ui.selectedLayerIds.contains(top.id)) {
      ui.setSelection([top.layer]);
    }
    final names = {
      for (final entry in ui.model.heldLayers)
        entry.layer.internallayerId: shownLayerName(entry.info),
    };
    showViewerPictureMenu(
      context: context,
      ui: ui,
      host: widget.menus,
      at: details.globalPosition,
      stageAt: at,
      layerRows: (close) {
        final picked = ui.selectedLayerIds;
        return [
          if (top?.isClip != true && (top != null || picked.isNotEmpty))
            SubmenuRow(
              key: const ValueKey('viewer-menu-layer'),
              closeParent: close,
              submenu: (dismiss) => viewerLayerFlyout(
                  context, dismiss, top?.id ?? picked.first, details.globalPosition),
              child: MenuLabel(
                  top == null ? l10n.menuLayer : names[top.id] ?? l10n.menuLayer),
            ),
          if (under.length > 1)
            viewerSub(
              l10n.viewerMenuSelect,
              close,
              (dismiss) => [
                for (final box in under.where((box) => !box.isClip))
                  viewerRow(names[box.id] ?? '',
                      () => ui.setSelection([box.layer]), dismiss,
                      id: 'viewer-select-${box.id}',
                      ticked: ui.selectedLayerIds.contains(box.id)),
              ],
              id: 'viewer-menu-select',
            ),
          if (picked.isNotEmpty)
            viewerSub(
              l10n.viewerMenuAlign,
              close,
              (dismiss) => [
                for (final to in _Align.values)
                  viewerRow(to.title, () => _align(to.x, to.y), dismiss,
                      id: 'viewer-align-${to.name}'),
                const MenuDivider(),
                viewerSub(
                  l10n.alignSelection,
                  dismiss,
                  (inner) => [
                    for (final to in _Align.values)
                      viewerRow(
                          to.title,
                          _arrangeable.length < 2
                              ? null
                              : () => _alignSelection(to.x, to.y),
                          inner,
                          id: 'viewer-align-selection-${to.name}'),
                  ],
                  id: 'viewer-align-selection',
                ),
                viewerRow(
                    l10n.alignDistributeAcross,
                    _arrangeable.length < 3
                        ? null
                        : () => _distribute(Axis.horizontal),
                    dismiss,
                    id: 'viewer-distribute-across'),
                viewerRow(
                    l10n.alignDistributeDown,
                    _arrangeable.length < 3
                        ? null
                        : () => _distribute(Axis.vertical),
                    dismiss,
                    id: 'viewer-distribute-down'),
              ],
              id: 'viewer-menu-align',
            ),
        ];
      },
    );
  }

  /// A path's own menu, when the pointer is on one of its points or its line.
  /// A point that isn't selected becomes the selection, and one that is keeps
  /// the others with it, so a row acts on all of them.
  bool _pathMenu(TapUpDetails details) {
    final boxes = _editablePointBoxes;
    final only = _pathBeingEdited;
    final at = details.localPosition;
    final point = pathPointAt(boxes, at, only: only);
    final edge = point == null ? pathEdgeAt(boxes, at, only: only) : null;
    final box = point?.box ?? edge?.box;
    final pathId = point?.pathId ?? edge?.path.id;
    if (box == null || pathId == null) return false;
    final path = pathsOf(box).where((p) => p.id == pathId).firstOrNull;
    if (path == null) return false;
    if (point != null && !_points.contains(point.key)) {
      setState(() => _points
        ..clear()
        ..add(point.key));
    }
    final mask = box.masks.where((m) => m.id == pathId).firstOrNull;
    final item = box.offeredItems.where((i) => i.id == pathId).firstOrNull;
    final keyed = (mask?.pathKeys.isNotEmpty ?? false) ||
        (item?.pathKeys.isNotEmpty ?? false);
    // A rectangle or a star is made from its numbers, and is always closed.
    final drawn = mask != null || item?.primitive == null;
    final v = point == null ? null : path.vertices[point.index];
    final smooth = v != null &&
        (handleOf(v, HandleSide.arriving).distance > 1e-9 ||
            handleOf(v, HandleSide.leaving).distance > 1e-9);
    final name = mask?.name ?? item?.name ?? '';
    showMenuAt<void>(
      context: context,
      position: details.globalPosition,
      rows: (closeWith) {
        void close() => closeWith(null);
        return [
          if (point != null) ...[
            viewerRow(l10n.viewerMenuDeletePoints(_points.length),
                _deletePoints, close,
                id: 'viewer-point-delete', action: 'edit.delete.selection'),
            viewerRow(l10n.viewerMenuPointCorner,
                smooth ? () => _convertPoints(false) : null, close,
                id: 'viewer-point-corner', ticked: !smooth),
            viewerRow(l10n.viewerMenuPointSmooth,
                smooth ? null : () => _convertPoints(true), close,
                id: 'viewer-point-smooth', ticked: smooth),
            viewerRow(
                l10n.viewerMenuFirstPoint,
                point.index == 0 || keyed || !path.closed
                    ? null
                    : () => _rewrite(box, path, mask, order: [
                          for (var i = 0; i < path.vertices.length; i++)
                            (point.index + i) % path.vertices.length
                        ]),
                close,
                id: 'viewer-point-first'),
          ] else if (edge != null)
            viewerRow(l10n.viewerMenuAddPoint, () {
              final first = edge.path.keyOf(edge.segment);
              _commitEdit((_) => (keyOf, vertices, closed) =>
                  keyOf(edge.segment) == first
                      ? verticesWithPointAdded(vertices, edge.segment, edge.t)
                      : null);
              setState(() => _points
                ..clear()
                ..add(edge.path.keyOf(edge.segment + 1)));
            }, close, id: 'viewer-path-add-point'),
          const MenuDivider(),
          viewerRow(
              l10n.viewerMenuSelectAllPoints,
              () => setState(() => _points
                ..clear()
                ..addAll([
                  for (var i = 0; i < path.vertices.length; i++) path.keyOf(i)
                ])),
              close,
              id: 'viewer-path-select-all'),
          if (drawn) ...[
            viewerRow(l10n.viewerMenuClosePath, () {
              try {
                _editLayer(box, (layer) => layer.setPathClosed(
                    id: box.member(layer, pathId), closed: !path.closed));
                _changed();
              } catch (_) {
              }
            }, close, id: 'viewer-path-close', ticked: path.closed),
            viewerRow(
                l10n.viewerMenuReversePath,
                keyed
                    ? null
                    : () => _rewrite(box, path, mask, order: [
                          for (var i = path.vertices.length - 1; i >= 0; i--) i
                        ], reversed: true),
                close,
                id: 'viewer-path-reverse'),
          ],
          const MenuDivider(),
          viewerRow(l10n.renameEllipsis, () async {
            final next = await askThemeName(context,
                title: l10n.rename, suggested: name, confirm: l10n.rename);
            if (next == null || next.trim().isEmpty) return;
            _renamePath(box, pathId, next.trim());
          }, close, id: 'viewer-path-rename'),
          viewerRow(mask != null ? l10n.deleteMask : l10n.deleteShape, () {
            _removePath(box, pathId);
            setState(_points.clear);
          }, close, id: 'viewer-path-delete'),
        ];
      },
    );
    return true;
  }

  /// [path] with its points in [order], [reversed] when it's to run the other
  /// way, so each point's handles swap ends. A mask's per-point widths follow
  /// their points.
  void _rewrite(LayerBox box, PathOnBox path, BridgeMask? mask,
      {required List<int> order, bool reversed = false}) {
    final vertices = [
      for (final i in order)
        reversed
            ? BridgeVertex(
                x: path.vertices[i].x,
                y: path.vertices[i].y,
                tanInX: path.vertices[i].tanOutX,
                tanInY: path.vertices[i].tanOutY,
                tanOutX: path.vertices[i].tanInX,
                tanOutY: path.vertices[i].tanInY,
              )
            : path.vertices[i]
    ];
    try {
      if (mask != null) {
        box.editMask(widget.uiState, mask.id, (layer, id) => layer.setMask(
          mask: maskWith(mask,
              id: id,
              vertices: vertices,
              vertexFeather: mask.vertexFeather.isEmpty
                  ? null
                  : [
                      for (final i in order)
                        mask.vertexFeather.elementAtOrNull(i) ?? mask.feather
                    ]),
          at: timeOfFrame(_compositionOf(box), _frameOf(box)),
        ));
        _changed();
      } else {
        final first = path.keyOf(0);
        _commitEdit((_) => (keyOf, was, closed) =>
            keyOf(0) == first ? vertices : null);
      }
    } catch (_) {
    }
    // The points have new numbers, so their names no longer mean them.
    setState(_points.clear);
  }

  void _renamePath(LayerBox box, UuidValue id, String name) {
    try {
      for (final mask in box.masks) {
        if (mask.id != id) continue;
        box.editMask(widget.uiState, id, (layer, actual) =>
            layer.setMask(mask: maskWith(mask, id: actual, name: name)));
      }
      if (box.offeredItems.any((i) => i.id == id)) {
        _editLayer(box, (layer) => box.writeShapes(layer, [
          for (final entry in box.shapeContents)
            if (entry.kind case BridgeShapeEntryKind_Item(field0: final item)
                when item.id == id)
              BridgeShapeEntry(
                  depth: entry.depth,
                  kind: BridgeShapeEntryKind.item(
                      shapeItemWith(item, name: name)))
            else
              entry,
        ]));
      }
      _changed();
    } catch (_) {
    }
  }

  void _removePath(LayerBox box, UuidValue id) {
    try {
      if (box.masks.any((m) => m.id == id)) {
        box.editMask(widget.uiState, id, (layer, actual) => layer.deleteMask(id: actual));
      } else {
        _editLayer(box,
            (layer) => box.writeShapes(layer, box.shapeContents.without(id)));
      }
      _changed();
    } catch (_) {
    }
  }

  void _convertPoints(bool smooth) {
    final points = _points;
    _commitEdit((_) => (keyOf, vertices, closed) {
          var out = vertices;
          var touched = false;
          for (var i = 0; i < vertices.length; i++) {
            if (!points.contains(keyOf(i))) continue;
            final v = vertices[i];
            final has = handleOf(v, HandleSide.arriving).distance > 1e-9 ||
                handleOf(v, HandleSide.leaving).distance > 1e-9;
            if (has == smooth) continue;
            out = verticesConverted(out, i, closed);
            touched = true;
          }
          return touched ? out : null;
        });
  }

  /// A key on a motion path: going to it and taking it away. Its easing is the
  /// key menu's, in the Timeline.
  void _motionKeyMenu(LayerBox box, int index, Offset at) {
    final keys = box.motionPath?.keys;
    final tf = box.transform;
    if (keys == null || tf == null) return;
    final key = keys[index];
    if (_selectionTool) _pickKey(box, key);
    final joined = endsJoined(keys);
    final whole = !box.isClip && box.transformEffect == null;
    BridgeTransform? endsJoinedAs(BridgeTransform was) =>
        transformWithEndsJoined(was, keys,
            (frame) => timeOfFrame(flatComp(_compositionOf(box)), frame));
    final joinedAs = endsJoinedAs(tf);
    void write(BridgeTransform? Function(BridgeTransform was) change) {
      final was = box.currentTransform;
      if (change(was) case final now?) _writePath(box, was, now);
    }

    showMenuAt<void>(
      context: context,
      position: at,
      rows: (closeWith) {
        void close() => closeWith(null);
        return [
          viewerRow(l10n.viewerMenuGoToKey,
              () => widget.uiState.scrubTo(compFrameOf(box.layer, key.frame,
                  near: widget.uiState.playheadFrame.value)), close,
              id: 'viewer-key-go'),
          if (box.map.projected)
            viewerRow(
                l10n.viewerMenuResetRotation,
                tf.rotationX is BridgeScalar_Expression ||
                        rollAt(tf, key).abs() < 1e-6
                    ? null
                    : () => write((was) => transformWithRoll(was, keys, key, 0)),
                close,
                id: 'viewer-key-reset'),
          const MenuDivider(),
          if (whole)
            viewerRow(
                l10n.transformCurvedPath,
                keys.length < 3
                    ? null
                    : () {
                        _editLayer(
                            box,
                            (layer) =>
                                layer.setCurvedPath(curved: !tf.curvedPath));
                        _changed();
                      },
                close,
                id: 'viewer-key-curved',
                ticked: tf.curvedPath),
          viewerRow(
              l10n.viewerMenuJoinEnds,
              joined || joinedAs != null
                  ? () {
                      _pickedKey = null;
                      write((was) => joined
                          ? transformWithoutKey(was, keys, keys.last)
                          : endsJoinedAs(was));
                    }
                  : null,
              close,
              id: 'viewer-key-join',
              ticked: joined),
          const MenuDivider(),
          viewerRow(l10n.deleteKey, () => _deleteMotionKey(box, key), close,
              id: 'viewer-key-delete'),
        ];
      },
    );
  }

  void _deleteMotionKey(LayerBox box, BridgeMotionKey key) {
    final was = box.currentTransform;
    _writePath(
        box, was, transformWithoutKey(was, box.motionPath!.keys, key));
  }

  void _axesMenu(Offset at) {
    final tools = widget.uiState.tools;
    final app = Provider.of<LumitState>(context, listen: false);
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (closeWith) {
        void close() => closeWith(null);
        return [
          for (final (axes, text) in [
            (GizmoAxes.local, l10n.tipLocalAxes),
            (GizmoAxes.world, l10n.tipWorldAxes),
            (GizmoAxes.view, l10n.tipViewAxes),
          ])
            viewerRow(text, () => tools.axes = axes, close,
                id: 'viewer-axes-${axes.name}', ticked: tools.axes == axes),
          const MenuDivider(),
          SubmenuRow(
            key: const ValueKey('viewer-axes-transform'),
            closeParent: close,
            submenu: (dismiss) =>
                menuEntriesFlyout(transformRows(app, widget.uiState), dismiss),
            child: MenuLabel(l10n.menuTransform),
          ),
        ];
      },
    );
  }

  /// The selected layers that can be lined up: a box to line up, and a
  /// Position no expression drives. A keyed one takes a key at the playhead.
  List<LayerBox> get _arrangeable => [
        for (final box in _selected)
          if (!box.marker &&
              box.transform?.positionX is! BridgeScalar_Expression &&
              box.transform?.positionY is! BridgeScalar_Expression &&
              _rectOf([box]) != null)
            box
      ];

  /// Move each of [boxes] by what [wanted] asks of its box on screen, as one
  /// undo step. Seen through a camera a move also changes how big the box
  /// looks, so a few steps close in on the edge rather than landing near it.
  void _moveBoxes(List<LayerBox> boxes, Offset Function(Rect rect) wanted) {
    final moves = <LayerBox, Offset>{};
    for (final box in boxes) {
      var (px, py) = (box.map.px, box.map.py);
      for (var i = 0; i < (box.map.projected ? 4 : 1); i++) {
        final moved = i == 0
            ? box
            : box.pivotedAt(Offset(box.map.ax, box.map.ay), Offset(px, py));
        final rect = _rectOf([moved]);
        if (rect == null) break;
        final step = moved.map.positionStep(wanted(rect) / box.map.viewScale);
        px += step.dx;
        py += step.dy;
      }
      moves[box] = Offset(px, py);
    }
    _placeAll(moves);
  }

  void _placeAll(Map<LayerBox, Offset> to) {
    Vec3 inComp(LayerBox box) {
      final m = box.map, at = to[box]!;
      if (m.projected) return parentToComp(m, (at.dx - m.px, at.dy - m.py, 0));
      final d = (m.parentToScreen(at.dx, at.dy) - m.parentToScreen(m.px, m.py)) /
          m.viewScale;
      return (d.dx, d.dy, 0);
    }

    final boxOf = {for (final box in to.keys) box.id: box};
    final parentOf = {
      for (final entry in widget.uiState.model.heldLayers)
        entry.layer.internallayerId: entry.info.parent
    };
    LayerBox? carrier(LayerBox box) {
      final seen = {box.id};
      for (var up = parentOf[box.id];
          up != null && seen.add(up);
          up = parentOf[up]) {
        if (boxOf[up] case final found?) return found;
      }
      return null;
    }

    final moves = <(LayerBox, double, double, double?)>[];
    for (final MapEntry(key: box, value: at) in to.entries) {
      final m = box.map;
      var (dx, dy, dz) = (at.dx - m.px, at.dy - m.py, 0.0);
      if (carrier(box) case final up?) {
        final (own, ride) = (inComp(box), inComp(up));
        final d = (own.$1 - ride.$1, own.$2 - ride.$2, own.$3 - ride.$3);
        if (m.projected) {
          (dx, dy, dz) = compToParent(m, d) ?? (0, 0, 0);
        } else {
          final step = m.positionStep(Offset(d.$1, d.$2));
          (dx, dy) = (step.dx, step.dy);
        }
      }
      // A layer already where it is wanted makes no undo step.
      if (dx.abs() > 1e-6 || dy.abs() > 1e-6 || dz.abs() > 1e-6) {
        moves.add((
          box,
          m.px + dx,
          m.py + dy,
          dz.abs() > 1e-6 ? m.depth!.z + dz : null
        ));
      }
    }
    _place(moves);
  }

  /// The Ctrl+Shift+T box: the layer it was put up on, whose terms it is laid
  /// out in, and how far its sides are turned from that layer's x axis. The
  /// box itself is worked out from the picked points each time it is needed
  /// ([_pointsFrame]), so it never goes stale.
  ({UuidValue layer, double angle})? _turnBox;

  double _turnAngle = 0;

  int? _boxHandle;

  List<Offset>? _boxPointsAt;

  /// Ctrl+Shift+T: put the box up round two or more picked path points, or
  /// take it down. With a Path row picked and fewer than two of its points
  /// picked, it goes round the whole path.
  void _onPointsTurnRequest() {
    if (!mounted || !_activeView || !_selectionTool) return;
    if (_turnBox != null && _pointsFrame != null) {
      setState(() => _turnBox = null);
      return;
    }
    final only = _pathBeingEdited;
    final boxes = _editablePointBoxes;
    if (only != null && _points.length < 2) {
      _points
        ..clear()
        ..addAll([
          for (final box in boxes)
            if (box.id == only.$1)
              for (final p in pathPointsOf(box, only: only))
                if (p.pathId == only.$2) p.key,
        ]);
    }
    final owner = _pointsOwner(null);
    if (owner == null ||
        pickedPointsFrame(boxes, _points, owner, 0) == null) {
      return;
    }
    setState(() {
      _turnBox = (layer: owner.id, angle: 0);
      _turnAngle = 0;
      _boxPointsAt = null;
    });
  }

  LayerBox? _pointsOwner(UuidValue? id) {
    LayerBox? first;
    for (final box in _editablePointBoxes) {
      if (!pathPointsOf(box).any((p) => _points.contains(p.key))) {
        continue;
      }
      if (box.id == id) return box;
      first ??= box;
    }
    return first;
  }

  void _changedLook() => setState(() {});

  Color? _pickedMaskColour(Color unset) {
    final owners = {
      for (final box in _editablePointBoxes)
        for (final p in pathPointsOf(box))
          if (_points.contains(p.key))
            box.masks.where((m) => m.id == p.pathId).firstOrNull,
    };
    final only = owners.length == 1 ? owners.first : null;
    return only == null ? null : maskColour(only, unset);
  }

  PointsFrame? get _pointsFrame {
    final turn = _turnBox;
    if (turn == null) return null;
    final owner = _pointsOwner(turn.layer);
    if (owner == null) return null;
    final angle = _boxAngle(owner);
    return pickedPointsFrame(_editablePointBoxes, _points, owner, angle);
  }

  List<Offset> _pickedIn(LayerBox owner, [Offset Function(Offset)? map]) => [
        for (final box in _editablePointBoxes)
          for (final p in pathPointsOf(box))
            if (_points.contains(p.key))
              owner.map.layerOf(map == null ? p.at : map(p.at)),
      ];

  double _boxAngle(LayerBox owner) {
    final turn = _turnBox;
    if (turn == null || owner.id != turn.layer) return 0;
    final left = _boxPointsAt;
    if (left == null) return turn.angle;
    final now = _pickedIn(owner);
    if (now.length != left.length) return 0;
    for (var i = 0; i < now.length; i++) {
      if ((now[i] - now[0] - (left[i] - left[0])).distance > 0.05) return 0;
    }
    return turn.angle;
  }

  Offset? _turnCentre() => _pointsFrame?.centre;

  /// The turn the drag round the box makes, radians clockwise on screen. Shift
  /// holds the whole turn to steps of 15°.
  double _turnNow() {
    final c = _turnCentre();
    if (c == null || _drag != _GizmoDrag.turnPoints) return 0;
    final from = _origin - c, to = _pointer - c;
    if (from.distance < 1 || to.distance < 1) return 0;
    var d = to.direction - from.direction;
    if (d > math.pi) d -= 2 * math.pi;
    if (d < -math.pi) d += 2 * math.pi;
    if (HardwareKeyboard.instance.isShiftPressed) {
      const step = math.pi / 12;
      d = ((_turnAngle + d) / step).roundToDouble() * step - _turnAngle;
    }
    return d;
  }

  Offset Function(Offset)? _boxMap() {
    final frame = _pointsFrame;
    if (frame == null) return null;
    switch (_drag) {
      case _GizmoDrag.turnPoints:
        return turnedOnScreen(frame.centre, _turnNow());
      case _GizmoDrag.scalePoints:
        final handle = _boxHandle;
        if (handle == null) return null;
        final keys = HardwareKeyboard.instance;
        return pointsScaled(frame, handle, _origin, _pointer,
            uniform: keys.isShiftPressed, fromCentre: keys.isAltPressed);
      case _GizmoDrag.movePoints:
        final d = _move.delta;
        return (p) => p + d;
      default:
        return null;
    }
  }

  void _commitBoxDrag() {
    final frame = _pointsFrame;
    final map = _boxMap();
    final drag = _drag;
    _boxHandle = null;
    if (frame == null || map == null || _pointer == _origin) return;
    final angle = drag == _GizmoDrag.turnPoints ? _turnNow() : 0.0;
    if (drag == _GizmoDrag.turnPoints && angle == 0) return;
    final turn = _turnBox!;
    final owner = _pointsOwner(turn.layer);
    if (owner == null) return;
    final was = _boxAngle(owner);
    final left = _pickedIn(owner, map);
    _commitEdit((box) => pointsMapped(box, _points, map));
    setState(() {
      _boxPointsAt = left;
      _turnBox = (
        layer: owner.id,
        angle: was + (frame.mirrored ? -angle : angle),
      );
      if (was != turn.angle || owner.id != turn.layer) _turnAngle = 0;
      _turnAngle += angle;
    });
  }

  /// Move each selected layer so a point of its box meets the same point of
  /// the composition, [x] and [y] from 0 to 1 across and down, null for an
  /// axis left alone. The box is the one the outline draws, so what lines up
  /// is what is seen.
  void _align(double? x, double? y) {
    final frame = widget.picture;
    _moveBoxes(
      _arrangeable,
      (r) => Offset(
        x == null ? 0 : frame.left + (frame.width - r.width) * x - r.left,
        y == null ? 0 : frame.top + (frame.height - r.height) * y - r.top,
      ),
    );
  }

  /// Bring the same point of each selected layer's box together, on the box
  /// round them all, or on the first picked layer's when Settings says so.
  void _alignSelection(double? x, double? y) {
    final boxes = _arrangeable;
    if (boxes.length < 2) return;
    final ui = widget.uiState;
    final first = ui.workspace.interface.alignToFirstPicked
        ? boxes
            .where((b) =>
                b.id == ui.selectedLayers.value.firstOrNull?.internallayerId)
            .firstOrNull
        : null;
    final around = _rectOf(first == null ? boxes : [first])!;
    _moveBoxes(
      boxes,
      (r) => Offset(
        x == null ? 0 : around.left + (around.width - r.width) * x - r.left,
        y == null ? 0 : around.top + (around.height - r.height) * y - r.top,
      ),
    );
  }

  /// Space the selected layers' middles evenly between the two outermost, or
  /// the point [by] of each box, 0 to 1, or with [gaps] or Shift held the gaps
  /// between their boxes.
  void _distribute(Axis axis, {double by = 0.5, bool gaps = false}) {
    final boxes = _arrangeable;
    if (boxes.length < 3) return;
    final across = axis == Axis.horizontal;
    double middle(Rect r) =>
        across ? r.left + r.width * by : r.top + r.height * by;
    double extent(Rect r) => across ? r.width : r.height;
    final rects = {for (final box in boxes) box: _rectOf([box])!};
    final order = boxes.toList()
      ..sort((a, b) => middle(rects[a]!).compareTo(middle(rects[b]!)));
    final wanted = <LayerBox, double>{};
    final (first, last) = (rects[order.first]!, rects[order.last]!);
    if (gaps || HardwareKeyboard.instance.isShiftPressed) {
      final near = across ? first.left : first.top;
      final far = across ? last.right : last.bottom;
      final used = rects.values.fold(0.0, (sum, r) => sum + extent(r));
      final gap = (far - near - used) / (order.length - 1);
      var at = near;
      for (final box in order) {
        final size = extent(rects[box]!);
        wanted[box] = at + size * by;
        at += size + gap;
      }
    } else {
      final step = (middle(last) - middle(first)) / (order.length - 1);
      for (var i = 0; i < order.length; i++) {
        wanted[order[i]] = middle(first) + step * i;
      }
    }
    final moves = <LayerBox, Offset>{};
    for (final box in order) {
      final shift = wanted[box]! - middle(rects[box]!);
      final step = box.map.positionStep(
          (across ? Offset(shift, 0) : Offset(0, shift)) /
              box.map.viewScale);
      moves[box] = Offset(box.map.px, box.map.py) + step;
    }
    _placeAll(moves);
  }

  /// A press in the Align panel's Selection grid. Only the active view answers.
  void _onArrangeRequest() {
    final request = widget.uiState.arrangeRequest.value;
    if (request == null || !mounted || !_activeView) return;
    if (request.distribute case final axis?) {
      _distribute(axis, by: request.by, gaps: request.gaps);
    } else {
      _alignSelection(request.x, request.y);
    }
  }

  /// A dot on the Align panel. Only the active view answers, or two Viewers
  /// would make two undo steps of one press.
  void _onAlignRequest() {
    final request = widget.uiState.alignRequest.value;
    if (request == null || !mounted || !_activeView) return;
    if (request.anchor) {
      _anchorTo(request.at);
    } else {
      _align(request.at.dx, request.at.dy);
    }
  }

  /// Move each selected layer's anchor to [at] of its box, 0 to 1 across and
  /// down, with Position making up the difference so the picture stays put.
  /// One undo step. A layer with a keyed anchor or Position is left alone,
  /// as the Anchor point tool leaves it.
  void _anchorTo(Offset at) {
    final boxes = [
      for (final box in _selected)
        if (!box.marker) box
    ];
    final ready = boxes
        .where((box) => !panBehindHitsKeys(box, deep: box.cube != null))
        .toList();
    final app = Provider.of<LumitState>(context, listen: false);
    if (ready.length < boxes.length) app.postNotice(l10n.anchorKeyedRefused);
    if (ready.isEmpty) return;
    asOneUndoStep(ready.length > 1 ? app.project : null, () {
      for (final box in ready) {
        try {
          final comp = _compositionOf(box);
          final frame = _frameOf(box);
          final (anchor, depth) = anchorIn(box, at);
          _editLayer(box, (layer) => setPannedBehind(widget.uiState,
              box.copyWith(layer: layer), anchor,
              comp: comp, frame: frame, depth: depth));
        } catch (_) {
        }
      }
    });
    _changed();
  }

  /// Write new Positions, in composition pixels: one op a layer for both axes,
  /// and the lot as one undo step. A move, a nudge and an align all land here.
  /// A z where one is given goes in the same op, and a keyed value takes a
  /// key at the playhead, as the 3D handles do.
  void _place(List<(LayerBox, double, double, double?)> moves) {
    if (moves.isEmpty) return;
    var landed = false;
    asOneUndoStep(
      // One layer is one op already, and needs no group round it.
      moves.length > 1
          ? Provider.of<LumitState>(context, listen: false).project
          : null,
      () {
        for (final (box, x, y, z) in moves) {
          // One op for both axes. x and y are separate properties in the
          // model, and writing them separately made one drag cost two undo
          // steps: Ctrl+Z put the layer back half way, along one axis, which
          // reads as the undo being broken rather than as two honest edits.
          try {
            BridgeScalar keyed(BridgeScalar? was, double v) =>
                viewerValue(widget.uiState, box.animationOwner, was ?? BridgeScalar.static_(v), v,
                    _compositionOf(box), _frameOf(box));
            final tf = box.transform;
            final deep =
                z != null && tf?.positionZ is! BridgeScalar_Expression;
            final props = [
              BridgeTransformProp.positionX,
              BridgeTransformProp.positionY,
              if (deep) BridgeTransformProp.positionZ,
            ];
            final values = [
              keyed(tf?.positionX, x),
              keyed(tf?.positionY, y),
              if (deep) keyed(tf?.positionZ, z),
            ];
            _editLayer(box, (layer) =>
                box.writeTransform(layer, props: props, values: values));
            _echoWrite(box, props, values);
            landed = true;
          } catch (_) {
          }
        }
      },
    );
    if (landed) _changed();
  }

  List<LayerBox> get _motionBoxes {
    final editing = _pathBeingEdited?.$1;
    return [
      for (final box in _outlined)
        if (box.id != editing && _showsMotion(box)) box
    ];
  }

  bool _claimsMotion(Offset at) {
    final keys = HardwareKeyboard.instance;
    final only = _pathBeingEdited;
    final group = widget.tool.group;
    final focused = FocusManager.instance.primaryFocus?.context;
    final typing = group == ToolGroup.type &&
        focused?.findAncestorWidgetOfExactType<EditableText>() != null;
    return widget.showMotionPaths &&
        !_sweepHeld &&
        _drag == _GizmoDrag.none &&
        group != ToolGroup.hand &&
        group != ToolGroup.select &&
        !typing &&
        !widget.uiState.armingRegion &&
        widget.uiState.pickedPart.value == null &&
        !keys.isAltPressed &&
        !keys.isControlPressed &&
        !keys.isMetaPressed &&
        pathPointAt(_editablePointBoxes, at, slop: 4, only: only) == null &&
        pathHandleAt(_editablePointBoxes, at, _points, slop: 4, only: only) ==
            null &&
        switch (motionGripAt(_motionBoxes, at, slop: motionToolReach)) {
          null => false,
          (:final box, index: _, side: _) => widget.tool != ToolMode.anchor ||
              !box.map.projected ||
              (box.anchorScreen - at).distance > motionToolReach,
        };
  }

  void _startMotion(Offset at) {
    _origin = at;
    _pointer = at;
    _delta = Offset.zero;
    _acting = null;
    _handle = null;
    _takeMotion(at);
  }

  bool _takeKeySet(Offset at) {
    final (set, part) = _pick3d(at) ?? (null, null);
    if (set == null) {
      final spot = _lineAt(at);
      if (spot == null) return false;
      final (box, index) = _withKeyAt(spot);
      setState(() {
        _acting = box;
        _motionKey = index;
        _pickedKey = (layer: box.id, time: box.motionPath!.keys[index].time);
        _hotLine = null;
        _drag = _GizmoDrag.motionKey;
      });
      return true;
    }
    final index = set.key;
    if (index == null || (set.driven && part!.kind != GizmoKind.ring)) {
      return false;
    }
    setState(() {
      _acting = set.box;
      _motionKey = index;
      _set = set;
      _part = part;
      _last3d = set.at;
      _roll = part!.kind == GizmoKind.ring ? RingTurn(set.ring!, 0, at) : null;
      _hot3d = null;
      _drag = _GizmoDrag.motionKey;
    });
    return true;
  }

  bool _takeMotion(Offset at) {
    final grip = motionGripAt(_motionBoxes, at);
    if (grip == null) return false;
    final side = grip.side;
    var link = _link;
    if (side != null) {
      final k = grip.box.motionPath!.keys[grip.index];
      final (a, b) = (k.handleIn, k.handleOut);
      final smooth = a != null &&
          b != null &&
          isSmoothVertex(BridgeVertex(
            x: k.x,
            y: k.y,
            tanInX: a[0] - k.x,
            tanInY: a[1] - k.y,
            tanOutX: b[0] - k.x,
            tanOutY: b[1] - k.y,
          ));
      link = smooth ? HandleLink.turned : HandleLink.broken;
    }
    setState(() {
      _acting = grip.box;
      _motionKey = grip.index;
      _motionSide = side;
      _pickedKey = side != null
          ? _pickedKey
          : (
              layer: grip.box.id,
              time: grip.box.motionPath!.keys[grip.index].time,
            );
      _link = link;
      _drag = _GizmoDrag.motionKey;
    });
    return true;
  }

  void _onPanStart(DragStartDetails details) {
    // The press, not the point the pan was recognised at (see [_downAt]).
    final at = _downAt ?? details.localPosition;
    _origin = at;
    _swept = 0;
    _pointer = details.localPosition;
    // The travel already spent recognising the drag counts: without it a move
    // lags the pointer by the slop for the whole gesture.
    _delta = details.localPosition - at;
    _acting = null;
    _handle = null;

    final picked = _pickedKey;
    _pickedKey = null;

    if (_refreshSweep()) {
      setState(() {
        _sweepingPoints = true;
        _drag = _GizmoDrag.marquee;
      });
      _beginMarquee();
      return;
    }

    final frame =
        widget.showControls && _selectionTool ? _pointsFrame : null;
    if (frame != null) {
      final handle = frame.handleAt(at, gizmoHandleSlop / 2);
      setState(() {
        _boxHandle = handle;
        _drag = handle != null
            ? _GizmoDrag.scalePoints
            : frame.contains(at)
                ? _GizmoDrag.movePoints
                : _GizmoDrag.turnPoints;
      });
      return;
    }

    // A handle first: it sits on the box's edge, where the layer's own body is
    // also a target, and the handle must win there.
    //
    // Except against a path point aimed at squarely. A shape layer's
    // box *is* its art's bounding box, so its outermost points sit exactly on
    // the corners the scale handles occupy — and a handle's reach is twice a
    // point's, so every corner of a drawn square was a scale and never an edit.
    // A press inside a point's own, tighter reach means the point.
    final selected = _boxedSelection;
    final only = _pathBeingEdited;
    final aimedAt = widget.showControls
        ? pathPointAt(_editablePointBoxes, at, only: only)
        : null;

    // Convert vertex drags a handle on its own, or pulls a pair out of a
    // point. The other two tools only click, and none of the three moves a
    // layer or sweeps a marquee.
    if (widget.showControls && widget.tool == ToolMode.penMaskFeather) {
      _takeFeather(at);
      return;
    }
    final converting =
        widget.tool == ToolMode.penConvertVertex || _convertChord;
    if (_vertexTool || (converting && aimedAt != null) ||
        (_penOnPath && converting)) {
      if (!widget.showControls || !converting) return;
      final handle =
          pathHandleAt(_editablePointBoxes, at, _points, only: only);
      if (handle != null) {
        _takeHandle(handle, HandleLink.broken);
      } else if (aimedAt != null) {
        _points
          ..clear()
          ..add(aimedAt.key);
        _takeHandle(
          (
            box: aimedAt.box,
            key: aimedAt.key,
            index: aimedAt.index,
            side: HandleSide.leaving,
          ),
          HandleLink.mirrored,
          pullingOut: true,
        );
      }
      return;
    }

    // A handle of a selected point, unless the press is squarely on a point:
    // a short handle ends close to its own point, and the point must stay
    // reachable. A smooth point's other handle turns with the one in hand.
    if (widget.showControls &&
        (aimedAt == null ||
            pathPointAt(_editablePointBoxes, at, slop: 4, only: only) ==
                null)) {
      final handle =
          pathHandleAt(_editablePointBoxes, at, _points, only: only);
      if (handle != null) {
        final v = _vertexOf(handle);
        _takeHandle(
            handle,
            v != null && isSmoothVertex(v)
                ? HandleLink.turned
                : HandleLink.broken);
        return;
      }
    }
    if (_penOnPath) return;

    // A key on a drawn motion path, or one of its tangent handles: a press
    // within its own tight reach drags it, whatever layer's body sits under
    // it. The nearest wins, a key on a tie, and a smooth key's other handle
    // turns with it.
    if (aimedAt == null) {
      _pickedKey = picked;
      if (widget.showMotionPaths && _takeMotion(at)) return;
      if (_takeKeySet(at)) return;
      _pickedKey = null;
    }

    // A 3D arrow or square beats the box's own handles, all but the anchor,
    // which sits in the middle of them and is aimed at more tightly.
    final boxHandle = aimedAt == null ? _boxHandleAt(selected, at) : null;
    if (aimedAt == null && boxHandle?.$2 != GizmoHandle.anchor) {
      if (_pick3d(at) case (final set, final part)
          when !set.driven || part.kind == GizmoKind.scale) {
        setState(() {
          _set = set;
          _part = part;
          _last3d =
              part.kind == GizmoKind.scale ? _scaleOf(set.box) : set.at;
          // A point of interest moves alone. Position takes the rest of the
          // selection with it, as a body drag does.
          final carried = set.props.first == BridgeTransformProp.poiX
              ? const <LayerBox>[]
              : [
                  for (final box in [...selected, ...widget.cameras])
                    if (box.id != set.box.id && box.transform != null) box
                ];
          final riders = ridingAlong(
              {set.box.id, for (final box in carried) box.id},
              widget.uiState.model.heldLayers);
          _carried = [
            for (final box in carried)
              if (!riders.contains(box.id)) box
          ];
          _handlesRide = riders.contains(set.box.id);
          _drag = _GizmoDrag.axis3d;
          _hot3d = null;
          _hover = null;
        });
        return;
      }
    }

    if (boxHandle case (final box, final handle)) {
      if (handle == GizmoHandle.anchor && panBehindHitsKeys(box)) {
        Provider.of<LumitState>(context, listen: false)
            .postNotice(l10n.anchorKeyedRefused);
        return;
      }
      setState(() {
        _acting = box;
        _handle = handle;
        if (handle != GizmoHandle.anchor) {
          final others = [
            for (final other in selected)
              if (other.id != box.id && other.scalable) other
          ];
          final riders = ridingAlong({
            box.id,
            for (final other in others) other.id,
          }, widget.uiState.model.heldLayers);
          _carried = [
            for (final other in others)
              if (!riders.contains(other.id)) other
          ];
          _handlesRide = riders.contains(box.id);
        }
        _drag = switch (handle) {
          GizmoHandle.rotate => _GizmoDrag.rotate,
          GizmoHandle.anchor => _GizmoDrag.anchor,
          _ => _GizmoDrag.scale,
        };
      });
      return;
    }

    // A path point, on a layer that is selected: dragging it edits the path.
    // Only on selected layers, because a stray point of some layer underneath
    // must not steal a press meant for the picture.
    final point = aimedAt;
    if (point != null) {
      setState(() {
        if (!_points.contains(point.key)) {
          if (!HardwareKeyboard.instance.isShiftPressed) _points.clear();
          _points.add(point.key);
        }
        _drag = _GizmoDrag.points;
      });
      return;
    }

    final hit = layerToDragAt(widget.boxes, at, {
      ...widget.uiState.selectedLayerIds,
      for (final box in widget.boxes)
        if (box.isClip) box.id,
    });
    if (hit == null || !_canMove(hit) || (only != null && _selectionTool)) {
      // While a path is being edited, a drag sweeps its points rather than
      // moving a layer.
      _beginMarquee();
      setState(() => _drag = _GizmoDrag.marquee);
      return;
    }

    // Dragging a layer that is not selected selects it first — otherwise the
    // gesture would move something the user had not chosen. A layer already in
    // the selection leaves the selection alone, so a set can be dragged as one.
    if (!hit.isClip && !widget.uiState.selectedLayerIds.contains(hit.id)) {
      widget.uiState.setSelection([hit.layer]);
    }
    _focusTransforms();
    // A keyed position has no one value for the drag to add to: the press
    // has picked the layer, and its keys are dragged on the path instead.
    if (!hit.draggable) {
      _setHover(null);
      return;
    }
    setState(() {
      _drag = _GizmoDrag.move;
      _onScreen = HardwareKeyboard.instance.isAltPressed;
      _riders = ridingAlong(widget.uiState.selectedLayerIds,
          widget.uiState.model.heldLayers);
      _hover = null;
    });
  }

  /// Whether Shift was held at the pointer's last move ([_move]).
  bool _axisLocked = false;

  void _onPanUpdate(DragUpdateDetails details) {
    if (_drag == _GizmoDrag.marquee) {
      if (_marqueeHits case final hits?) _marquee.update(details.localPosition, hits);
      return;
    }
    setState(() {
      _pointer = details.localPosition;
      _delta += details.delta;
      _axisLocked = HardwareKeyboard.instance.isShiftPressed;
    });
    if (_drag == _GizmoDrag.axis3d) _live3d();
    if (_drag == _GizmoDrag.none) return;
    _tick.tick(Provider.of<LumitState>(context, listen: false).project, () {
      _staging = true;
      try {
        _commitDrag();
      } finally {
        _staging = false;
      }
      if (_echo.isNotEmpty) {
        widget.uiState.gizmoTransforms.value = Map.of(_echo);
      }
    });
  }

  void _onPanEnd() {
    try {
      _commitDrag(release: true);
    } finally {
      _onPanCancel();
    }
  }

  void _commitDrag({bool release = false}) {
    switch (_drag) {
      case _GizmoDrag.move:
        _commitMove();
      case _GizmoDrag.scale:
        _commitScale();
      case _GizmoDrag.rotate:
        _commitRotate();
      case _GizmoDrag.anchor:
        _commitAnchor();
      case _GizmoDrag.points:
        _commitPoints();
      case _GizmoDrag.turnPoints ||
            _GizmoDrag.scalePoints ||
            _GizmoDrag.movePoints:
        if (release) {
          _commitBoxDrag();
        } else {
          final map = _boxMap();
          if (map != null && _pointer != _origin) {
            _commitEdit((box) => pointsMapped(box, _points, map));
          }
        }
      case _GizmoDrag.handle:
        final edit = _handleEdit();
        if (edit != null && _delta != Offset.zero) _commitEdit((_) => edit);
      case _GizmoDrag.feather:
        _commitFeather();
      case _GizmoDrag.motionKey:
        _commitMotionKey();
      case _GizmoDrag.marquee:
        if (release) {
          _marquee.end();
          if (_sweptPath case (final box, final point)) {
            _pickPathRow(box, point.pathId, shape: point.shape);
          }
        }
      case _GizmoDrag.axis3d:
        _commit3d();
      case _GizmoDrag.none:
        break;
    }
  }

  void _onPanCancel() {
    _marquee.cancel();
    _marqueeHits = null;
    _sweptPath = null;
    _tick.cancel();
    _echo.clear();
    if (widget.uiState.gizmoTransforms.value.isNotEmpty) {
      widget.uiState.gizmoTransforms.value = const {};
    }
    if (_drag == _GizmoDrag.axis3d) {
      widget.uiState.liveTransforms.value = const {};
    }
    setState(() {
      _drag = _GizmoDrag.none;
      _delta = Offset.zero;
      _acting = null;
      _handle = null;
      _handleInHand = null;
      _pullingOut = false;
      _featherAt = null;
      _motionKey = null;
      _motionSide = null;
      _set = null;
      _part = null;
      _roll = null;
      _last3d = null;
      _carried = const [];
      _handlesRide = false;
      _riders = const {};
      _onScreen = false;
      _sweepingPoints = false;
    });
  }

  /// A live preview, but only for a single layer: the engine patches one
  /// layer's transform into a clone of the document per request (the preview
  /// path), so a set being dragged shows the picture move on release
  /// instead. The boxes follow the pointer either way, which is what makes the
  /// gesture readable.
  (double, double, double?) _movedPosition(LayerBox box) {
    final m = box.map;
    if (_onScreen && m.projected) {
      final at = (m.px, m.py, m.depth!.z);
      final d = Gizmo3d.of(m, at: at, local: const [], mode: GizmoAxes.view)
          ?.onScreen(_origin, _origin + _moveDelta);
      if (d != null) return (at.$1 + d.$1, at.$2 + d.$2, at.$3 + d.$3);
    }
    final step = m.positionStep(_moveDelta / m.viewScale);
    return (m.px + step.dx, m.py + step.dy, null);
  }

  void _commitMove() {
    if (_delta == Offset.zero) return;
    final moves = <(LayerBox, double, double, double?)>[];
    for (final box in _boxedSelection) {
      if (!box.draggable || _riders.contains(box.id)) continue;
      final (x, y, z) = _movedPosition(box);
      moves.add((box, x, y, z));
    }
    _place(moves);
  }

  /// The 3D handles on screen, on the selected 3D layer, light or camera
  /// picked first, in the axes the toolbar is set to.
  List<Handles3d> _setsOf(List<LayerBox> selected) {
    if (!widget.showControls || !_selectionTool || _sweepHeld) {
      return const [];
    }
    // A picked part's handles stand in for its layer's.
    if (widget.uiState.pickedPart.value != null) return const [];
    if (_keySet case final set?) return [set];
    final primary = primary3d([...selected, ...widget.cameras],
        widget.uiState.selectedLayer.value?.internallayerId);
    return primary == null
        ? const []
        : handles3dOf(primary, widget.uiState.tools.axes);
  }

  (Handles3d, GizmoPick)? _pick3d(Offset at) {
    for (final set in _setsOf(_boxedSelection)) {
      final part = set.gizmo.pick(at, turning: false) ??
          set.ring?.pick(at, turning: true, only: 0);
      if (part != null) return (set, part);
    }
    return null;
  }

  (LayerBox, int)? get _picked {
    final picked = _pickedKey;
    if (picked == null || !widget.showMotionPaths || !_selectionTool) {
      return null;
    }
    for (final box in _motionBoxes) {
      if (box.id != picked.layer) continue;
      final shown = _live(box);
      final index = shown.motionPath?.keys
              .indexWhere((key) => key.time == picked.time) ??
          -1;
      if (index >= 0) return (shown, index);
    }
    return null;
  }

  Handles3d? get _keySet {
    final (box, index) = _picked ?? (null, 0);
    final tf = box?.transform;
    if (box == null || tf == null || !box.map.projected) return null;
    final key = box.motionPath!.keys[index];
    final at = (key.x, key.y, key.z);
    final turn = turnAt(tf, key, turnOfBox(box));
    final gizmo = Gizmo3d.of(box.map,
        at: at,
        local: localAxesOfBox(box, turn),
        mode: widget.uiState.tools.axes);
    if (gizmo == null) return null;
    final turns = rotationAxes(turn, ae: box.map.depth?.aeOrder ?? false);
    final outside = box.map.depth?.outside;
    final about = [
      for (final a in turns) outside == null ? a : turned3(outside, a),
    ];
    if (_followed(box)) {
      about[0] = headingAt(box.motionPath!, key.frame) ?? about[0];
    }
    const props = [
      BridgeTransformProp.positionX,
      BridgeTransformProp.positionY,
      BridgeTransformProp.positionZ,
    ];
    return Handles3d(box, gizmo, props,
        key: index,
        driven: props.any((p) => scalarOf(tf, p) is BridgeScalar_Expression),
        ring: tf.rotationX is BridgeScalar_Expression
            ? null
            : Gizmo3d.of(box.map,
                at: at, local: about, turns: about, mode: GizmoAxes.local));
  }

  void _pickKey(LayerBox box, BridgeMotionKey key) => setState(() {
        _pickedKey = (layer: box.id, time: key.time);
        _hotLine = null;
      });

  PathSpot? _lineAt(Offset at) {
    if (!_selectionTool ||
        !widget.showMotionPaths ||
        widget.uiState.pickedPart.value != null ||
        _outlined.any((box) => box.contains(at) && !_followed(box)) ||
        _boxHandleAt(_boxedSelection, at) != null ||
        motionGripAt(_motionBoxes, at) != null ||
        (widget.showControls &&
            (pathPointAt(_editablePointBoxes, at, only: _pathBeingEdited) !=
                    null ||
                pathHandleAt(_editablePointBoxes, at, _points,
                        only: _pathBeingEdited) !=
                    null))) {
      return null;
    }
    return motionLineAt([
      for (final box in _motionBoxes)
        if ([box.transform?.positionX, box.transform?.positionY]
                .every((s) => s is! BridgeScalar_Expression))
          box,
    ], at, motionToolReach);
  }

  (LayerBox, int) _withKeyAt(PathSpot spot) {
    final path = spot.box.motionPath!;
    final time = timeOfFrame(flatComp(_compositionOf(spot.box)), spot.frame);
    final grown = pathWithKey(path, keyOnPath(path, spot.frame, time));
    return (
      spot.box.copyWith(motionPath: grown),
      grown.keys.indexWhere((key) => key.frame == spot.frame),
    );
  }

  bool _writePath(LayerBox box, BridgeTransform was, BridgeTransform now) {
    final props = [
      for (final prop in const [
        BridgeTransformProp.positionX,
        BridgeTransformProp.positionY,
        BridgeTransformProp.positionZ,
        BridgeTransformProp.rotationX,
      ])
        if (scalarOf(now, prop) != scalarOf(was, prop)) prop,
    ];
    if (props.isEmpty) return false;
    try {
      _editLayer(
          box,
          (layer) => box.writeTransform(layer, props: props, values: [
                for (final prop in props) scalarOf(now, prop)!,
              ]));
    } catch (_) {
      return false;
    }
    _changed();
    return true;
  }

  void _addKey(PathSpot spot) {
    final (box, index) = _withKeyAt(spot);
    final keys = box.motionPath!.keys;
    final key = keys[index];
    final was = box.currentTransform;
    if (_writePath(
        box,
        was,
        transformWithMotionKey(was, key, Offset(key.x, key.y),
            z: box.map.projected ? key.z : null, across: keys))) {
      _pickKey(box, key);
    }
  }

  /// Where the 3D drag in hand puts its three values. Shift keeps it to
  /// whole steps of ten.
  Vec3? _moved3d() {
    final set = _set, part = _part;
    if (set == null || part == null) return null;
    if (part.kind == GizmoKind.scale) {
      // One axis, or with Shift all three by the same amount.
      final k = set.gizmo.scaleBy(part.axis, _origin, _pointer);
      if (k == null) return _last3d;
      final s = _scaleOf(set.box);
      final all = HardwareKeyboard.instance.isShiftPressed;
      double by(int i, double v) => all || i == part.axis ? v * k : v;
      return _last3d = (by(0, s.$1), by(1, s.$2), by(2, s.$3));
    }
    final step = HardwareKeyboard.instance.isShiftPressed ? 10.0 : null;
    final d = switch (part.kind) {
      GizmoKind.arrow =>
        set.gizmo.along(part.axis, _origin, _pointer, step: step),
      GizmoKind.screen => set.gizmo.onScreen(_origin, _pointer),
      _ => set.gizmo.across(part.axis, _origin, _pointer, step: step),
    };
    if (d == null) return _last3d;
    final at = set.at;
    return _last3d = (at.$1 + d.$1, at.$2 + d.$2, at.$3 + d.$3);
  }

  /// Every layer the 3D drag moves and where to: the one with the handles,
  /// then the rest of the selection by the same move in the comp, each in
  /// its own parent's space. A 2D layer takes the move across the picture.
  List<(LayerBox, List<BridgeTransformProp>, Vec3, Vec3)> _moves3d() {
    final set = _set, to = _moved3d();
    if (set == null || to == null) return const [];
    if (_part?.kind == GizmoKind.scale) {
      // The rest of the selection in 3D takes the same factor on its own
      // axes, as a move carries it.
      final from = _scaleOf(set.box);
      double k(double was, double now) => was.abs() < 1e-9 ? 1 : now / was;
      final (kx, ky, kz) = (k(from.$1, to.$1), k(from.$2, to.$2), k(from.$3, to.$3));
      return [
        if (!_handlesRide) (set.box, _scaleProps, from, to),
        for (final box in _carried)
          if (box.map.projected && _hasScale(box))
            if (_scaleOf(box) case (final x, final y, final z))
              (box, _scaleProps, (x, y, z), (x * kx, y * ky, z * kz)),
      ];
    }
    final d = (to.$1 - set.at.$1, to.$2 - set.at.$2, to.$3 - set.at.$3);
    final inComp = parentToComp(set.box.map, d);
    const position = [
      BridgeTransformProp.positionX,
      BridgeTransformProp.positionY,
      BridgeTransformProp.positionZ,
    ];
    return [
      if (!_handlesRide) (set.box, set.props, set.at, to),
      for (final box in _carried)
        if (_carriedTo(box, inComp) case (final from, final to))
          (box, position, from, to),
    ];
  }

  (Vec3, Vec3)? _carriedTo(LayerBox box, Vec3 inComp) {
    final m = box.map;
    final tf = box.transform;
    if (tf == null ||
        [tf.positionX, tf.positionY, if (m.projected) tf.positionZ]
            .any((s) => s is BridgeScalar_Expression)) {
      return null;
    }
    if (!m.projected) {
      if (!box.draggable) return null;
      final step = m.positionStep(Offset(inComp.$1, inComp.$2));
      return ((m.px, m.py, 0), (m.px + step.dx, m.py + step.dy, 0));
    }
    final d = compToParent(m, inComp);
    if (d == null) return null;
    final from = (m.px, m.py, m.depth!.z);
    return (from, (from.$1 + d.$1, from.$2 + d.$2, from.$3 + d.$3));
  }

  BridgeTransform _with3d(
          BridgeTransform tf, List<BridgeTransformProp> props, Vec3 to) =>
      switch (props.first) {
        BridgeTransformProp.poiX => transformWith(tf, pointOfInterest: to),
        BridgeTransformProp.scaleX =>
          transformWith(tf, scaleX: to.$1, scaleY: to.$2, scaleZ: to.$3),
        _ => transformWith(tf,
            positionX: to.$1, positionY: to.$2, positionZ: to.$3),
      };

  /// The boxes follow the drag: they are rebuilt from the provisional
  /// transforms, children included, while the staged edit moves the picture.
  void _live3d() {
    final moves = _moves3d();
    final live = {
      for (final (box, props, _, to) in moves)
        box.id: _with3d(box.transform!, props, to),
    };
    if (live.isEmpty) return;
    widget.uiState.liveTransforms.value = live;
  }

  /// One op a layer for the values the drag changed, the lot as one undo
  /// step. A keyed value takes a key at the playhead, a still one stays
  /// still.
  void _commit3d() {
    if (_delta == Offset.zero) return;
    final moves = _moves3d();
    var landed = false;
    asOneUndoStep(
      moves.length > 1
          ? Provider.of<LumitState>(context, listen: false).project
          : null,
      () {
        for (final (box, props, from, to) in moves) {
          final was = [from.$1, from.$2, from.$3];
          final now = [to.$1, to.$2, to.$3];
          final write = <BridgeTransformProp>[];
          final values = <BridgeScalar>[];
          for (var i = 0; i < 3; i++) {
            final scalar = scalarOf(box.transform!, props[i]);
            if (scalar == null || (now[i] - was[i]).abs() < 1e-9) continue;
            write.add(props[i]);
            values.add(viewerValue(widget.uiState, box.animationOwner, scalar, now[i],
                _compositionOf(box), _frameOf(box)));
          }
          if (write.isEmpty) continue;
          try {
            box.layer.setTransforms(props: write, values: values);
            landed = true;
          } catch (_) {
            // A layer deleted mid-drag. The rest still move.
          }
        }
      },
    );
    if (landed) _changed();
  }

  List<String> _readout3d() {
    final set = _set, to = _last3d;
    if (set == null || to == null) return const [];
    if (_part?.kind == GizmoKind.scale) {
      return _readout(l10n.transformScale, _scaleOf(set.box), to, unit: '%');
    }
    return _readout(
        set.props.first == BridgeTransformProp.poiX
            ? l10n.transformPointOfInterest
            : l10n.transformPosition,
        set.at,
        to);
  }

  List<String> _readoutKey() {
    final roll = _roll;
    final edit = _motionEdit();
    if (roll == null) return _readout3d();
    final tf = _acting?.transform;
    if (edit == null || tf == null) return const [];
    final turned = rollAt(edit.$2(tf), edit.$1) - rollAt(tf, edit.$1);
    return [l10n.transformRotationX, gizmoAmount(turned, unit: '°')];
  }

  /// The same for an Alt drag across the view, on the layer the handles
  /// would sit on.
  List<String> _readoutAcross() {
    final box = primary3d(
        _selected, widget.uiState.selectedLayer.value?.internallayerId);
    if (box == null || !box.draggable) return const [];
    final (x, y, z) = _movedPosition(box);
    final m = box.map;
    return _readout(l10n.transformPosition, (m.px, m.py, m.depth!.z),
        (x, y, z ?? m.depth!.z));
  }

  List<String> _readout(String what, Vec3 from, Vec3 to, {String unit = ''}) {
    final d = [to.$1 - from.$1, to.$2 - from.$2, to.$3 - from.$3];
    return [
      what,
      for (var i = 0; i < 3; i++)
        if (d[i].abs() >= 0.05)
          '${'xyz'[i]}  ${gizmoAmount(d[i], unit: unit)}',
    ];
  }

  (double, double)? _scaleNow() {
    final box = _acting;
    final handle = _handle;
    if (box == null || handle == null) return null;
    return scaleForGizmoHandle(
      box: box,
      handle: handle,
      // The handle keeps its distance from the pointer, or the box jumps by
      // however far off centre it was grabbed.
      pointer: _pointer + box.handleAt(handle) - _origin,
      uniform: HardwareKeyboard.instance.isShiftPressed,
    );
  }

  (LayerBox, GizmoHandle)? _boxHandleAt(List<LayerBox> boxes, Offset at) {
    for (final box in boxes) {
      if (!box.scalable) continue;
      if (box.handleHit(at) case final handle?) return (box, handle);
    }
    return null;
  }

  List<(LayerBox, double, double)> _scales() {
    final acting = _acting, scale = _scaleNow();
    if (acting == null || scale == null) return const [];
    double k(double was, double now) => was.abs() < 1e-9 ? 1 : now / was;
    final kx = k(acting.map.sx * 100, scale.$1);
    final ky = k(acting.map.sy * 100, scale.$2);
    return [
      if (!_handlesRide) (acting, scale.$1, scale.$2),
      for (final box in _carried)
        (box, box.map.sx * 100 * kx, box.map.sy * 100 * ky),
    ];
  }

  void _commitScale() {
    final scales = _scales();
    if (scales.isEmpty || _delta == Offset.zero) return;
    // One op for both axes, and a keyed one takes a key, as a move does.
    BridgeScalar keyed(LayerBox box, BridgeScalar? was, double v) =>
        viewerValue(widget.uiState, box.animationOwner, was ?? BridgeScalar.static_(v), v, _compositionOf(box),_frameOf(box));
    const props = [BridgeTransformProp.scaleX, BridgeTransformProp.scaleY];
    asOneUndoStep(
      scales.length > 1
          ? Provider.of<LumitState>(context, listen: false).project
          : null,
      () {
        for (final (box, sx, sy) in scales) {
          final values = [
            keyed(box,box.transform?.scaleX, sx / box.sizing.$1),
            keyed(box,box.transform?.scaleY, sy / box.sizing.$2),
          ];
          _editLayer(box,(layer)=>box.writeTransform(layer, props: props, values: values));
          _echoWrite(box, props, values);
        }
      },
    );
    _changed();
  }

  double? _rotationNow() {
    final box = _acting;
    if (box == null) return null;
    final map = box.map;
    // Seen through a camera the turn is measured on the layer's own plane,
    // round its anchor, so the knob stays under the pointer on a tilted
    // layer.
    Offset onPlane(Offset at) {
      final p = map.layerOf(at);
      return Offset((p.dx - map.ax) * map.sx, (p.dy - map.ay) * map.sy);
    }

    _swept = sweptAbout(
      map.projected ? Offset.zero : box.anchorScreen,
      from: map.projected ? onPlane(_origin) : _origin,
      to: map.projected ? onPlane(_pointer) : _pointer,
      last: _swept,
    );
    return rotationForDrag(
      swept: map.mirrored ? -_swept : _swept,
      current: box.rotationDegrees,
      uniform: HardwareKeyboard.instance.isShiftPressed,
    );
  }

  List<(LayerBox, double)> _turns() {
    final acting = _acting, degrees = _rotationNow();
    if (acting == null || degrees == null) return const [];
    final by = degrees - acting.rotationDegrees;
    return [
      if (!_handlesRide) (acting, degrees),
      for (final box in _carried)
        (
          box,
          box.rotationDegrees +
              (box.map.mirrored == acting.map.mirrored ? by : -by)
        ),
    ];
  }

  void _commitRotate() {
    final turns = _turns();
    if (turns.isEmpty || _delta == Offset.zero) return;
    asOneUndoStep(
      turns.length > 1
          ? Provider.of<LumitState>(context, listen: false).project
          : null,
      () {
        for (final (box, rotation) in turns) {
          const props = [BridgeTransformProp.rotation];
          final values = [
            viewerValue(widget.uiState, box.animationOwner,
                box.transform?.rotation ?? BridgeScalar.static_(rotation),
                rotation,
                _compositionOf(box),
                _frameOf(box)),
          ];
          _editLayer(box,
              (layer) => box.writeTransform(layer, props: props, values: values));
          _echoWrite(box, props, values);
        }
      },
    );
    _changed();
  }

  /// Where the anchor is being dragged to, in layer space, with the same two
  /// modifiers the Anchor point tool has: Shift locks the drag to one
  /// screen axis, Ctrl/Cmd snaps to the layer's own key points. The rules are
  /// [wantedAnchorAt], shared with that tool, so the two cannot drift apart.
  Offset? _anchorNow() {
    final box = _acting;
    if (box == null) return null;
    final started = box.map.toScreen(box.map.ax, box.map.ay);
    return wantedAnchorAt(box, started + (_pointer - _origin),
        lockFrom: started);
  }

  void _commitAnchor() {
    final box = _acting;
    final anchor = _anchorNow();
    if (box == null || anchor == null || _delta == Offset.zero) return;
    try {
      // One op for all of it: half of this edit moves the picture, which is
      // the one thing panning behind promises not to do.
      final comp = _compositionOf(box);
      final frame = _frameOf(box);
      _editLayer(box, (layer) {
        final tf = setPannedBehind(widget.uiState, box.copyWith(layer: layer),
            anchor, comp: comp, frame: frame);
        if (_staging && box.transformEffect == null) _echo[box.id] = tf;
      });
      _changed();
    } catch (_) {
    }
  }

  /// Write every dragged point's new position.
  ///
  /// The drag is a screen delta; each point is moved in its **own layer's**
  /// space, so a selection spanning two layers with different transforms still
  /// moves together on screen.
  void _commitPoints() {
    if (_delta == Offset.zero || _points.isEmpty) return;
    final d = _move.delta;
    _commitEdit(
        (box) => _pointsMoved(_points, pointDeltaIn(box, d, from: _origin)));
  }

  /// Write an edit to every path it touches: a point drag, a handle, or a
  /// point added, removed or converted. [editFor] gives the edit in each
  /// layer's own terms.
  bool _commitEdit(VertexEdit Function(LayerBox box) editFor,
      {bool deleteEmpty = false}) {
    final ui = widget.uiState;
    final boxes = _editablePointBoxes;
    if (boxes.isEmpty) return false;
    String? select;
    bool write(PropertyChanges? change) {
      var touched = false;
      for (final box in boxes) {
        final edit = editFor(box);
        final masks = [
          for (final mask in box.masks)
            if (maskEdited(box, mask, edit) case final next?) next,
        ];
        final contents = shapeContentsEdited(box, edit, deleteEmpty: deleteEmpty);
        if (masks.isEmpty && contents == null) continue;
        final target = box.placement?.editTarget;
        if (target != null &&
            (ui.selectedComp != target.host || ui.cutClip.value != target.selection)) {
          PropertyChanges.refuse();
        }
        final writer = change == null
            ? box.toolOwner
            : target?.bind(change) ?? change.bind(box.toolOwner);
        final at = timeOfFrame(_compositionOf(box), _frameOf(box));
        for (final mask in masks) {
          final id = box.member(writer, mask.id);
          if (deleteEmpty && mask.vertices.isEmpty) {
            writer.deleteMask(id: id);
            continue;
          }
          writer.setMask(mask: maskWith(mask, id: id), at: at);
          if (mask.pathKeys.isNotEmpty) {
            final key = '${box.propertyRoot}/masks/${mask.id}/${MaskValue.path.name}';
            select ??= target?.propertyPath(key) ?? key;
          }
        }
        if (contents != null) {
          box.writeShapes(writer, contents, at: at);
          for (final item in rebuiltItems(box.shapeContents, contents)) {
            if (item.pathKeys.isEmpty || _staging) continue;
            final key = '${box.id}/contents/${item.id}/${ShapeValue.path.name}';
            select ??= target?.propertyPath(key) ?? key;
            break;
          }
        }
        touched = true;
      }
      return touched;
    }

    final landed = _staging && boxes.every((box) => box.placement == null)
        ? write(null)
        : PropertyChanges.run(boxes.first.layer, write, scope: ui.propertyScope);
    if (landed && !_staging) {
      if (select case final path?) ui.requestSelectProperty(path);
      _changed();
    }
    return landed;
  }

  /// The picture under a point drag, while it is being dragged.
  ///
  /// A point drag used to show only its wireframe and leave the picture until
  /// the release — the same "no room in the preview call" the transform drags
  /// once had, and the reason a path edit was a guess until you let go. The
  /// engine patches **one** layer's paths into a clone of the document per
  /// request, so this previews a single layer, exactly as a move does.
  void _takeHandle(PathHandle handle, HandleLink link,
      {bool pullingOut = false}) {
    setState(() {
      _handleInHand = handle;
      _link = link;
      _pullingOut = pullingOut;
      _drag = _GizmoDrag.handle;
    });
  }

  BridgeVertex? _vertexOf(PathHandle h) {
    for (final path in pathsOf(h.box)) {
      if (h.index < path.vertices.length && path.keyOf(h.index) == h.key) {
        return path.vertices[h.index];
      }
    }
    return null;
  }

  /// What the handle drag in flight does to the path it is on. Alt breaks a
  /// smooth point's handles apart, as in After Effects.
  VertexEdit? _handleEdit() {
    final h = _handleInHand;
    if (h == null) return null;
    final d = pointDeltaIn(h.box, _delta, from: _origin);
    final link = _pullingOut
        ? HandleLink.mirrored
        : HardwareKeyboard.instance.isAltPressed
            ? HandleLink.broken
            : _link;
    return (keyOf, vertices, closed) {
      if (h.index >= vertices.length || keyOf(h.index) != h.key) return null;
      final from =
          _pullingOut ? Offset.zero : handleOf(vertices[h.index], h.side);
      return verticesWithHandle(vertices, h.index, h.side, from + d, link);
    };
  }

  /// Delete with path points selected, in the Viewer: the points go, and a
  /// path goes only with its last point, as in After Effects.
  bool _deleteClaim() {
    final ui = widget.uiState;
    if (!mounted || ui.activePanel != Panel.viewer || !_activeView) {
      return _priorDeleteClaim?.call() ?? false;
    }
    if (_picked case (final box, final index)?) {
      _deleteMotionKey(box, box.motionPath!.keys[index]);
      setState(() => _pickedKey = null);
      return true;
    }
    if (ui.pointTracking.deleteAllPicked()) return true;
    if (_points.isEmpty) return _priorDeleteClaim?.call() ?? false;
    return _deletePoints() || (_priorDeleteClaim?.call() ?? false);
  }

  /// The selected path points go, as one undo step. True when any did.
  bool _deletePoints() {
    var claimed = false;
    final landed = _commitEdit((_) => (keyOf, vertices, _) {
      final kept = [
        for (var i = 0; i < vertices.length; i++)
          if (!_points.contains(keyOf(i))) vertices[i],
      ];
      if (kept.length == vertices.length) return null;
      claimed = true;
      return kept;
    }, deleteEmpty: true);
    if (landed) setState(_points.clear);
    return claimed;
  }

  /// The Mask feather tool's press: a mask point, or either edge of the soft
  /// band drawn round it, starts a drag that sets that point's width.
  void _takeFeather(Offset at) {
    ({LayerBox box, BridgeMask mask, int index})? best;
    var nearest = gizmoAnchorSlop / 2;
    for (final box in _editablePointBoxes) {
      for (final mask in box.masks) {
        if (!showsPath(box, mask.id, _pathBeingEdited)) continue;
        for (var i = 0; i < mask.vertices.length; i++) {
          final width = stillFeatherAt(mask, i);
          if (width == null) continue;
          final v = mask.vertices[i];
          final n = featherNormalAt(mask, i) * (width / 2);
          for (final p in [Offset(v.x, v.y), Offset(v.x, v.y) + n, Offset(v.x, v.y) - n]) {
            final d = (box.map.toScreen(p.dx, p.dy) - at).distance;
            if (d <= nearest) {
              nearest = d;
              best = (box: box, mask: mask, index: i);
            }
          }
        }
      }
    }
    if (best == null) return;
    setState(() {
      _featherAt = best;
      _points
        ..clear()
        ..add(best!.box.pointKey(best.mask.id, best.index));
      _drag = _GizmoDrag.feather;
    });
  }

  /// The mask in hand as the feather drag has it: the soft band's edge
  /// follows the pointer, so the width is twice the pointer's distance from
  /// the path, measured square to it.
  BridgeMask? _featherNow() {
    final f = _featherAt;
    if (f == null) return null;
    final v = f.mask.vertices[f.index];
    final p = f.box.map.layerOf(_pointer);
    final reach = (p - Offset(v.x, v.y));
    final n = featherNormalAt(f.mask, f.index);
    final width = 2 * (reach.dx * n.dx + reach.dy * n.dy).abs();
    return maskWithFeatherAt(f.mask, f.index, width);
  }

  void _commitFeather() {
    final f = _featherAt;
    final mask = _featherNow();
    if (f == null || mask == null || _delta == Offset.zero) return;
    try {
      f.box.editMask(widget.uiState, mask.id,
          (layer, id) => layer.setMask(mask: maskWith(mask, id: id)));
      _changed();
    } catch (_) {
    }
  }

  /// A click with Add, Delete or Convert vertex. True when it changed a path.
  bool _vertexToolTap(Offset at) {
    // Mask feather only drags; its click selects, as the Selection tool's does.
    if (widget.tool == ToolMode.penMaskFeather) return false;
    final boxes = _editablePointBoxes;
    final only = _pathBeingEdited;
    final point = pathPointAt(boxes, at, only: only);
    final adding = widget.tool == ToolMode.penAddVertex ||
        (_penOnPath && !HardwareKeyboard.instance.isAltPressed);
    if (adding) {
      // A click on a point selects it, unless the Pen carries its path on.
      if (point != null) {
        return widget.tool == ToolMode.pen &&
            (widget.menus.carryPath?.call((
                  layer: point.box.id,
                  path: point.pathId,
                  index: point.index,
                  shape: point.shape,
                )) ??
                false);
      }
      final edge = pathEdgeAt(boxes, at, only: only);
      if (edge == null) return false;
      final first = edge.path.keyOf(edge.segment);
      _commitEdit((_) => (keyOf, vertices, closed) =>
          keyOf(edge.segment) == first
              ? verticesWithPointAdded(vertices, edge.segment, edge.t)
              : null);
      setState(() => _points
        ..clear()
        ..add(edge.path.keyOf(edge.segment + 1)));
      return true;
    }
    if (point == null) return false;
    bool mine(String Function(int) keyOf) => keyOf(point.index) == point.key;
    if (widget.tool == ToolMode.penDeleteVertex) {
      _commitEdit((_) => (keyOf, vertices, closed) => mine(keyOf)
          ? verticesWithoutPoint(vertices, point.index)
          : null);
      // The points after it have moved up one, so their names have changed.
      setState(_points.clear);
    } else {
      _commitEdit((_) => (keyOf, vertices, closed) => mine(keyOf)
          ? verticesConverted(vertices, point.index, closed)
          : null);
      setState(() => _points
        ..clear()
        ..add(point.key));
    }
    return true;
  }

  /// The key in hand and what the drag in flight does to a transform: the
  /// key or one of its handles moved by the pointer's travel at the view's
  /// scale. Alt breaks a smooth key's handles apart, as on a path.
  (BridgeMotionKey, BridgeTransform Function(BridgeTransform))? _motionEdit() {
    final box = _acting;
    final index = _motionKey;
    if (box == null || index == null) return null;
    final keys = box.motionPath?.keys;
    if (keys == null || index >= keys.length) return null;
    final key = keys[index];
    final z = box.map.projected ? key.z : null;
    Offset step(Offset from, [Offset? grip]) => box.map.positionStep(
        (_delta + (grip ?? from) - from) / box.map.viewScale,
        from: from,
        z: z);
    final side = _motionSide;
    if (_roll case final roll?) {
      final turned = roll.sweptTo(_pointer) * 180 / math.pi;
      return (key, (tf) => _rolled(tf, keys, key, turned));
    }
    if (side == null) {
      final Vec3 to;
      if (z == null) {
        final flat = Offset(key.x, key.y) + step(motionKeyScreen(box, key));
        to = (flat.dx, flat.dy, 0);
      } else {
        final from = (key.x, key.y, key.z);
        final d = _set == null
            ? Gizmo3d.of(box.map,
                    at: from, local: const [], mode: GizmoAxes.view)
                ?.onScreen(_origin, _origin + _delta)
            : null;
        to = _set != null
            ? _moved3d() ?? from
            : (from.$1 + (d?.$1 ?? 0), from.$2 + (d?.$2 ?? 0),
                from.$3 + (d?.$3 ?? 0));
      }
      final other = otherEnd(keys, index);
      return (
        key,
        (tf) {
          for (final k in [key, if (other != null) other]) {
            tf = transformWithMotionKey(tf, k, Offset(to.$1, to.$2),
                z: z == null ? null : to.$3, across: keys);
          }
          return tf;
        }
      );
    }
    final h = motionHandleOf(key, side);
    if (h == null) return null;
    final to = Offset(h[0], h[1]) +
        step(
            compToScreen(box, h[0], h[1], z),
            _delta == Offset.zero
                ? null
                : motionHandleScreen(box, index, side));
    final link =
        HardwareKeyboard.instance.isAltPressed ? HandleLink.broken : _link;
    return (key, (tf) => transformWithMotionHandle(tf, key, side, to, link));
  }

  BridgeTransform _rolled(BridgeTransform tf, PathKeys keys,
      BridgeMotionKey key, double turned) {
    var to = rollAt(tf, key) + turned;
    if (HardwareKeyboard.instance.isShiftPressed) {
      to = (to / 45).roundToDouble() * 45;
    }
    return transformWithRoll(tf, keys, key, to);
  }

  /// Write the moved key or handle: one op for whichever axes have a key at
  /// that time, so one drag is one undo step, exactly as a move of a still
  /// layer is. The path follows the pointer meanwhile, through [_live].
  void _commitMotionKey() {
    final box = _acting;
    final edit = _motionEdit();
    if (box == null || edit == null || _delta == Offset.zero) return;
    final was = box.currentTransform;
    _writePath(box, was, edit.$2(was));
  }

  void _beginMarquee() {
    final ui = widget.uiState;
    final layers = ui.selectedLayers.value;
    final original = <Object>{...layers, ..._points};
    final target = ui.selectedEffectTarget;
    final effects = ui.selectedEffects.value;
    final group = ui.selectedGroupHeader.value;
    final clips = ui.timelineClipIds.value;
    final primary = ui.cutClip.value;
    final boxes = widget.boxes;
    final editable = _editablePointBoxes;
    final path = _pathBeingEdited;
    final showPoints = widget.showControls;
    _marqueeHits = (rect) {
      if (rect.width < 3 && rect.height < 3) return original;
      if (showPoints) {
        final points = pathPointsInRect(editable, rect, only: path);
        if (_sweepingPoints) {
          _sweptPath = null;
          if (points.isNotEmpty) return <Object>[...layers, ...points];
          final fullest = fullestPathInRect(editable, rect);
          if (fullest != null) {
            final point = fullest.points.first;
            final box = editable.where((b) => b.id == fullest.layer &&
                b.pointKey(point.pathId, point.index, shape: point.shape) == point.key).firstOrNull;
            if (box != null) _sweptPath = (box, point);
          }
          return <Object>[...layers, if (fullest != null) for (final p in fullest.points) p.key];
        }
        if (points.isNotEmpty || path != null) return <Object>[...layers, ...points];
      }
      final caught = layersInRect(boxes, rect, widget.uiState.workspace.interface.boxSelect);
      if (caught.isNotEmpty && caught.every((box) => box.isClip)) return layers;
      return [for (final box in caught) if (!box.isClip) box.layer];
    };
    void apply(Set<Object> ids) {
      final next = ids.whereType<LayerReference>().toList();
      if (!listEquals(next, ui.selectedLayers.value)) {
        ui.setSelection(next);
        if (listEquals(next, layers)) {
          if (clips.isNotEmpty) {
            ui.selectTimelineClips(clips, primary: primary?.clip.toString(), selectLayer: false);
          }
          if (target != null) {
            ui.setEffectSelection(target.layer, effects, clip: target.clip);
          }
          ui.selectedGroupHeader.value = group;
        }
      }
      setState(() => _points..clear()..addAll(ids.whereType<String>()));
    }
    _marquee.begin(_origin, original, apply);
    _marquee.update(_pointer, _marqueeHits!);
  }
}

/// [tf] with the named channels replaced by static values — the copy-with the
/// generated struct does not have, shared by every preview that patches a
/// transform (this gizmo, the Rotation tool and the Anchor point tool alike).
BridgeTransform transformWith(
  BridgeTransform tf, {
  double? anchorX,
  double? anchorY,
  double? positionX,
  double? positionY,
  double? positionZ,
  double? scaleX,
  double? scaleY,
  double? scaleZ,
  double? rotation,
  double? rotationX,
  double? rotationY,
  Vec3? pointOfInterest,
  Vec3? orientation,
}) {
  BridgeScalar put(double? value, BridgeScalar keep) =>
      value == null ? keep : BridgeScalar.static_(value);
  final camera = tf.camera;
  final depth = tf.depth;
  return BridgeTransform(
    orient: tf.orient,
    curvedPath: tf.curvedPath,
    anchorX: put(anchorX, tf.anchorX),
    anchorY: put(anchorY, tf.anchorY),
    positionX: put(positionX, tf.positionX),
    positionY: put(positionY, tf.positionY),
    positionZ: put(positionZ, tf.positionZ),
    scaleX: put(scaleX, tf.scaleX),
    scaleY: put(scaleY, tf.scaleY),
    rotation: put(rotation, tf.rotation),
    rotationX: put(rotationX, tf.rotationX),
    rotationY: put(rotationY, tf.rotationY),
    opacity: tf.opacity,
    light: tf.light,
    material: tf.material,
    ownColour: tf.ownColour,
    camera: camera == null
        ? null
        : BridgeCameraChannels(
            poiX: put(pointOfInterest?.$1, camera.poiX),
            poiY: put(pointOfInterest?.$2, camera.poiY),
            poiZ: put(pointOfInterest?.$3, camera.poiZ),
            zoom: camera.zoom,
            focusDistance: camera.focusDistance,
            aperture: camera.aperture,
            blurLevel: camera.blurLevel,
          ),
    depth: depth == null
        ? null
        : BridgeDepthChannels(
            orientationX: put(orientation?.$1, depth.orientationX),
            orientationY: put(orientation?.$2, depth.orientationY),
            orientationZ: put(orientation?.$3, depth.orientationZ),
            anchorZ: depth.anchorZ,
            scaleZ: put(scaleZ, depth.scaleZ),
            afterEffectsOrder: depth.afterEffectsOrder,
          ),
  );
}

class _GizmoPainter extends CustomPainter {
  final List<LayerBox> selected;

  final List<LayerBox> motionPaths;
  final Offset? addsAt;

  /// The motion-path key being dragged, whose and which, so its box is drawn
  /// filled. The path in hand is already drawn where the drag puts it.
  final ({UuidValue layer, int index, HandleSide? side})? keyInHand;

  final List<LayerBox> maskedBoxes;
  final List<LayerBox> everyPathOf;

  /// The mask points that are selected, and how far a drag has moved them so
  /// far — so the path follows the pointer before the document hears about it.
  final Set<String> selectedPoints;
  final Offset pointNudge;

  /// Where the point drag was pressed, which a layer seen through a camera
  /// measures the drag from.
  final Offset pointFrom;

  final VertexEdit? pathEdit;

  /// The same for an edit made in each layer's own terms: the turn, scale or
  /// move in the Ctrl+Shift+T box.
  final VertexEdit Function(LayerBox box)? boxEdit;

  /// The Ctrl+Shift+T box, where the drag in flight has it.
  final PointsFrame? pointsBox;
  final Color? pointsBoxColour;

  final BridgeMask? maskInHand;

  /// The layer and path whose Path row is picked, which is then the only path
  /// of its layer drawn.
  final (UuidValue, UuidValue)? onlyPath;
  final LayerBox? hover;
  final List<LayerBox> handlesFor;

  /// Where to mark an anchor point, in screen space.
  final List<Offset> anchors;
  final Offset moved;

  /// The lines a move in flight has caught, on screen, one an axis; null
  /// where it has caught nothing. Drawn across [picture] in [snapLine].
  final double? snapX;
  final double? snapY;
  final Rect picture;
  final Color snapLine;

  final Color accent;
  final Color hairline;
  final Color surface;

  /// The 3D handles, the one under the pointer and the one in hand, each
  /// named by its set's first value, and the centre ring's colour.
  final List<Handles3d> handles3d;
  final (BridgeTransformProp, GizmoPick)? hot3d;
  final (BridgeTransformProp, GizmoPick)? held3d;
  final Color neutral;

  final Color driven;

  final List<String> readout;
  final Offset pointer;
  final TextStyle readoutStyle;
  final Materials plate;

  const _GizmoPainter({
    required this.selected,
    required this.motionPaths,
    required this.addsAt,
    required this.keyInHand,
    required this.maskedBoxes,
    this.everyPathOf = const [],
    required this.selectedPoints,
    required this.pointNudge,
    required this.pointFrom,
    this.pathEdit,
    this.boxEdit,
    this.pointsBox,
    this.pointsBoxColour,
    this.maskInHand,
    this.onlyPath,
    required this.hover,
    required this.handlesFor,
    required this.anchors,
    required this.moved,
    required this.snapX,
    required this.snapY,
    required this.picture,
    required this.snapLine,
    required this.accent,
    required this.hairline,
    required this.surface,
    required this.handles3d,
    required this.hot3d,
    required this.held3d,
    required this.neutral,
    required this.driven,
    required this.readout,
    required this.pointer,
    required this.readoutStyle,
    required this.plate,
  });

  @override
  void paint(Canvas canvas, Size size) {
    // What the move has caught, under the boxes so the edge that landed on it
    // stays legible, the way the Timeline draws its own.
    final caught = Paint()
      ..color = snapLine
      ..strokeWidth = 1;
    if (snapX case final x?) {
      canvas.drawLine(
          Offset(x, picture.top), Offset(x, picture.bottom), caught);
    }
    if (snapY case final y?) {
      canvas.drawLine(
          Offset(picture.left, y), Offset(picture.right, y), caught);
    }

    // The layer a click would take: the same box, drawn faintly. Under the
    // selection, so a selected box is never dimmed by a hover on top of it.
    final hovered = hover;
    if (hovered != null) {
      _boxOutline(canvas, hovered, accent.withValues(alpha: 0.35));
    }

    for (final box in selected) {
      _boxOutline(canvas, box, accent, _shift(box));
    }

    for (final handles in handlesFor) {
      if (!handles.wholeInFront) continue;
      final moved = _shift(handles);
      final corners = [for (final c in handles.corners) c + moved];
      // The rotation bar first, so the knob's outline draws over it.
      if (handles.showsHandle(GizmoHandle.rotate)) {
        final top = (corners[0] + corners[1]) / 2;
        final knob = handles.handleAt(GizmoHandle.rotate) + moved;
        canvas.drawLine(
          top,
          knob,
          Paint()
            ..color = accent
            ..strokeWidth = 1,
        );
        _knob(canvas, knob);
      }
      final angle = (handles.handleAt(GizmoHandle.topRight) -
              handles.handleAt(GizmoHandle.topLeft))
          .direction;
      for (final handle in GizmoHandle.scaling) {
        if (!handles.showsHandle(handle)) continue;
        _handle(canvas, handles.handleAt(handle) + moved, angle, accent);
      }
      // The pivot, which is now a handle in its own right: drawn as
      // the anchor's ring-and-cross rather than a square, so it never reads as
      // a ninth scale handle.
      paintAnchorMark(
          canvas, handles.handleAt(GizmoHandle.anchor) + moved, accent);
    }

    List<BridgeVertex> live(LayerBox box, String Function(int) keyOf,
            List<BridgeVertex> vertices, bool closed) =>
        (boxEdit?.call(box) ?? pathEdit)?.call(keyOf, vertices, closed) ??
        vertices;
    final everyPath = {for (final box in everyPathOf) box.id};
    for (final box in [
      for (final box in maskedBoxes)
        if (!everyPath.contains(box.id)) box,
      ...everyPathOf,
    ]) {
      final all = everyPath.contains(box.id);
      for (final mask in box.masks) {
        if (!all && !showsPath(box, mask.id, onlyPath)) continue;
        String keyOf(int i) => box.pointKey(mask.id, i);
        _pathOutline(
          canvas,
          box,
          live(box, keyOf, mask.vertices, mask.closed),
          mask.closed,
          keyOf,
          feather: stillHalfFeather(
              maskInHand?.id == mask.id ? maskInHand! : mask),
          colour: maskColour(mask, accent),
        );
      }
      // A shape layer's own art gets the same outline and the same vertices, so
      // drawn art can be seen point by point and corrected rather than redrawn.
      for (final item in all ? box.shapeContents.visibleDrawnPaths : box.offeredItems) {
        if (!all && !showsPath(box, item.id, onlyPath)) continue;
        String keyOf(int i) => box.pointKey(item.id, i, shape: true);
        _pathOutline(
          canvas,
          box,
          live(box, keyOf, item.vertices, item.closed),
          item.closed,
          keyOf,
          // Art coordinates, a bounding box away from the layer's own.
          art: true,
        );
      }
    }

    final frame = pointsBox;
    if (frame != null) {
      final accent = pointsBoxColour ?? this.accent;
      canvas.drawPath(
        Path()..addPolygon(frame.outline, true),
        Paint()
          ..color = accent
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1,
      );
      for (final h in frame.handles) {
        _handle(canvas, h, frame.across.direction, accent);
      }
      paintAnchorMark(canvas, frame.centre, accent);
    }

    for (final anchor in anchors) {
      paintAnchorMark(canvas, anchor, accent);
    }

    for (final box in motionPaths) {
      _motionPath(canvas, box);
    }

    final held = held3d;
    for (final set in handles3d) {
      final named = set.props.first;
      if (held != null && held.$1 != named) continue;
      paintGizmo3d(
        canvas,
        set.gizmo,
        turning: false,
        neutral: neutral,
        outline: surface,
        hot: hot3d?.$1 == named ? hot3d?.$2 : null,
        held: held?.$2,
        tint: set.driven ? driven : null,
      );
      if (set.ring case final ring?) {
        paintGizmo3d(
          canvas,
          ring,
          turning: true,
          neutral: neutral,
          outline: surface,
          hot: hot3d?.$1 == named ? hot3d?.$2 : null,
          held: held?.$2,
          tint: accent,
          only: 0,
        );
      }
    }
    if (addsAt case final at?) {
      canvas.drawRect(Rect.fromCenter(center: at, width: 9, height: 9),
          Paint()..color = surface);
      canvas.drawRect(Rect.fromCenter(center: at, width: 9, height: 9), Paint()
        ..color = accent
        ..style = PaintingStyle.stroke);
      final arm = Paint()..color = accent;
      canvas.drawRect(Rect.fromCenter(center: at, width: 5, height: 1), arm);
      canvas.drawRect(Rect.fromCenter(center: at, width: 1, height: 5), arm);
    }
    paintGizmoReadout(canvas, pointer, readout,
        style: readoutStyle, m: plate);

  }

  /// A layer's motion path (docs/07 §2.4): the sampled line, a dot per frame
  /// so their spacing reads as speed, a box per key — hollow when merely
  /// there, filled while in hand — and each key's tangent handles as a line to
  /// a hollow circle.
  void _motionPath(Canvas canvas, LayerBox box) {
    final path = box.motionPath;
    if (path == null) return;
    final line = Paint()
      ..color = accent
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1;
    for (final run in motionPathRuns(box)) {
      if (run.length >= 2) {
        canvas.drawPath(Path()..addPolygon(run, false), line);
      }
    }
    final points = motionPathScreen(box);
    canvas.drawPoints(
      PointMode.points,
      points,
      Paint()
        ..color = accent.withValues(alpha: 0.6)
        ..strokeWidth = 3
        ..strokeCap = StrokeCap.round,
    );
    final inHand = keyInHand;
    for (var i = 0; i < path.keys.length; i++) {
      final key = path.keys[i];
      if (!_keyInFront(box, key)) continue;
      final held = inHand != null && inHand.layer == box.id && inHand.index == i;
      final at = motionKeyScreen(box, key);
      final z = box.map.projected ? key.z : null;
      for (final side in HandleSide.values) {
        final raw = motionHandleOf(key, side);
        final h = held && inHand.side == side && raw != null
            ? compToScreen(box, raw[0], raw[1], z)
            : motionHandleScreen(box, i, side);
        if (h == null) continue;
        canvas.drawLine(at, h, line);
        canvas.drawCircle(h, 3, Paint()..color = surface);
        canvas.drawCircle(h, 3, line);
      }
      final rect = Rect.fromCenter(center: at, width: 6, height: 6);
      final filled = held && inHand.side == null;
      canvas.drawRect(rect, Paint()..color = filled ? accent : surface);
      canvas.drawRect(rect, line);
    }
  }

  /// How far a move in flight has carried [box] on screen. A box seen through
  /// a camera is drawn where the move puts it instead, since perspective
  /// makes a move more than a slide across the screen.
  Offset _shift(LayerBox box) => box.map.projected ? Offset.zero : moved;

  /// [box]'s outline moved by [shift]: a model's box edges, every other
  /// layer's corners.
  void _boxOutline(Canvas canvas, LayerBox box, Color colour,
      [Offset shift = Offset.zero]) {
    final edges = box.edges;
    if (edges == null) {
      return _outline(canvas, [for (final c in box.outline) c + shift], colour);
    }
    // The three edges round the far corner are drawn fainter, so the box
    // reads as a box and not as either of the two a wire cube can be.
    final owners = box.cubeOwners;
    final lit = owners.any(box.litOwners.contains);
    bool bright(int at) =>
        !lit || (at < owners.length && box.litOwners.contains(owners[at]));
    for (final back in const [true, false]) {
      for (final on in const [false, true]) {
        final path = Path();
        for (final (a, b, far, at) in edges) {
          if (far != back || bright(at) != on) continue;
          path
            ..moveTo(a.dx + shift.dx, a.dy + shift.dy)
            ..lineTo(b.dx + shift.dx, b.dy + shift.dy);
        }
        final alpha = colour.a * (back ? 0.4 : 1) * (on ? 1 : 0.4);
        canvas.drawPath(
          path,
          Paint()
            ..color = colour.withValues(alpha: alpha)
            ..strokeWidth = on && lit ? 1.5 : 1
            ..style = PaintingStyle.stroke,
        );
      }
    }
  }

  void _outline(Canvas canvas, List<Offset> corners, Color colour) {
    if (corners.length < 2) return;
    canvas.drawPath(
      Path()..addPolygon(corners, true),
      Paint()
        ..color = colour
        ..strokeWidth = 1
        ..style = PaintingStyle.stroke,
    );
  }

  /// A scale handle: a filled square with a hairline edge, so it reads on both
  /// a bright and a dark picture.
  void _handle(Canvas canvas, Offset at, double angle, Color accent) {
    final rect = Rect.fromCenter(
      center: Offset.zero,
      width: gizmoHandleSize,
      height: gizmoHandleSize,
    );
    canvas.save();
    canvas.translate(at.dx, at.dy);
    canvas.rotate(angle);
    canvas.drawRect(rect, Paint()..color = surface);
    canvas.drawRect(
      rect,
      Paint()
        ..color = accent
        ..strokeWidth = 1
        ..style = PaintingStyle.stroke,
    );
    canvas.restore();
  }

  /// One path over the picture, in the layer's own space put through its
  /// transform — so the outline sits on the pixels it belongs to however the
  /// layer is moved or turned.
  void _pathOutline(
    Canvas canvas,
    LayerBox box,
    List<BridgeVertex> vertices,
    bool closed,
    String Function(int index) keyOf, {
    bool art = false,
    List<double>? feather,
    Color? colour,
  }) {
    final accent = colour ?? this.accent;
    if (vertices.isEmpty) return;
    final projected = box.map.projected;
    final moved = _shift(box);
    // A selected point follows the pointer while it is being dragged, so the
    // path bends live rather than jumping on release. Seen through a camera
    // the drag is carried on the layer, where the release writes it.
    final drag = projected
        ? pointDeltaIn(box, pointNudge, from: pointFrom)
        : Offset.zero;
    bool picked(int i) => selectedPoints.contains(keyOf(i));
    Offset nudgeFor(int i) =>
        picked(i) && !projected ? pointNudge : Offset.zero;
    Offset onLayer(int i, double dx, double dy) {
      final v = vertices[i];
      final n = picked(i) ? drag : Offset.zero;
      return Offset(v.x + dx + n.dx, v.y + dy + n.dy);
    }

    Offset screen(double x, double y) =>
        art ? box.shapePoint(x, y) : box.map.toScreen(x, y);
    Offset shown(Offset p) => screen(p.dx, p.dy) + moved;
    // How far in front of the eye a point of the path is, on the layer.
    double depth(Offset p) => art
        ? box.map.depthOf(p.dx - box.artOrigin.dx, p.dy - box.artOrigin.dy)
        : box.map.depthOf(p.dx, p.dy);
    bool seen(int i) => depth(onLayer(i, 0, 0)) > viewerNear;
    Offset at(int i) => shown(onLayer(i, 0, 0)) + nudgeFor(i);
    Offset out(int i) => shown(onLayer(
            i, vertices[i].tanOutX, vertices[i].tanOutY)) +
        nudgeFor(i);
    Offset into(int i) =>
        shown(onLayer(i, vertices[i].tanInX, vertices[i].tanInY)) +
        nudgeFor(i);

    canvas.drawPath(
      projected
          ? _walkedPath(vertices, closed, onLayer, shown, depth)
          : bezierPath(
              count: vertices.length,
              at: at,
              tangentOut: out,
              tangentIn: into,
              closed: closed,
            ),
      Paint()
        ..color = accent
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );

    // **How wide the soft edge is, either side of the path**. A pair
    // of dimmer lines rather than a second solid one, because they are a guide
    // to a width and not a path anybody can grab: they say where the feather
    // reaches, which is the only way a feather that varies from point to point
    // can be seen before the frame is drawn.
    if (feather != null &&
        vertices.length >= 2 &&
        Iterable<int>.generate(vertices.length).every(seen)) {
      final perPx = (screen(1, 0) - screen(0, 0)).distance;
      final segments = closed ? vertices.length : vertices.length - 1;
      final inside = <Offset>[];
      final outside = <Offset>[];
      for (var i = 0; i < segments; i++) {
        final j = (i + 1) % vertices.length;
        final (p0, p1, p2, p3) = (at(i), out(i), into(j), at(j));
        const steps = 12;
        for (var step = 0; step <= steps; step++) {
          final t = step / steps;
          final u = 1 - t;
          final p = p0 * (u * u * u) +
              p1 * (3 * u * u * t) +
              p2 * (3 * u * t * t) +
              p3 * (t * t * t);
          // The cubic's own derivative gives the direction the edge runs in,
          // and the feather is measured square to it.
          final d = (p1 - p0) * (3 * u * u) +
              (p2 - p1) * (6 * u * t) +
              (p3 - p2) * (3 * t * t);
          if (d.distance < 1e-6) continue;
          final normal = Offset(-d.dy, d.dx) / d.distance;
          final half =
              (feather[i] + (feather[j] - feather[i]) * t) * perPx;
          inside.add(p - normal * half);
          outside.add(p + normal * half);
        }
      }
      final guide = Paint()
        ..color = accent.withValues(alpha: 0.35)
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1;
      for (final band in [inside, outside]) {
        if (band.length < 2) continue;
        canvas.drawPath(Path()..addPolygon(band, closed), guide);
      }
    }

    // A selected point's handles: a line out to each, ending in a dot that
    // can be dragged. A handle folded into its point has nothing to show.
    final stem = Paint()
      ..color = accent
      ..strokeWidth = 1;
    for (var i = 0; i < vertices.length; i++) {
      if (!seen(i) || !picked(i)) continue;
      final v = vertices[i];
      for (final (tan, end) in [
        (Offset(v.tanInX, v.tanInY), into(i)),
        (Offset(v.tanOutX, v.tanOutY), out(i)),
      ]) {
        if (tan.distance < 1e-9) continue;
        canvas.drawLine(at(i), end, stem);
        canvas.drawCircle(end, 3, Paint()..color = surface);
        canvas.drawCircle(
            end,
            3,
            Paint()
              ..color = accent
              ..strokeWidth = 1
              ..style = PaintingStyle.stroke);
      }
    }

    // Every vertex, so a path can be seen point by point: hollow when
    // it is merely there, filled when it is selected — the same "outline means
    // available, fill means chosen" the keyframe diamonds use.
    for (var i = 0; i < vertices.length; i++) {
      if (!seen(i)) continue;
      final selected = selectedPoints.contains(keyOf(i));
      final rect = Rect.fromCenter(center: at(i), width: 6, height: 6);
      canvas.drawRect(rect, Paint()..color = selected ? accent : surface);
      if (!selected) {
        canvas.drawRect(
          rect,
          Paint()
            ..color = accent
            ..strokeWidth = 1
            ..style = PaintingStyle.stroke,
        );
      }
    }
  }

  /// A path through a camera. Perspective bends a curve the way it bends the
  /// layer, so each span is walked on the layer and every step is put through
  /// the camera, rather than the handles alone. Steps behind the eye are cut
  /// out, the line ending a hair in front of it.
  Path _walkedPath(
    List<BridgeVertex> vertices,
    bool closed,
    Offset Function(int i, double dx, double dy) onLayer,
    Offset Function(Offset layerPoint) shown,
    double Function(Offset layerPoint) depth,
  ) {
    final path = Path();
    final spans = closed && vertices.length > 1
        ? vertices.length
        : vertices.length - 1;
    Offset? last;
    var lastDepth = 0.0;
    var drawing = false;
    var whole = true;
    void step(Offset p) {
      final d = depth(p) - viewerNear;
      if (d < 0) whole = false;
      final was = last;
      if (was != null && (d >= 0) != (lastDepth >= 0)) {
        final cut = shown(was + (p - was) * (lastDepth / (lastDepth - d)));
        if (drawing) {
          path.lineTo(cut.dx, cut.dy);
        } else {
          path.moveTo(cut.dx, cut.dy);
        }
        drawing = d >= 0;
      }
      if (d >= 0) {
        final at = shown(p);
        if (drawing) {
          path.lineTo(at.dx, at.dy);
        } else {
          path.moveTo(at.dx, at.dy);
          drawing = true;
        }
      }
      last = p;
      lastDepth = d;
    }

    step(onLayer(0, 0, 0));
    for (var i = 0; i < spans; i++) {
      final j = (i + 1) % vertices.length;
      final p0 = onLayer(i, 0, 0);
      final p1 = onLayer(i, vertices[i].tanOutX, vertices[i].tanOutY);
      final p2 = onLayer(j, vertices[j].tanInX, vertices[j].tanInY);
      final p3 = onLayer(j, 0, 0);
      // A step for every eight pixels the span reaches on screen, up to
      // sixteen: a small path needs few, and a big shape layer's many spans
      // stay cheap.
      final reach = (shown(p1) - shown(p0)).distance +
          (shown(p2) - shown(p1)).distance +
          (shown(p3) - shown(p2)).distance;
      final steps = reach.isFinite ? (reach / 8).ceil().clamp(1, 16) : 16;
      for (var k = 1; k <= steps; k++) {
        final t = k / steps;
        final u = 1 - t;
        step(p0 * (u * u * u) +
            p1 * (3 * u * u * t) +
            p2 * (3 * u * t * t) +
            p3 * (t * t * t));
      }
    }
    if (whole && closed && vertices.length > 1) path.close();
    return path;
  }

  void _knob(Canvas canvas, Offset at) {
    canvas.drawCircle(at, gizmoHandleSize / 2, Paint()..color = surface);
    canvas.drawCircle(
      at,
      gizmoHandleSize / 2,
      Paint()
        ..color = accent
        ..strokeWidth = 1
        ..style = PaintingStyle.stroke,
    );
  }

  @override
  bool shouldRepaint(_GizmoPainter old) => true;
}
