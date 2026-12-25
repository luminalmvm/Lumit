import 'dart:math' show max, min;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';
import '../state/timeline_media.dart';
import '../widgets/controls.dart' show EdgeReveal, ThemeScope;
import '../l10n/strings.dart';
import '../state/timeline_columns.dart';
import '../widgets/zoom_anchored_scroll.dart';
import 'graph_panel.dart' show DrivenParam;
import 'clip_artwork_binding.dart';
import 'artwork_edit_target.dart';
import 'layer_fold_frb.dart';
import 'animation_lanes.dart' show childLaneKeys;
import 'graph_maths.dart' show rowKeysOf;
import 'timeline_group_row_frb.dart';
import 'timeline_layer_drag.dart';

export 'timeline_layer_drag.dart';

part 'timeline_property_list.dart';

/// The layer-number column, shared by the column header's `#` and the muted
/// mono number under it so the two stack. Three digits of the 10px mono, so a
/// comp of a hundred layers or more still writes each number on one line.
const double numberCellWidth = 19;

/// How thick a scrollbar thumb is — 7 (docs/15 §12A.6, where it is
/// named for the graph side's horizontal bar; the lanes' bar carries the same
/// one, so the two modes do not swap bar shapes on the switch).
///
/// **The vertical thumbs in the gutters are the same 7** (§6.15). They were
/// whatever [scrollGutterWidth] left after a 3px margin each side, which came
/// out 6 — one pixel thinner than the bar along the bottom of the very same
/// view, for no reason beyond the two being written in different units. The
/// gutter keeps its width; the thumb is centred in it. That is the Studio
/// literal the tests measure against; the gutter itself reads
/// `density.scrollbar`.
const double scrollbarThickness = 7;

/// Where something [size] across starts when it is centred in [extent] **on
/// whole pixels**: an odd remainder is floored rather than split.
///
/// Half a pixel off centre cannot be seen; half a pixel across the grid can.
/// A filled block draws its edge grey ([scrollbarThickness] in a 12px gutter,
/// §6.15) and a glyph's strokes smear — and where the glyph carries the icon
/// set's own half-pixel nudge onto the grid, a fractional base moves
/// it back off again, which is the switch column's drift (§6.20).
double wholePixelInset(double extent, double size) =>
    ((extent - size) / 2).floorToDouble().clamp(0.0, extent);

/// Half a keyframe's height on a property's own lane, the same in Layers
/// mode and in Keys mode: a 7px square stood on its point.
const double laneKeyHalf = 5;

/// How a key is drawn: the shape says its interpolation (§12A.1 — **diamond
/// linear, hourglass bezier, square hold**), which is what lets a lane of keys
/// be read rather than merely counted.
enum KeyShape { diamond, hourglass, square }

/// One side of a key's interpolation as a shape. Each side answers for its own
/// half of the mark, so nothing here has to choose between them: a key
/// that eases in and holds out is half hourglass and half square, which is the
/// truth about it and was previously unsayable.
/// An **automatic** side is an eased one — the hourglass half — because that
/// is what the shape says: the movement is curved through this key. Which of
/// the three tangent modes shaped the curve is not a lane's business; the mark
/// says how the motion runs, not who decided it.
KeyShape keyShapeOfSide(BridgeSideInterp side) => switch (side) {
      BridgeSideInterp_Hold() => KeyShape.square,
      BridgeSideInterp_Bezier() ||
      BridgeSideInterp_Auto() ||
      BridgeSideInterp_Dynamic() =>
        KeyShape.hourglass,
      _ => KeyShape.diamond,
    };

/// [key]'s two halves: the shape of the interpolation coming **in** to it, and
/// of the one going **out**. The mark is split at its vertical centre and each
/// half drawn from its own side.
(KeyShape, KeyShape) keyShapeOf(BridgeKeyframe key) =>
    (keyShapeOfSide(key.interpIn), keyShapeOfSide(key.interpOut));

/// One side of one key's mark: [shape]'s left half when [left], its right half
/// otherwise, standing [half] above and below [mid] and split down the line at
/// [x].
///
/// **Every shape is the same height** — that is what makes a lane of mixed
/// keys read as one row of marks rather than as a row that also changes size.
/// Only the diamond is as wide as it is tall; the other two take the drawing's
/// narrower 8-in-11 box, which is what keeps a hold key from reading as a
/// diamond that failed to turn.
///
/// Top level, and returning the path rather than drawing it, so the geometry
/// can be asked questions directly: what a mark's halves are is a claim about
/// shapes, and reading it back out of a rendered lane would be measuring the
/// renderer.
Path keyHalfPath(KeyShape shape, double x, double mid, double half,
    {required bool left}) {
  final w =
      (shape == KeyShape.diamond ? half : half * 8 / 11) * (left ? -1.0 : 1.0);
  return switch (shape) {
    KeyShape.diamond => Path()
      ..moveTo(x, mid - half)
      ..lineTo(x + w, mid)
      ..lineTo(x, mid + half)
      ..close(),
    KeyShape.square => Path()
      ..addRect(Rect.fromLTRB(
          left ? x + w : x, mid - half, left ? x : x + w, mid + half)),
    // Two triangles tip to tip: half an hourglass is still two triangles,
    // meeting at the centre point the whole mark is split on. Two subpaths
    // rather than one outline, because a polygon drawn through its own pinch
    // point fills the wrong side of itself.
    KeyShape.hourglass => Path()
      ..moveTo(x + w, mid - half)
      ..lineTo(x, mid - half)
      ..lineTo(x, mid)
      ..close()
      ..moveTo(x + w, mid + half)
      ..lineTo(x, mid + half)
      ..lineTo(x, mid)
      ..close(),
  };
}

double _keyHalfWidth(KeyShape shape, double half) =>
    shape == KeyShape.diamond ? half : half * 8 / 11;

/// The outer boundary of [shape]'s half, walked from the mark's **top centre**
/// down its own side to the mark's **bottom centre**. The two ends are on the
/// centre line; nothing between them is, save an hourglass's pinch.
List<Offset> _keyHalfOutline(KeyShape shape, double x, double mid, double half,
    {required bool left}) {
  final w = _keyHalfWidth(shape, half) * (left ? -1.0 : 1.0);
  return switch (shape) {
    KeyShape.diamond => [
        Offset(x, mid - half),
        Offset(x + w, mid),
        Offset(x, mid + half),
      ],
    KeyShape.square => [
        Offset(x, mid - half),
        Offset(x + w, mid - half),
        Offset(x + w, mid + half),
        Offset(x, mid + half),
      ],
    KeyShape.hourglass => [
        Offset(x, mid - half),
        Offset(x + w, mid - half),
        Offset(x, mid),
        Offset(x + w, mid + half),
        Offset(x, mid + half),
      ],
  };
}

/// A whole key's mark as **one path with no interior edge on the centre line**
/// — the thing that is actually painted (§5 of docs/impl/timeline-interaction).
///
/// Drawing the two halves as two paths looked right in the geometry and wrong
/// on the screen: the renderer anti-aliases each path against the ground on its
/// own, so along the shared centre line two half-covered edges met and the
/// ground showed through the pair as a hairline seam down the middle of every
/// mark — including the plain diamonds, where there is no seam to draw at all.
///
/// So the pair is composed before it is painted. A **same-shape** pair is
/// simply the whole shape's own contour. A **mixed** pair is the union of the
/// two halves as one contour: down the left half's outer boundary from top
/// centre, back up the right half's, crossing the centre line only at the top
/// and the bottom (and at an hourglass half's pinch, where the contour turns
/// through a point rather than drawing along the line).
///
/// The **hourglass/hourglass** pair keeps its two triangles: they meet at one
/// point, and two subpaths of one path that share a point draw no seam.
/// [keyHalfPath] stays as the geometry oracle — what each half *is* — while
/// this is what the canvas gets.
Path keyMarkPath((KeyShape, KeyShape) pair, double x, double mid, double half) {
  final (into, out) = pair;
  if (into == out) {
    final w = _keyHalfWidth(into, half);
    return switch (into) {
      KeyShape.diamond => Path()
        ..moveTo(x, mid - half)
        ..lineTo(x + w, mid)
        ..lineTo(x, mid + half)
        ..lineTo(x - w, mid)
        ..close(),
      KeyShape.square => Path()
        ..addRect(Rect.fromLTRB(x - w, mid - half, x + w, mid + half)),
      KeyShape.hourglass => Path()
        ..moveTo(x - w, mid - half)
        ..lineTo(x + w, mid - half)
        ..lineTo(x, mid)
        ..close()
        ..moveTo(x - w, mid + half)
        ..lineTo(x + w, mid + half)
        ..lineTo(x, mid)
        ..close(),
    };
  }
  final down = _keyHalfOutline(into, x, mid, half, left: true);
  // Reversed, so it walks bottom centre back up to top centre; its first point
  // is the left half's last and its last is the moveTo, so both are dropped.
  final up = _keyHalfOutline(out, x, mid, half, left: false).reversed.toList();
  final path = Path()..moveTo(down.first.dx, down.first.dy);
  for (final p in [...down.skip(1), ...up.sublist(1, up.length - 1)]) {
    path.lineTo(p.dx, p.dy);
  }
  return path..close();
}

/// How much one step of the zoom is worth — a press of `=` / `-`, or a click
/// on one of the landscapes flanking the slider (§6.5). A doubling, which is
/// what After Effects' own keys do: the wheel's gentler notch is for a hand
/// that can keep rolling, and a discrete step is one jump.
const double zoomKeyStep = 2;

/// The zoom one step [inward] (or out) of [zoom], within the range the slider
/// covers — the whole composition at 1, [maxZoom] at the far end.
double zoomNudged(double zoom,
        {required bool inward, required double maxZoom}) =>
    (inward ? zoom * zoomKeyStep : zoom / zoomKeyStep)
        .clamp(1.0, maxZoom < 1 ? 1.0 : maxZoom);

typedef ClipLane = ({BridgeClip clip, int label, int slot, int count});

/// One layer as **both halves of the table see it**: the rows it shows, the
/// room an open Sequence view wants, and the height those come to.
///
/// The outline and the lane area are still two widget trees, and they have to
/// be: they sit in two scroll views, and only the lane half rebuilds when the
/// zoom moves. What they must never be is two *opinions*. Each half
/// used to walk [layerFoldRows] for itself, test `open` for itself and look up
/// `sequenceExtra` for itself, and the table was level only because all three
/// pairs happened to agree — a layer could grow a row on one side and not the
/// other, and nothing would say so. Decided once here, the halves can differ in
/// what they draw but not in what a layer *is*.
class LayerRow {
  final BridgeLayerEntry entry;

  /// The layer's id as a string, which is the key everything else is filed
  /// under — worked out once rather than at each of the dozen places that
  /// wanted it.
  final String id;

  final bool open;

  /// The rows this layer's fold-out has, open or shut.
  ///
  /// Held for a shut layer too, because snapping wants them: a keyframe is
  /// somewhere in time whether or not its row is on screen, and a key drag or
  /// a razor cut can land on it either way (`_snapTargets`). Everything
  /// that *draws* reads [drawnRows] instead — the one place that difference is
  /// written down, rather than an `open` test remembered at each of five call
  /// sites.
  final List<LayerFoldRow> foldRows;
  final Map<LayerFoldRow, bool> laneGroups;
  final bool layerPropertiesOpen;
  final Map<LayerFoldRow, ClipArtworkBinding> artwork;
  final Map<LayerFoldRow, TimelineProperty> presentation;
  final Set<String> openClips;
  final Map<String, BridgeClip> placements;

  BridgeClip? clipOf(LayerFoldRow row) {
    if (placements.isEmpty) return null;
    final id = artwork[row]?.target.clip ?? presentation[row]?.clip?.id;
    return placements[id == null ? pathOf(row).split('/').first : clipFoldPrefix(id)];
  }

  List<LayerFoldRow> get drawnRows => open ? foldRows : const [];

  final Map<LayerFoldRow, List<LayerFoldRow>> shared;

  Iterable<LayerFoldRow> members(LayerFoldRow row) => shared[row] ?? [row];

  Iterable<LayerFoldRow> get laneRows =>
      shared.isEmpty ? drawnRows : drawnRows.expand(members);

  LayerFoldRow? atFrame(LayerFoldRow row, num frame) {
    final lane = shared[row];
    if (lane == null) return row;
    for (final part in lane) {
      final clip = presentation[part]?.clip;
      if (clip != null && frame >= clip.startFrame && frame < clip.endFrame) return part;
    }
    return null;
  }

  bool covers(LayerFoldRow part, double frame, double fps) {
    final clip = clipOf(part);
    if (clip == null) return true;
    if (frame >= clip.startFrame && frame < clip.endFrame) return true;
    final keys = keysOf(part);
    if (keys.isEmpty) return false;
    return frame < clip.startFrame
        ? frame >= laneKeyFrame(keys.first, fps)
        : frame <= laneKeyFrame(keys.last, fps);
  }

  LayerFoldRow? atLane(LayerFoldRow row, double frame, double fraction,
      double fps, double perFrame) {
    final layout = bands(row, fps, perFrame);
    for (final part in members(row)) {
      final band = layout[part];
      if (band != null && (fraction * band.count).floor() != band.slot) continue;
      if (covers(part, frame, fps)) return part;
    }
    return null;
  }

  ClipLane? _owner(LayerFoldRow part, int slot, int count) {
    final clip = clipOf(part);
    return clip == null ? null : (clip: clip, label: entry.info.label, slot: slot, count: count);
  }

  Map<LayerFoldRow, ClipLane?> bands(LayerFoldRow row, double fps, double perFrame) {
    final parts = shared[row];
    if (parts == null) return const {};
    final intervals = <({LayerFoldRow part, double first, double last})>[];
    for (final part in parts) {
      final keys = keysOf(part);
      if (keys.isEmpty) continue;
      final clip = clipOf(part);
      final first = laneKeyFrame(keys.first, fps);
      final last = laneKeyFrame(keys.last, fps) + 12 / max(0.000001, perFrame);
      intervals.add((part: part, first: min(first, clip?.startFrame.toDouble() ?? first),
          last: max(last, clip?.endFrame.toDouble() ?? last)));
    }
    intervals.sort((a, b) {
      final order = a.first.compareTo(b.first);
      if (order != 0) return order;
      return (clipOf(a.part)?.startFrame ?? 0).compareTo(clipOf(b.part)?.startFrame ?? 0);
    });
    final slots = <LayerFoldRow, int>{};
    final counts = <LayerFoldRow, int>{};
    final ends = <double>[];
    var start = 0;
    void finish(int end) {
      for (var i = start; i < end; i++) {
        counts[intervals[i].part] = ends.length;
      }
      start = end;
      ends.clear();
    }
    var until = double.negativeInfinity;
    for (final (i, span) in intervals.indexed) {
      if (span.first >= until) finish(i);
      final end = span.last;
      until = max(until, end);
      final free = ends.indexWhere((x) => x <= span.first);
      slots[span.part] = free < 0 ? ends.length : free;
      if (free < 0) {
        ends.add(end);
      } else {
        ends[free] = end;
      }
    }
    finish(intervals.length);
    return {
      for (final part in parts)
        part: _owner(part, slots[part] ?? 0, counts[part] ?? 1),
    };
  }

  Widget? lane(LayerFoldRow row, double fps, double perFrame,
      Widget? Function(LayerFoldRow, ClipLane?) build) {
    final parts = shared[row];
    if (parts == null) return build(row, _owner(row, 0, 1));
    final layout = bands(row, fps, perFrame);
    return Stack(fit: StackFit.expand, children: [
      for (final part in parts)
        KeyedSubtree(key: ValueKey(pathOf(part)), child:
            build(part, layout[part]) ?? const SizedBox.shrink()),
    ]);
  }

  bool ownsPath(String path) => isUnderPath(id, path) ||
      path.startsWith('c:') && openClips.contains(path.split('/').first) ||
      path.startsWith('c:') && artwork.values.any(
          (binding) => isUnderPath(binding.placement.propertyRoot, path));

  String pathOf(LayerFoldRow row) {
    final binding = artwork[row];
    if (binding == null) return foldRowPath(id, row);
    return binding.placement.propertyPath(
        foldRowPath(binding.layer.internallayerId.toString(), row));
  }

  List<BridgeKeyframe> keysOf(LayerFoldRow row) =>
      keysOnProgramme(row, laneKeysOf(row));

  List<BridgeKeyframe> foldedKeysOf(LayerFoldRow row) {
    if (laneGroups[row] == false) {
      return keysOnProgramme(row, childLaneKeys(animationAxes(row)));
    }
    if (row is FoldAnimationRow && !row.weight && !row.expanded) {
      return keysOnProgramme(row, rowKeysOf([row.lane.weight]));
    }
    return const [];
  }

  List<BridgeKeyframe> keysOnProgramme(
      LayerFoldRow row, List<BridgeKeyframe> keys) {
    final binding = artwork[row];
    if (binding == null || keys.isEmpty) return keys;
    final clip = clipOf(row);
    if (clip == null || clip.retimed && clip.endFrame <= clip.startFrame) return const [];
    final value = binding.placement.onProgrammeClock(BridgeScalar.keyframed(keys),
        placement: (entry: entry, clip: clip));
    return (value as BridgeScalar_Keyframed).field0;
  }

  /// How much taller an open Sequence view makes this row, or null
  /// when the layer has no view open. **The outline reserves exactly the room
  /// the lanes draw the view in**, or every row below sits at a different
  /// height on the two sides.
  final double? sequenceExtra;

  /// A caption layer: [sequenceExtra], when set, is its row of captions
  /// under the bar rather than a Sequence view standing in for the bar.
  final bool captions;

  /// Whether this layer's source carries sound, and whether it has a picture
  /// to show. What the switches column reads to draw only the switches
  /// this layer can actually use: no audible switch on a solid that has never
  /// made a sound, no visibility switch on a music track that has never shown
  /// anything.
  ///
  /// Carried here, decided once by the panel, because answering either means
  /// probing the media — a cost that must stay out of a row's build.
  final bool hasAudio;
  final bool hasPicture;

  /// What one row of this layer measures — `t.density.laneRow`.
  ///
  /// **Carried, not looked up.** This is a plain description of a row, built
  /// once for the whole panel and read by the maths that has no `BuildContext`
  /// to ask: the row seams, the box-select catch, the drag slots. Handing it
  /// the number at the one place a row is made keeps the density in the theme
  /// where it belongs, and keeps every reader of a row answering with the same
  /// arithmetic.
  final double rowHeight;

  /// Every keyframe anywhere on this layer, for the diamonds its **own** row
  /// draws while it is shut (§12A.1). Empty while the layer is open: each
  /// property then draws its own on its own lane, and saying it twice would
  /// put a small diamond behind every large one.
  final List<BridgeKeyframe> summaryKeys;

  /// The **layer group's header row**, when this layer is the topmost member of
  /// one, or null for every other layer.
  ///
  /// Carried on the carrier layer rather than standing as a row of its own,
  /// which is what let groups arrive without touching the drag arithmetic, the
  /// row seams or either half's window: `rows` is still one entry per visible
  /// layer, and the header is simply drawn above its carrier's row inside the
  /// carrier's own block.
  final GroupHeader? groupHeader;

  /// The header's own fold-out: its effect headings and their
  /// parameter rows, riding the carrier's block exactly as the header itself
  /// does — so the drag arithmetic and both halves' windows still see one
  /// entry per visible layer. Empty for every layer that carries no header,
  /// and for a header with an empty wardrobe.
  final List<LayerFoldRow> groupFoldRows;

  List<LayerFoldRow> get drawnGroupRows =>
      (groupHeader?.fxOpen ?? false) ? groupFoldRows : const [];

  const LayerRow({
    required this.entry,
    required this.id,
    required this.open,
    required this.layerPropertiesOpen,
    required this.foldRows,
    this.laneGroups = const {},
    this.artwork = const {},
    this.presentation = const {},
    this.openClips = const {},
    this.placements = const {},
    this.shared = const {},
    required this.rowHeight,
    this.summaryKeys = const [],
    required this.sequenceExtra,
    this.captions = false,
    this.hasAudio = false,
    this.hasPicture = true,
    this.groupHeader,
    this.groupFoldRows = const [],
  });

  /// Whether the layer's **own** row draws at all. A shut group's carrier
  /// draws the header and nothing else — its bar, its switches and its
  /// fold-out are what the fold hid, along with the members below it.
  bool get bodyDrawn => !(groupHeader?.folded ?? false);

  double get groupHeight =>
      groupHeader == null ? 0 : rowHeight * (1 + drawnGroupRows.length);

  double get propertiesTop =>
      groupHeight + (bodyDrawn ? rowHeight + (sequenceExtra ?? 0) : 0);

  double get height =>
      propertiesTop + (bodyDrawn ? rowHeight * drawnRows.length : 0);
}

/// Where a comp's groups land on its rows: the header each carrier layer
/// draws, and the layers a shut fold takes off the list.
///
/// **Both answers in one walk, decided once for the panel.** The two are the
/// same question asked from either end — which layer carries a band, and which
/// layers that band swallowed — and answering them apart is how the outline and
/// the lanes end up disagreeing about how many rows a comp has.
///
/// The engine has already resolved each group to the unbroken run it actually
/// draws over (`BridgeLayerGroup.members`, in stack order), so there is no
/// membership arithmetic here at all: the first member carries the header, and
/// a shut fold hides every member including that one's own row.
({Map<String, GroupHeader> headers, Set<String> hidden}) groupFolds({
  required List<BridgeLayerGroup> groups,
  required Set<String> folded,
  Set<String> fxOpen = const {},
}) {
  final headers = <String, GroupHeader>{};
  final hidden = <String>{};
  for (final g in groups) {
    if (g.members.isEmpty) continue;
    final shut = folded.contains(g.id.toString());
    headers[g.members.first.toString()] =
        GroupHeader(g, shut, fxOpen: fxOpen.contains(g.id.toString()));
    if (shut) {
      // Every member but the first: the first stays in the list as the row
      // the header is drawn on, with its own body standing down.
      for (final m in g.members.skip(1)) {
        hidden.add(m.toString());
      }
    }
  }
  return (headers: headers, hidden: hidden);
}

/// How faint a dimmed row is drawn ([LayerRow.dimmed]): read, not
/// touched - the same fade a row wears while it is being dragged.
const double dimmedRowOpacity = 0.4;

/// [child] as a dimmed row draws it when [dimmed]: faded and deaf to the
/// pointer, on both halves of the table, so the outline and the lanes cannot
/// fade one side and not the other.
Widget dimmedIf(bool dimmed, Widget child) => dimmed
    ? IgnorePointer(child: Opacity(opacity: dimmedRowOpacity, child: child))
    : child;

/// What a column group is called — in its header, and on the bottom bar's
/// toggle for it, which must name the same thing the header does.
/// **The same words the column headers carry** (§12A.1): Switches, Modes,
/// Parent — the mockup's own bottom-bar row.
String columnGroupLabel(TimelineGroup group) => switch (group) {
      TimelineGroup.switches => l10n.columnSwitches,
      TimelineGroup.identity => l10n.columnLayer,
      TimelineGroup.render => l10n.columnModes,
      TimelineGroup.compose => l10n.columnMatteBlend,
      TimelineGroup.parent => l10n.columnParent,
      TimelineGroup.timings => l10n.tipRenderTime,
    };

bool hasTimelineClips(BridgeLayerEntry entry) => entry.info.clips.isNotEmpty;

/// [reveal] names the layers drawn **filtered**, and by which rule: each builds
/// its fold-out as though every twirl in it were down, and then keeps only the
/// rows that answer ([revealFoldRows]). A layer with nothing qualifying comes
/// back shut. [revealFolds] holds the folds changed by hand since.
///
/// Three things ask for it. The **Animated filter** (6.43) asks for the
/// whole comp, and passes [everyLayerKeyframed]. A single **`U`** asks for the
/// layers it just revealed and no others, so that opening one layer's
/// keyed rows does not quietly filter every other layer on the panel. The
/// **Animation ▸ Reveal** rows ask the same of the selection, with the
/// wider filters. [compWidth]/[compHeight] ride along for the widest of them,
/// which is the only one that needs to know where an unmoved layer sits.
List<LayerRow> layerRows({
  required List<BridgeLayerEntry> layers,
  required Set<String> open,
  required double rowHeight,
  required Map<String, bool> hasAudio,
  Set<UuidValue> audioOnly = const {},
  Map<String, double> sequenceExtra = const {},
  Map<String, List<BridgeClip>> cutClips = const {},
  ClipArtworkBinding? Function(BridgeLayerEntry, BridgeClip)? clipArtwork,
  Map<String, ClipRevealRows> cutClipReveal = const {},
  bool cutLayout = false,
  Map<String, NamedReveal> namedReveals = const {},
  Set<String> captionLayers = const {},
  Map<String, Map<String, DrivenParam>> driven = const {},
  Map<String, String> busNames = const {},
  Map<String, RevealFilter> reveal = const {},
  Map<String, bool> revealFolds = const {},
  Set<String> lanesShut = const {},
  Set<String> revealPicked = const {},
  Map<String, GroupHeader> groupHeaders = const {},
  double compWidth = 0,
  double compHeight = 0,
}) {
  final out = <LayerRow>[];
  for (final entry in layers) {
    final id = entry.layer.internallayerId.toString();
    final filter = reveal[id];
    final sounds = entry.info.sourceSound ?? hasAudio[id] ??
        (entry.info.kind == BridgeLayerKind.audio || entry.info.kind == BridgeLayerKind.bus);
    final clips = cutLayout || sequenceExtra.containsKey(id)
        ? cutClips[id] ?? const <BridgeClip>[] : const <BridgeClip>[];
    final browseLayer = filter != null || open.contains(id);
    final list = browseLayer || clips.isNotEmpty
        ? _TimelinePropertyList() : const _TimelinePropertyList.empty();
    if (browseLayer) {
      final rows = layerFoldRows(
        entry: entry,
        open: filter == null ? open : everyFoldPath,
        inlineEffects: true,
        hasAudio: sounds,
        driven: driven[id] ?? const {},
        busNames: busNames,
      );
      final named = namedReveals[id];
      final visible = filter == null ? rows : withRevealFolds(
          revealFoldRows(rows, filter,
              compWidth: compWidth, compHeight: compHeight, layerId: id,
              picked: named?.paths ?? revealPicked), revealFolds, id);
      list.append(visible, filter, entry.info.name, action: named?.action);
    }
    final layerOpen = filter == null ? open.contains(id) : list.rows.isNotEmpty;
    final multiple = clips.length > 1 && !identical(reveal, everyLayerKeyframed);
    final manual = multiple && clips.every((clip) =>
        !cutClipReveal.containsKey(clipFoldPrefix(clip.id)));
    final together = multiple && clips.every((clip) {
      final query = cutClipReveal[clipFoldPrefix(clip.id)];
      return query != null && query.action != 'reveal.effects' && query.action != 'reveal.masks';
    });
    if (manual) {
      list.common([for (final clip in clips) (entry: entry, clip: clip)], open.contains, heading: true);
    }
    for (final placement in manual ? const <BridgeClip>[] : clips) {
      final prefix = clipFoldPrefix(placement.id);
      final animated = identical(reveal, everyLayerKeyframed);
      final binding = clipArtwork?.call(entry, placement);
      final ClipRevealRows? query;
      if (animated) {
        final source = binding == null ? null : artworkTimelineRows(
            binding.placement, open: const {}, reveal: RevealFilter.keyframed);
        query = (filter: RevealFilter.keyframed, action: null, picked: const {},
            artwork: source?.isNotEmpty == true ? source : null);
      } else {
        query = cutClipReveal[prefix];
      }
      final placementRows = query == null
          ? clipFoldRows(clip: placement, open: open, programmeLayer: entry)
          : revealedClipRows(entry, placement, query.filter,
              folds: revealFolds, width: compWidth, height: compHeight,
              picked: query.picked,
              keepHeader: query.artwork != null);
      if (placementRows.isEmpty) continue;
      final heading = placementRows.first as FoldGroupRow;
      final start = list.rows.length;
      final showHeading = !together && (query == null || clips.length > 1 || layerOpen);
      if (showHeading) {
        list.heading(heading, placement, clips.length > 1);
      }
      if (!heading.open) continue;
      list.openClips.add(prefix);
      if (binding != null && (query == null || query.artwork != null)) {
        final root = binding.placement.propertyRoot;
        final source = query == null
            ? artworkTimelineRows(binding.placement, open: {
                for (final path in open)
                  if (path.startsWith('$root/')) binding.placement.layerPath(path),
              })
            : withRevealFolds(query.artwork!, {
                for (final e in revealFolds.entries)
                  if (e.key.startsWith('$root/')) binding.placement.layerPath(e.key): e.value,
              }, binding.layer.internallayerId.toString());
        list.append(source, query?.filter, heading.label, action: query?.action,
            clip: placement, binding: binding, indented: showHeading);
      }
      list.append(placementRows.sublist(1), query?.filter, heading.label,
          action: query?.action, clip: placement, indented: showHeading);
      if (together) list.share(start, placement);
    }
    if (together && list.openClips.isNotEmpty) {
      list.openClips.addAll(clips.map((clip) => clipFoldPrefix(clip.id)));
    }
    final laneGroups = <LayerFoldRow, bool>{};
    if (list.rows.isNotEmpty) {
      list.rows.removeWhere((row) {
        if (row is! FoldAnimationRow) return false;
        final parent = row.parent;
        final expanded = laneGroups.putIfAbsent(parent, () {
          final binding = list.artwork[parent];
          final local = foldRowPath(binding?.layer.internallayerId.toString() ?? id, parent);
          final path = '${binding?.placement.propertyPath(local) ?? local}/lane';
          final root = layerIdOfPath(path);
          final filtered = root == id ? filter != null :
              cutClipReveal.containsKey(root) || identical(reveal, everyLayerKeyframed);
          return filtered ? revealFolds[path] ?? true : !lanesShut.contains(path);
        });
        return !expanded;
      });
    }
    final isOpen = layerOpen || list.rows.isNotEmpty;
    out.add(LayerRow(
      entry: entry,
      id: id,
      open: isOpen,
      layerPropertiesOpen: layerOpen,
      rowHeight: rowHeight,
      foldRows: list.rows,
      laneGroups: laneGroups,
      artwork: list.artwork,
      presentation: list.presentation,
      placements: clips.isEmpty ? const {} : {
        for (final clip in clips) clipFoldPrefix(clip.id): clip,
      },
      openClips: list.openClips,
      shared: list.shared,
      // Only for a shut layer: an open one shows the real thing.
      summaryKeys: isOpen
          ? const []
          : layerKeys(
              entry: entry,
              hasAudio: sounds,
            ),
      sequenceExtra: sequenceExtra[id],
      captions: captionLayers.contains(id),
      hasAudio: sounds,
      // Until the probe has answered, a layer is assumed to have a picture:
      // the visibility switch is the one every layer but a music track uses,
      // so appearing and then going is far less startling than the reverse.
      hasPicture: timelinePicture(entry.info, audioOnly),
      groupHeader: groupHeaders[id],
      // The header's own fold-out, built from the read model's
      // listing with the same open set the layer folds use — a header
      // effect's twirl is remembered under its group-prefixed path.
      groupFoldRows: switch (groupHeaders[id]) {
        final gh? when gh.group.effects.isNotEmpty =>
          groupHeaderFoldRows(group: gh.group, open: open),
        _ => const [],
      },
    ));
  }
  return out;
}

/// Which slot footage dropped from the Project panel takes, from how far down
/// the stack it landed.
///
/// [y] is measured from the top of the first block, so the caller subtracts the
/// pinned toolbar and header and adds the scroll. A drop in a block's top half
/// goes above it and one in its bottom half below, the same midpoint rule a
/// layer drag uses — and a drop past the last block lands at the bottom.
int layerDropSlot(List<double> heights, double y) {
  var top = 0.0;
  for (var i = 0; i < heights.length; i++) {
    if (y < top + heights[i] / 2) return i;
    top += heights[i];
  }
  return heights.length;
}

/// The rows one twirl opens or shuts (§6.4).
///
/// [path] alone, unless it is itself one of [selected] — in which case the
/// whole selection travels with it, every row taking the clicked row's new
/// state. Pure, so the rule is checked without a widget tree.
Set<String> rowsTwirledWith(String path, Set<String> selected) =>
    selected.contains(path) ? {path, ...selected} : {path};

/// Which blocks a viewport [viewport] tall, scrolled to [offset], has to have
/// built — as `[first, last)` into [heights].
///
/// **Three screenfuls: the one in view and one either side of it**, which is
/// not a guess. Two things reach outside the visible band and both are bounded
/// by it — a layer drag slides the blocks it passes by the dragged block's own
/// height, and the dragged block itself travels no further than the pointer,
/// which is inside the viewport. Build a screenful either side and every block
/// a gesture can move is a real widget while it moves.
///
/// The band is **slid back onto the stack** at either end of the scroll rather
/// than left hanging off it, so a stack shorter than three screenfuls is built
/// whole and a long one is given the same room at its ends as in its middle.
///
/// A viewport of zero has not been measured yet — before the first layout, or
/// in a test that never gave the panel a size — and windows nothing away, since
/// hiding the whole table is a worse answer than building it.
(int, int) blockWindow(List<double> heights, double offset, double viewport) {
  if (viewport <= 0) return (0, heights.length);
  final span = viewport * 3;
  var content = 0.0;
  for (final h in heights) {
    content += h;
  }
  final slack = content - span;
  final top = slack <= 0 ? 0.0 : (offset - viewport).clamp(0.0, slack);
  final bottom = top + span;
  var first = heights.length;
  var last = 0;
  var y = 0.0;
  for (var i = 0; i < heights.length; i++) {
    final next = y + heights[i];
    if (next > top && y < bottom) {
      if (i < first) first = i;
      last = i + 1;
    }
    y = next;
  }
  return first < last ? (first, last) : (0, 0);
}

/// A stack of layer blocks with only the ones in view built, and the rest held
/// open by a blank above and a blank below.
///
/// **Why this rather than a `ListView`.** Both halves of the Timeline built
/// every layer's block in a `Column` inside a scroll view, so a select-all, a
/// twirl or a `U` on the owner's `songcutfull` precomp walked thousands of
/// widgets and a delete rebuilt 2330 — cost that grew with the layer count
/// rather than with what is on screen. A sliver list is the ordinary answer,
/// and it cannot be used here: the lane half draws its ground, its marquee,
/// its row seams and its key-block box as `Positioned.fill` overlays *in
/// content coordinates* over the same stack, and a viewport would take that
/// stack's coordinate space away from them. Two blanks keep the content
/// exactly the height it always was — which is also what keeps the two halves'
/// `maxScrollExtent` equal, the thing the scroll mirror rests on — while the
/// middle costs what is visible.
class LazyBlocks extends StatefulWidget {
  const LazyBlocks({
    super.key,
    required this.controller,
    required this.heights,
    required this.viewport,
    required this.builder,
    this.rowAt,
    this.owner,
    this.raised,
    this.bottomExtent,
    this.leadingInset = 0,
    this.memo,
  });

  /// The scroll this stack sits in. Listened to rather than rebuilt from
  /// above: only a scroll that brings a *different* block into view costs
  /// anything at all.
  final ScrollController controller;

  final List<double> heights;

  final double viewport;

  /// Content height for a bottom-anchored scroll, measured in layout order.
  final double? bottomExtent;
  final double leadingInset;
  final Object? owner;
  final String Function(int)? rowAt;

  final Widget Function(BuildContext context, int index) builder;

  /// The block to draw over its neighbours, as an index into [heights]: the
  /// layer a drag has in hand ([LayerDragState.raised]). Null for a stack
  /// nothing is dragged in.
  final ValueListenable<int?>? raised;

  final List<Object?>? memo;

  @override
  State<LazyBlocks> createState() => _LazyBlocksState();
}

class _LazyBlocksState extends State<LazyBlocks> with SingleTickerProviderStateMixin {
  late final _change = AnimationController(vsync: this, value: 1);
  final _visible = <String, double>{};
  final _travel = <String, double>{};
  final _entering = <String>{};
  Curve _curve = Curves.linear;

  void _structure(LazyBlocks old) {
    final rowAt = widget.rowAt;
    if (rowAt == null || widget.owner != old.owner) {
      _visible.clear();
      _travel.clear();
      _entering.clear();
      return;
    }
    if (old.heights.length == widget.heights.length) return;
    _travel.clear();
    _entering.clear();
    final spec = ThemeScope.of(context).motion.makeWay;
    if (spec.isStill || widget.raised?.value != null) return;
    final (first, last) = _window;
    var y = widget.leadingInset;
    for (var i = 0; i < last; i++) {
      if (i >= first) {
        final id = rowAt(i);
        final was = _visible[id];
        if (was != null) {
          if (was != y) _travel[id] = was - y;
        } else if (widget.heights.length > old.heights.length) {
          _entering.add(id);
        }
      }
      y += widget.heights[i];
    }
    if (_travel.isEmpty && _entering.isEmpty) return;
    _curve = spec.curve;
    _change.duration = spec.duration;
    _change.forward(from: 0);
  }

  /// The last offset a single attached position reported. Held rather than
  /// read, because [positionOf] answers null for the frame a rebuild has two
  /// views on one controller — and taking that as zero would snap the window
  /// to the top of the stack and blank the rows being looked at.
  double _offset = 0;
  late (int, int) _window = _windowNow();

  /// The blocks already built for this widget's [LazyBlocks.builder], by index.
  ///
  /// **This is what makes a scroll incremental** (docs/impl/ui-performance.md
  /// §4.3). A slide used to hand the `Column` a freshly built widget for every
  /// block in the window, so bringing one new row in at the edge rebuilt three
  /// screenfuls — a ~75 ms build frame at the owner's window, 8.6 fps. Handing
  /// back the *same instance* for a block that has not changed makes
  /// `Element.updateChild` short-circuit it: no rebuild, and no layout either,
  /// since its render object is never dirtied and its constraints have not
  /// moved. A slide then costs the entering rows.
  final Map<int, Widget> _built = {};

  /// The block at [i], built once per builder.
  ///
  /// Keyed by index because a `Column`'s children are matched to their elements
  /// **by key** once the list slides: without one, every block lands on the
  /// element that held its neighbour, `canUpdate` says yes, and it rebuilds
  /// there — cache or no cache.
  Widget _blockAt(BuildContext context, int i) => _built[i] ??=
      KeyedSubtree(key: ValueKey<int>(i), child: widget.builder(context, i));

  /// Whether this build follows a scroll, the one case whose new blocks may
  /// wait: the window slid, and the blocks it brought in at its far edge are
  /// a screenful away from being seen.
  bool _sliding = false;

  bool _down = true;

  bool _fillAsked = false;

  /// **How many off-screen blocks one frame builds after a scroll.** A wheel
  /// notch slides the window by several rows at once, and building them all in
  /// the frame of the notch put a 200-layer comp's scroll at twice B1
  /// (docs/13 §2) while the frames between notches built nothing. The blocks
  /// in view are always built at once; the margin's are spread over the frames
  /// that follow, two a frame, each held open by a blank of its own height
  /// until its turn, so nothing that can be seen waits. One a frame lets a
  /// steady scroll drain the margin, and then the rows in view are built all
  /// at once again.
  static const int marginBlocksPerFrame = 2;

  (int, int) _inView() {
    final top = _offset;
    final bottom = _offset + widget.viewport;
    var first = widget.heights.length;
    var last = 0;
    var y = 0.0;
    for (var i = 0; i < widget.heights.length; i++) {
      final next = y + widget.heights[i];
      if (next > top && y < bottom) {
        if (i < first) first = i;
        last = i + 1;
      }
      y = next;
    }
    return (first, last);
  }

  void _askFill() {
    if (_fillAsked) return;
    _fillAsked = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _fillAsked = false;
      if (!mounted) return;
      setState(() => _sliding = true);
    });
  }

  (int, int) _windowNow() {
    final controller = widget.controller;
    final pixels = (controller is ZoomAnchoredScrollController ? controller.pendingPixels : null)
        ?? positionOf(controller)?.pixels;
    if (widget.bottomExtent case final extent?) {
      _offset = max(0.0, extent - widget.viewport - (pixels ?? 0));
    } else {
      if (pixels != null) _offset = max(0.0, pixels - widget.leadingInset);
    }
    return blockWindow(widget.heights, _offset, widget.viewport);
  }

  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_follow);
    widget.raised?.addListener(_raise);
  }

  /// A different block is in hand. Only the paint order changes, and every
  /// block handed back is the instance already built, so this costs a repaint.
  void _raise() => setState(() {});

  @override
  void didUpdateWidget(covariant LazyBlocks old) {
    super.didUpdateWidget(old);
    if (old.controller != widget.controller) {
      old.controller.removeListener(_follow);
      widget.controller.addListener(_follow);
    }
    if (old.raised != widget.raised) {
      old.raised?.removeListener(_raise);
      widget.raised?.addListener(_raise);
    }
    // A new widget carries a new builder closure — over new rows, a new
    // selection, a new zoom — so every cached block is answering from the last
    // one. Dropped unless the panel's memo for it is the same: which moved is
    // the panel's question, not this stack's, and a rebuild of the window is
    // what a panel rebuild has always cost.
    final memo = widget.memo, was = old.memo;
    if (memo == null || was == null) {
      _built.clear();
    } else {
      _built.removeWhere((i, _) =>
          i >= memo.length || i >= was.length || memo[i] != was[i]);
    }
    // An edit or a resize is rebuilding this anyway, and either can change
    // which blocks are in view, so take the window again rather than hold one
    // measured against heights that have gone.
    _window = _windowNow();
    _structure(old);
    _sliding = false;
  }

  @override
  void dispose() {
    _change.dispose();
    widget.controller.removeListener(_follow);
    widget.raised?.removeListener(_raise);
    super.dispose();
  }

  void _follow() {
    final was = _offset;
    final next = _windowNow();
    if (_offset != was) _down = _offset > was;
    if (next == _window) return;
    setState(() {
      _window = next;
      _sliding = true;
    });
  }

  @override
  Widget build(BuildContext context) {
    final (first, last) = _window;
    var above = 0.0;
    for (var i = 0; i < first && i < widget.heights.length; i++) {
      above += widget.heights[i];
    }
    var below = 0.0;
    for (var i = last; i < widget.heights.length; i++) {
      below += widget.heights[i];
    }
    // Blocks the window has scrolled past are let go, so a long sweep down a
    // 2,000-layer precomp holds three screenfuls of widgets rather than the
    // whole comp's.
    _built.removeWhere((i, _) => i < first || i >= last);
    // **The stack keeps its own layer**. Everything drawn over the blocks —
    // the playhead, the marquee, the work-area wash — sits in the same `Stack`
    // as they do, and a stack that is relaid out repaints every child of it
    // that has no layer of its own. That put the whole cost of the blocks on
    // screen behind a single vertical line moving, which is exactly what a
    // scrub over cached frames is. Behind a boundary, the blocks are repainted
    // when the blocks change and not when something above them does.
    // The block in hand is painted last, so it rides over the rows it is
    // carried past rather than sliding under the ones after it. Its place
    // among the children is its index less the window's start, plus one for
    // the blank that holds the top of the stack open.
    final raised = widget.raised?.value;
    final over = raised != null && raised >= first && raised < last
        ? raised - first + (above > 0 ? 1 : 0)
        : null;
    // After a scroll, the blocks the window brought in off screen wait their
    // turn (see [marginBlocksPerFrame]); a drag in hand builds them all, since
    // every block it can slide has to be real while it moves.
    final lazy = _sliding && raised == null;
    _sliding = false;
    final (seenFirst, seenLast) = lazy ? _inView() : (first, last);
    var budget = marginBlocksPerFrame;
    var waiting = false;
    Widget block(int i) {
      if (!lazy || _built.containsKey(i) || (i >= seenFirst && i < seenLast)) {
        return _blockAt(context, i);
      }
      if (budget > 0) {
        budget--;
        return _blockAt(context, i);
      }
      waiting = true;
      return KeyedSubtree(
          key: ValueKey<int>(i), child: SizedBox(height: widget.heights[i]));
    }

    // Nearest the view first, on the side the scroll is heading for, so the
    // rows about to be seen are the first filled.
    final belowView = [for (var i = seenLast; i < last; i++) i];
    final aboveView = [for (var i = seenFirst - 1; i >= first; i--) i];
    final made = <int, Widget>{
      for (var i = seenFirst; i < seenLast; i++)
        if (i >= first && i < last) i: block(i),
      for (final i in _down
          ? [...belowView, ...aboveView]
          : [...aboveView, ...belowView])
        i: block(i),
    };
    if (waiting) _askFill();
    final rowAt = widget.rowAt == null || ThemeScope.of(context).motion.makeWay.isStill
        ? null : widget.rowAt;
    final ids = <String>[];
    _visible.clear();
    var y = above + widget.leadingInset;
    if (rowAt != null) {
      for (var i = first; i < last; i++) {
        final id = rowAt(i);
        ids.add(id);
        _visible[id] = y;
        y += widget.heights[i];
      }
    }
    final blocks = [
      for (var i = first; i < last; i++) made[i] ?? _blockAt(context, i),
    ];
    Widget column(double left) => RaisedColumn(
      raised: over,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (above > 0) SizedBox(height: above),
        for (final (i, block) in blocks.indexed)
          if (rowAt != null)
            Transform.translate(
              key: ValueKey(first + i),
              offset: Offset(0, (_travel[ids[i]] ?? 0) * left),
              child: EdgeReveal(progress: _entering.contains(ids[i]) ? 1 - left : 1, child: block),
            )
          else
            block,
        if (below > 0) SizedBox(height: below),
      ],
    );
    if (rowAt == null) {
      return RepaintBoundary(child: column(0));
    }
    return RepaintBoundary(
      child: AnimatedBuilder(
        animation: _change,
        builder: (_, __) => column(1 - _curve.transform(_change.value)),
      ),
    );
  }
}

/// A controller's scroll position, or null when there is not exactly one
/// view attached.
///
/// `ScrollController.offset` and `.position` both assert on a controller with
/// two views, which happens for a frame whenever a rebuild inserts the new
/// scroll view before the old one detaches — a drop target lighting up over
/// the panel was enough to hit it.
ScrollPosition? positionOf(ScrollController controller) =>
    controller.positions.length == 1 ? controller.positions.first : null;

/// The Timeline's two views (§12A.1), in the order their tabs sit.
///
/// Both share the ruler, the cache bar, the work area, the markers, the
/// playhead **and the outline** — what changes is the body under them: bars or
/// curves. Keys, the dope sheet, was the third and is gone.
enum TimelineMode { layers, graph }

List<LayerFoldRow> artworkTimelineRows(ArtworkEditTarget target,
    {required Set<String> open, RevealFilter? reveal, Set<String> picked = const {}}) {
  final entry = target.entry;
  final id = entry.layer.internallayerId.toString();
  final rows = layerFoldRows(
    entry: entry,
    artworkContents: true,
    open: reveal == null ? open : everyFoldPath,
    hasAudio: false,
  );
  if (reveal != null) {
    return revealFoldRows(rows, reveal,
        layerId: id, picked: picked,
        compWidth: target.sourceSettings.width.toDouble(),
        compHeight: target.sourceSettings.height.toDouble());
  }
  return rows;
}
