
import '../state/os_keys.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';
import '../state/comp_time.dart';
import '../state/clip_key_times.dart';
import 'timeline_clip_window.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
import '../widgets/marquee.dart';
import 'artwork_edit_target.dart' show ArtworkEditTarget;
import '../widgets/swipe_zoom.dart';
import 'expression_editor.dart';
import 'key_block.dart';
import 'graph_editor_frb.dart';
import 'graph_maths.dart';
import '../state/property_changes.dart';
import '../src/rust/api/cut/selection.dart';
import 'timeline_source_wave.dart';
import 'timeline_extras_frb.dart';
import 'sequence_view_frb.dart';
import '../state/caption_tracks.dart';
import 'timeline_captions_row_frb.dart';
import 'timeline_razor.dart';
import 'timeline_tracking_rows_frb.dart' show TrackPointLane;
import 'layer_fold_frb.dart';
import 'spectral_lane_frb.dart';
import 'timeline_snap.dart';
import 'volume_band_frb.dart';
import 'waveform_frb.dart';
import 'waveform_view.dart';
import 'timeline_metrics_frb.dart';
import 'timeline_outline_frb.dart';
import 'timeline_bar_frb.dart';
import 'timeline_key_lane_frb.dart';
import 'timeline_key_block_frb.dart';
import 'timeline_group_row_frb.dart';
import 'timeline_toolbar_frb.dart' show TimelineFoldRows, showTimelineMoreMenu;
import 'package:lumit_flutter/state/group_clock.dart';

/// One selected keyframe, and where it sits: which row's curve it belongs to,
/// which key of that curve it is, what frame it reads and where its lane is in
/// the area's own pixels.
///
/// The block tools' unit of work. A stretch scales [frame]; Reverse mirrors
/// it; Stagger pushes it; the box and its badge measure the set of them; and
/// the commit groups them back by ([entry], [row]) into one write per row.
class SelectedKey {
  final BridgeLayerEntry entry;
  final ArtworkEditTarget? artwork;
  final LayerFoldRow row;
  final String rowId;
  final int index;
  final double frame;
  final double top;
  final double height;
  final CompositionReference? on;

  SelectedKey shifted(double delta) => delta == 0 ? this : SelectedKey(
      entry: entry, artwork: artwork, row: row, rowId: rowId,
      index: index, frame: frame + delta, top: top, height: height, on: on);

  const SelectedKey({
    required this.entry,
    this.artwork,
    required this.row,
    required this.rowId,
    required this.index,
    required this.frame,
    required this.top,
    required this.height,
    this.on,
  });

  double frameNear(double? near) => switch (clockIn(on)) {
        final clock? => clock.compAt(clock.ownAt(frame), near: near),
        null => frame,
      };
}


/// Write a finished key gesture: every key [moved] holds re-timed to where it
/// has been seen to travel, the whole set **one undo step**.
///
/// One writer for the block stretch and for a lane key's drag (6.24), because
/// they are one act — a set of keys, and a rule saying where each of them
/// lands. Grouped by row before anything is written, so a row's keys move
/// together and the check inside [moveLaneKeys] sees the
/// finished list rather than one key at a time.
///
/// Returns whether anything was written.
bool commitKeyGesture({
  required PropertyScope scope,
  required List<SelectedKey> places,
  required KeyStretch moved,
  required bool whole,
  required int fpsNum,
  required int fpsDen,
  // Only a group header's rows read it — their list lives on the
  // comp, not on any layer.
  CompositionReference? comp,
  Map<String, String>? ids,
}) {
  final byRow = <String, (SelectedKey, Map<int, BridgeRational>)>{};
  for (final place in places) {
    if (!moved.keys.contains('${place.rowId}#${place.index}')) continue;
    if (place.entry.info.switches.locked) continue;
    final frame = moved.frameOf(
        moved.near == null || place.on is! ClockedComp
            ? place.frame
            : place.frameNear(moved.near),
        whole: whole,
        row: place.rowId);
    (byRow[place.rowId] ??= (place, {})).$2[place.index] =
        timeOfSubframe(frame, fpsNum, fpsDen, place.on);
  }
  if (byRow.isEmpty) return false;
  final alsoMoving = {...byRow.keys};
  return PropertyChanges.run(byRow.values.first.$1.entry.layer, (changes) {
    final channels = <GraphChannel>[];
    final curves = <BridgeClipCurve>[];
    final picked = <String>{};
    for (final (place, times) in byRow.values) {
      final target=place.artwork;
      if (target!=null || place.row is FoldAnimationRow || foldRowScalar(place.row) is BridgeScalar_Layered) {
        final bindings = graphChannels(
          scope: scope,
          layers: [target?.entry ?? place.entry],
          selected: [place.rowId],
          artworkOf: (_) => target,
        );
        if (bindings.isEmpty) return false;
        for (final channel in bindings) {
          for (final index in times.keys) {
            if (channel.ownKeyIndex(index) case final own?) {
              picked.add('${channel.id}#$own');
            }
          }
        }
        channels.addAll(bindings);
      } else {
        final entry = place.entry;
        final staged = BridgeLayerEntry(
            layer: changes.bind(entry.layer), info: entry.info, cutInfo: entry.cutInfo);
        if (!moveLaneKeys(
            writeClips: (values) {
              curves.addAll(values);
              return true;
            },
            entry: staged, row: place.row, times: times, comp: comp,
            alsoMoving: alsoMoving)) {
          return false;
        }
        ids?.addAll(keyIdsAfter(place.rowId, laneKeysOf(place.row), times));
      }
    }
    if (curves.isNotEmpty && !scope.stageCurves(changes.draft, curves)) {
      return false;
    }
    if (picked.isNotEmpty) {
      final fps = fpsNum / fpsDen;
      return moveSelectedKeys(
        changes: changes,
        channels: channels,
        selectedKeys: picked,
        fps: fps,
        fpsNum: fpsNum,
        fpsDen: fpsDen,
        preserveOrder: true,
        frameOf: (channel, frame) =>
            moved.frameOf(frame, whole: whole, row: channel.path),
      );
    }
    return true;
  }, scope: scope);
}

/// Everything a drag on the Timeline can land on (docs/07 §4.5), built from
/// the read model and the memoised marker list — so it costs no bridge calls.
///
/// One list for the whole panel: the lanes' keys and bars, the ruler's
/// work-area edges and markers, and the graph's key drags all reach for the
/// same things, and a target that only some of them can see would be a second
/// answer to "what is there".
///
/// [playhead] is read when a drag asks, not here: nothing rebuilds this list
/// when the playhead moves, so the frame it was on at build time is stale by
/// the first scrub.
List<SnapTarget> timelineSnapTargets({
  CaptionTracks? captions,
  required List<LayerRow> rows,
  required CompositionReference comp,
  required ValueListenable<int> playhead,
  required ({int start, int end, bool whole})? work,
  required double fps,
  required int frames,
}) =>
    snapTargetsOf(
      captions: captions,
      wordRows: {for (final row in rows) if (row.captions && row.sequenceExtra != null) row.id},
      layers: [for (final row in rows) if (row.bodyDrawn) row.entry],
      compMarkers: markersOf(comp),
      keyRows: [
        for (final layer in rows)
          if (layer.sequenceExtra != null)
            for (final clip in TimelineClipWindow.of(layer.entry.info.clips).keyed)
              (
                rowId: clipFoldPrefix(clip.id),
                frames: switch (clockOf(layer.entry.layer)) {
                  final clock? => clip
                      .programmeKeys(fps)
                      .expand((frame) => clock.showings(frame))
                      .map((s) => s.from),
                  null => clip.programmeKeys(fps),
                },
              ),
        // A group header's own rows are places to land like any
        // other lane's — the run is short (a header's stack, open or not).
        for (final layer in rows)
          for (final row in layer.groupFoldRows)
            (
              rowId: layer.pathOf(row),
              frames: layer.keysOf(row).map((k) => laneKeyFrame(k, fps)),
            ),
        for (final layer in rows)
          for (final row in layer.laneRows)
            (
              rowId: layer.pathOf(row),
              // Read as the gatherer walks them: a twirled-open baked camera
              // has thousands of keys on each of seven lanes, and a list of
              // them per lane is a rebuild's worth of allocation handed to a
              // set that keeps one target a frame anyway.
              frames: laneKeyFrames(
                  layer.keysOf(row), fps, onClock(comp, layer.entry.layer)),
            ),
      ],
      playheadFrame: playhead.value,
      playhead: playhead,
      work: work,
      fps: fps,
      grid: beatGridOf(comp),
      frames: frames,
    );

class LayerArea extends StatelessWidget {
  final CompositionReference comp;
  final PropertyScope scope;
  final RazorSnap razorSnap;

  /// The layers as the panel decided them — the same [LayerRow] list the
  /// outline draws from. Which rows a layer shows, whether its Sequence view
  /// is open and how tall the block is are read here rather than worked out
  /// again, so this half cannot come to a different answer from the other.
  final List<LayerRow> rows;

  /// The same selection the outline draws from — a bar outlines when
  /// its name row is lit, so the two halves of the table never disagree about
  /// what is chosen. **Listened to, one layer at a time** ([LayerBlock]): a
  /// click that lights a bar must not rebuild the fifty-six it did not touch.
  final ValueListenable<TimelineSelection> selection;

  final void Function(BridgeLayerEntry entry)? onOpenSequence;
  final bool Function(UuidValue)? clipPropertiesOpen;
  final void Function(String layer, UuidValue clip)? onClipProperties;

  final CaptionTracks? captions;

  /// What a group's combined bar can be asked to do — the panel's own
  /// set, shared with the outline's header row so the two halves of a group
  /// act on one answer.
  final GroupActions groupActions;

  final void Function(BridgeLayerEntry entry, double height)? onGraphHeight;

  /// The lane's horizontal scroll, so an open view's axis labels can sit at
  /// the window's edge rather than at the start of time.
  final ScrollController? hScroll;

  final List<double> dividers;

  /// Every open lane's peaks and spectrograms, listened to by the lanes
  /// themselves: a summary arriving repaints the lanes and rebuilds no part of
  /// the table ([AudioLaneSummaries]).
  final AudioLaneSummaries summaries;
  final TimelineSourceWaves? sourceWaves;
  final int mediaRevision;

  /// How waveforms draw — the lanes' own answer, handed down so
  /// an open Sequence view's clips agree with it.
  final WaveformStyle waveformStyle;

  /// The comp's rate, mapping the lane's pixels onto source seconds.
  final double fps;
  final TimelineAxis axis;

  /// Listened to, not read: only the playhead line moves when it changes.
  final ValueListenable<int> playhead;
  final bool razor;

  final void Function(BridgeLayerEntry entry, int frame) onRazor;
  final ValueChanged<int> onSeek;

  final ValueChanged<LayerReference> onSelect;
  final VoidCallback onChanged;

  final TimelineFoldRows Function()? foldRows;

  /// Fires when something may have changed which frames are held — a frame
  /// arriving or the idle fill banking one — so the bar repaints then rather
  /// than polling the cache on every frame it draws.
  final Listenable cacheRevision;

  /// The bar drag in flight, written by the bars and read by the waveform
  /// lanes, so the peaks move with the gesture rather than on release.
  final ValueNotifier<BarDragPreview?> dragPreview;

  /// How far each layer's ends may be dragged, by layer id. A layer
  /// with no entry has free ends — the honest answer while a source length is
  /// still being read.
  final Map<String, BarBounds> bounds;

  /// The lanes' vertical scroll — the outline mirrors it, and the thumb in
  /// the gutter beside this area is the one the user grabs.
  final ScrollController vScroll;

  /// The marquee's keyframe selection, as `rowId#index`, and where a new box
  /// reports what it caught.
  ///
  /// **Listened to, not handed down.** Clicking a property's name picks its
  /// keyframes with it, so a click changes this as well as the outline's
  /// selection — and a panel-wide `setState` to say so redrew the ruler, the
  /// bars and every lane to fill a handful of diamonds. Each layer's lanes
  /// watch their own share of it instead ([_LayerKeys]), on the same rule the
  /// outline's blocks follow. Everything outside a build reads `.value`, which
  /// is where a gesture has always taken it from.
  final ValueListenable<Set<String>> selectedKeys;
  final ValueChanged<Set<String>> onKeysSelected;

  /// The marquee's box while it is being dragged. The gesture sits behind the
  /// bars and the box is drawn over the row lines, so the two meet here.
  final ValueNotifier<Rect?> marquee;

  /// Whether the project is shared. The marks for what other people are
  /// doing are only in the tree while it is.
  final bool sharing;

  /// A right-click on a lane key, by id and at the pointer in global
  /// coordinates — the panel opens the menu, because the rows it acts on
  /// reach past this lane.
  final void Function(String id, Offset position) onKeyMenu;

  /// The block stretch in flight, written by the handle and read by every lane
  /// — the same arrangement the bar drag uses, and for the same
  /// reason: the keys being stretched are spread across rows in two scroll
  /// views, so a gesture only the handle knew about would move the box while
  /// the diamonds sat still.
  final ValueNotifier<KeyStretch?> stretch;

  /// The project the block tools commit against, for the undo group that makes
  /// a stretch across several rows one step. Null in a widget test with
  /// no project open, where [asOneUndoStep] simply runs the writes.

  /// The Ease popover asked for from the block's badge, at the badge's own
  /// position in global coordinates — the drawing anchors the popover to the
  /// selection, and the badge is the only part of the box that is a control.
  final ValueChanged<Offset> onEase;

  final VoidCallback onDeselectAll;

  /// The work area in frames, read once by the panel.
  final ({int start, int end, bool whole}) work;

  final ValueChanged<({int start, int end, bool whole})?> onWorkPreview;
  final VoidCallback onFitWork;

  /// And the same span coming back down, as something to listen to: the
  /// grounds follow an edge being dragged without the panel rebuilding
  /// (see [WorkAreaGround]).
  final ValueListenable<({int start, int end, bool whole})?> workPreview;

  /// The marker a drag on the ruler has staged, held by the panel for the same
  /// reason: the ruler writes it and the regions' ground listens to it, so a
  /// region's band follows its flag without anything here rebuilding.
  final ValueNotifier<MarkerPreview?> markerPreview;

  /// The layer drag in flight, and the block heights it slides by — the
  /// outline makes the gesture, and these are what let this side move with it
  /// rather than sit still while its layers are reordered.
  final LayerDragState layerDrag;
  final List<double> blockHeights;

  /// The comp's exact rate, for the times a key drag commits.
  final int fpsNum;
  final int fpsDen;

  final bool magnet;

  /// A wheel over the lanes, with the pointer's position in *content* space
  /// (so the zoom can hold the frame under the cursor still). Plain wheels
  /// are left alone, so they still reach the scrollable.
  final void Function(PointerScrollEvent event, double contentX) onWheel;
  final ValueChanged<double> onSwipeStart;
  final ValueChanged<double> onSwipeZoom;

  final bool Function() wheelClaimed;

  /// A middle-button drag over the lanes, in screen pixels.
  final void Function(Offset delta) onPan;

  /// Settings ▸ Interface ▸ Panels ▸ *Layer names on lane bars*, off
  /// by default. Read once by the panel and handed down, never looked up in a
  /// bar's own build.
  final bool barNames;

  final bool quantiseSound;

  final List<T> Function<T>(List<T> stack, UuidValue? Function(T) layerOf)
      staggerOrdered;

  final SelectionMove Function() selectionMove;

  final List<Object?>? memo;

  final HeldSnapTargets? snapInto;

  const LayerArea({
    super.key,
    required this.comp,
    required this.scope,
    required this.razorSnap,
    required this.rows,
    this.barNames = false,
    this.quantiseSound = true,
    required this.staggerOrdered,
    required this.selection,
    this.onOpenSequence,
    this.clipPropertiesOpen,
    this.onClipProperties,
    this.captions,
    this.onGraphHeight,
    this.dividers = const [],
    this.hScroll,
    required this.summaries,
    this.sourceWaves,
    this.mediaRevision = 0,
    required this.waveformStyle,
    required this.fps,
    required this.axis,
    required this.playhead,
    required this.razor,
    required this.onRazor,
    required this.onSeek,
    required this.onSelect,
    required this.onChanged,
    this.foldRows,
    required this.cacheRevision,
    required this.dragPreview,
    required this.bounds,
    required this.groupActions,
    required this.vScroll,
    required this.selectedKeys,
    this.sharing = false,
    required this.onKeysSelected,
    required this.marquee,
    required this.onKeyMenu,
    required this.stretch,
    required this.onEase,
    required this.onDeselectAll,
    required this.work,
    required this.onWorkPreview,
    required this.onFitWork,
    required this.workPreview,
    required this.markerPreview,
    required this.layerDrag,
    required this.blockHeights,
    required this.fpsNum,
    required this.fpsDen,
    required this.magnet,
    required this.onWheel,
    required this.onSwipeStart,
    required this.onSwipeZoom,
    required this.wheelClaimed,
    required this.onPan,
    required this.selectionMove,
    this.memo,
    this.snapInto,
  });

  Iterable<(LayerRow, LayerFoldRow, double, double, CompositionReference)>
      get _propertyRows sync* {
    var y = 0.0;
    for (final layer in rows) {
      var top = y + layer.rowHeight;
      for (final row in layer.drawnGroupRows) {
        yield (layer, row, top, layer.rowHeight, comp);
        top += layer.rowHeight;
      }
      if (layer.bodyDrawn) {
        final on = onClock(comp, layer.entry.layer);
        top = y + layer.propertiesTop;
        for (final row in layer.drawnRows) {
          final layout = layer.bands(row, fps, axis.perFrame);
          for (final part in layer.members(row)) {
            final band = layout[part];
            final height = layer.rowHeight / (band?.count ?? 1);
            yield (layer, part, top + (band?.slot ?? 0) * height, height, on);
          }
          top += layer.rowHeight;
        }
      }
      y += layer.height;
    }
  }

  Set<String> _keysIn(Rect rect) {
    final caught = <String>{};
    bool inside(double frame) {
      final x = axis.xOf(frame);
      return x >= rect.left && x <= rect.right;
    }

    for (final (layer, row, top, height, on) in _propertyRows) {
      if (top > rect.bottom || top + height < rect.top) continue;
      final keys = layer.keysOf(row);
      for (var i = 0; i < keys.length; i++) {
        if (inside(laneKeyFrame(keys[i], fps, on)) ||
            on is ClockedComp && laneKeyFrames([keys[i]], fps, on).any(inside)) {
          caught.add('${layer.pathOf(row)}#$i');
        }
      }
    }
    return caught;
  }

  ({LayerRow layer, LayerFoldRow row, String rowId})? _rowAt(double y, double x) {
    for (final (layer, row, top, height, on) in _propertyRows) {
      if (y >= top && y < top + height) {
        final at = axis.frameAtExact(x);
        if (!layer.covers(row, clockIn(on)?.ownAt(at) ?? at, fps)) continue;
        if (row is! FoldAnimationRow && layer.keysOf(row).isEmpty) return null;
        return (layer: layer, row: row, rowId: layer.pathOf(row));
      }
    }
    return null;
  }

  /// A click on lane ground: `Ctrl` plants a key on the keyed row under the
  /// pointer at that time (docs/07 §4.3), a plain click lets everything go.
  ///
  /// The new key takes the value the curve already reads there, so planting
  /// one moves nothing — it is a place to grab. A two-axis row keys both axes,
  /// because one lane diamond stands for the whole row.
  void _tapGround(BuildContext context, Offset local) {
    final keyboard = HardwareKeyboard.instance;
    if (!keyboard.isControlPressed && !keyboard.isMetaPressed) {
      onDeselectAll();
      return;
    }
    final at = _rowAt(local.dy, local.dx);
    if (at == null) return;
    final frame = magnet
        ? axis.frameAt(local.dx).toDouble()
        : axis.frameAtExact(local.dx);
    final planted = plantKeyOnChannels(
      animateStatic: at.row is FoldAnimationRow,
      channels: graphChannels(scope: scope, layers: [at.layer.entry], selected: [at.rowId],
          artworkOf: (_) => at.layer.artwork[at.row]?.placement),
      frame: frame,
      fps: fps,
      fpsNum: fpsNum,
      fpsDen: fpsDen,
    );
    if (planted) {
      context.read<LumitUiState>().requestSelectProperty(at.rowId);
      onChanged();
    }
  }

  /// One key picked: alone, or toggled in and out when [additive].
  ///
  /// One implementation, because a click has more than one way in now: the
  /// diamond's own gesture, and a click on the block handle standing over it
  /// (§2.1's carve-out, closed here).
  void _selectKey(String id, bool additive) {
    // A copy, never the live set: `onKeysSelected` clears it before it reads
    // what it was handed.
    final next = <String>{...selectedKeys.value};
    if (additive) {
      if (!next.remove(id)) next.add(id);
    } else {
      next
        ..clear()
        ..add(id);
    }
    onKeysSelected(next);
  }

  /// The release of a lane key's drag: every key it carried written where it
  /// travelled, one undo step (6.24).
  ///
  /// Done here rather than in the lane because the selection reaches across
  /// rows and layers, and a lane knows only its own — the same reason the
  /// block stretch commits here.
  void _moveHeldKeys(KeyStretch moved) {
    final ids = <String, String>{};
    if (!_writeHeldKeys(moved, ids)) return;
    if (ids.entries.any((e) => e.key != e.value)) {
      onKeysSelected({for (final id in selectedKeys.value) ids[id] ?? id});
    }
    onChanged();
  }

  bool _writeHeldKeys(KeyStretch moved, [Map<String, String>? ids]) =>
      commitKeyGesture(
        ids: ids,
        places: _selectedKeyPlaces(),
        moved: moved,
        whole: magnet &&
            !snapSuspended(
                controlPressed: ctrlHeld()),
        fpsNum: fpsNum,
        fpsDen: fpsDen,
        scope: scope,
        comp: comp,
      );

  /// Every **selected** key, with where it sits: the one walk the block box,
  /// its badge, the stretch commit, Reverse and Stagger all read.
  ///
  /// One walk rather than five, because the five have to agree — a badge that
  /// counted keys one way while the stretch moved them another would be two
  /// descriptions of one block, and the disagreement would only show up as a
  /// box that no longer fits what it holds.
  ///
  /// Ordered top to bottom, which is the order Stagger's *top down* means.
  List<SelectedKey> _selectedKeyPlaces() {
    final keys = selectedKeys.value;
    if (keys.isEmpty) return const [];
    return _keyPlaces(keys.contains, onRows: {
      for (final id in keys)
        if (id.lastIndexOf('#') case final at when at >= 0)
          id.substring(0, at),
    });
  }

  /// The selected keys' rows grouped into what a stagger drag moves
  /// together, in the Stagger panel's order: a layer each when the keys are
  /// on more than one layer, otherwise a row each.
  List<List<String>> _staggerUnits() {
    final layers = <UuidValue, List<String>>{};
    final rowIds = <String>[];
    for (final place in _selectedKeyPlaces()) {
      final rows =
          layers.putIfAbsent(place.entry.layer.internallayerId, () => []);
      if (!rows.contains(place.rowId)) rows.add(place.rowId);
      if (!rowIds.contains(place.rowId)) rowIds.add(place.rowId);
    }
    if (layers.length > 1) {
      return [
        for (final id in staggerOrdered(layers.keys.toList(), (id) => id))
          layers[id]!
      ];
    }
    return [
      for (final row in staggerOrdered(rowIds, (_) => null)) [row]
    ];
  }

  List<SelectedKey> _keyPlaces(bool Function(String id) held,
      {Set<String>? onRows}) {
    final out = <SelectedKey>[];
    for (final (layer, row, top, height, on) in _propertyRows) {
      final rowId = layer.pathOf(row);
      if (onRows != null && !onRows.contains(rowId)) continue;
      final keys = layer.keysOf(row);
      final artwork = layer.artwork[row]?.placement;
      for (var i = 0; i < keys.length; i++) {
        if (!held('$rowId#$i')) continue;
        out.add(SelectedKey(
          entry: artwork?.entry ?? layer.entry,
          artwork: artwork,
          row: row,
          rowId: rowId,
          index: i,
          frame: laneKeyFrame(keys[i], fps, on),
          top: top,
          height: height,
          on: on,
        ));
      }
    }
    return out;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // Gathered once for the whole area, not once per lane (docs/07 §4.5).
    final snap = (snapInto ?? HeldSnapTargets())..gather = _snapTargets;
    // Where a razor cut lands, as a frame — the *one* answer the blade's line
    // and the cut itself both read, so the mark cannot stand anywhere but
    // where the edge bites. The cut was always quantised (`frameAt` rounds);
    // it is the line that used to follow the pointer between frames.
    double razorFrameAt(double x) => razorSnap.frameAt(
        x, axis, snap, magnet && !snapSuspended(controlPressed: ctrlHeld()));
    // The blade pointer and the line that says where the cut lands.
    // Round the whole area rather than inside a bar: the line spans every row,
    // and a pointer clipped to one bar would vanish at its edges. Inert — and
    // free — while the razor is not armed.
    return RazorOverlay(
        active: razor,
        snapX: (x) => axis.xOf(razorFrameAt(x)),
        resetSnap: razorSnap.reset,
        mark: t.textPrimary,
        outline: t.surface0,
        child: Stack(
          children: [
            Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                // The toolbar and column header stay inside the outline
                // (docs/07 §4.1), so the lane side gives their whole height to
                // the ruler — which is exactly what `density.ruler` is: the
                // token carries that derivation now, rather than this file
                // adding two constants up (docs/15 §12A.6). The cache
                // bar is drawn *inside* it, on the ruler's floor over the
                // work-area band, rather than taking three pixels of its own
                // beneath it. That is what makes the ruler **double height**
                // (docs/15 §12A.1): the upper half is the clock, carrying the
                // labels, the ticks and the playhead's head, and the lower
                // half carries the markers, the work-area band and the cache.
                // A taller bar is an easier playhead grab as well, but the two
                // rows are the point.
                TimelineRuler(
                  comp: comp,
                  axis: axis,
                  fps: fps,
                  height: t.density.ruler,
                  work: work,
                  onSeek: onSeek,
                  onWorkArea: (span) {
                    comp.setWorkArea(span: span);
                    onChanged();
                  },
                  onFitWork: onFitWork,
                  onWorkPreview: onWorkPreview,
                  onMarkersChanged: onChanged,
                  onMarkerPreview: (staged) => markerPreview.value = staged,
                  snapTargets: snap,
                  magnet: magnet,
                  cache: TimelineCacheBar(
                      comp: comp, axis: axis, revision: cacheRevision),
                ),
                // The rows scroll under the pinned ruler, in step with the
                // outline; the thumb lives in the gutter beside this area, so it
                // stays pinned to the viewport's edge rather than riding the
                // horizontally-scrolled content (docs/07 §4.6).
                Expanded(
                    // The rows are given at least the viewport's height, so the
                    // ground, the row seams and the marquee carry on below the last
                    // layer rather than stopping at it: a lane area that ran out of
                    // rows half way down read as a hole in the table, and a click in
                    // that hole reached nothing to deselect against.
                    //
                    // A right-click no bar or key took opens the bottom strip's
                    // menu, and "here" is the frame under the pointer. Round
                    // the rows rather than behind them, as a layer's own lane
                    // would catch the press first.
                    child: GestureDetector(
                  onSecondaryTapUp: (d) => showTimelineMoreMenu(
                    context,
                    comp: comp,
                    playhead: playhead,
                    position: d.globalPosition,
                    frame: axis.frameAt(d.localPosition.dx),
                    onChanged: onChanged,
                    fold: foldRows?.call(),
                  ),
                  child: EdgeFade(
                  axis: Axis.vertical,
                  reach: 16,
                  child: LayoutBuilder(
                  builder: (context, box) => SingleChildScrollView(
                    controller: vScroll,
                    child: ConstrainedBox(
                      constraints: BoxConstraints(minHeight: box.maxHeight),
                      // Innermost, so the pointer-signal resolver hands it
                      // the wheel before the scrollables do — a modified
                      // wheel zooms or pans instead of scrolling, and a
                      // plain one is left alone.
                      child: Listener(
                        onPointerMove: (event) {
                          if (event.buttons == kMiddleMouseButton) {
                            onPan(event.delta);
                          }
                        },
                        // A *modified* wheel is claimed through the resolver, so the
                        // scroll views around this one cannot act on the same event
                        // as well — a Ctrl+wheel zoom that also scrolled the lanes
                        // sideways is what an unclaimed signal looks like. A plain
                        // wheel is deliberately left unregistered: it belongs to the
                        // scrollable, which is what moves the rows (docs/07 §4.6).
                        onPointerSignal: (event) {
                          if (event is! PointerScrollEvent) return;
                          if (!wheelClaimed()) return;
                          GestureBinding.instance.pointerSignalResolver
                              .register(event, (resolved) {
                            if (resolved is PointerScrollEvent) {
                              onWheel(resolved, resolved.localPosition.dx);
                            }
                          });
                        },
                        child: SwipeZoom(
                          onStart: (at) => onSwipeStart(at.dx),
                          onZoom: onSwipeZoom,
                          child: Stack(
                          children: [
                            // The ground, in two shades: the work area keeps
                            // the panel's own surface, and everything outside it is
                            // washed a step darker. Without it the lane area was one
                            // long strip at a single value, which left a selected
                            // row almost nothing to stand out against — and left the
                            // span you are actually delivering invisible below the
                            // ruler.
                            WorkAreaGround(
                              key: const ValueKey<String>('tl-lane-ground'),
                              preview: workPreview,
                              committed: work,
                              axis: axis,
                              // The lower reach of the one band the ruler
                              // starts (§12A.1) — behind the bars, the keys
                              // and the marquee, because it is the ground they
                              // stand on. Lantern's lanes stand on a surface2
                              // band.
                              inside: t.m.timeline.ground,
                              outside: t.m.timeline.outside,
                              edge: t.m.line,
                            ),
                            // Behind the bars: dragging empty lane space boxes up
                            // keyframes (docs/07 §4.3); bars and key handles above
                            // still win their own gestures.
                            Positioned.fill(
                              child: MarqueeSelect(
                                key: const ValueKey('tl-lane-marquee'),
                                box: marquee,
                                selected: () => selectedKeys.value,
                                hits: _keysIn,
                                onSelect: onKeysSelected,
                                // A click that caught nothing is a click on empty
                                // lane space, which is the deselect gesture: the
                                // bars and the key handles above take their own
                                // taps, so only the ground reaches here. With
                                // `Ctrl` it plants a key on the keyed row it
                                // landed on instead (docs/07 §4.3), which is why
                                // the click is reported by position.
                                onClear: onDeselectAll,
                                onTapAt: (at) => _tapGround(context, at),
                              ),
                            ),
                            Positioned.fill(
                              child: ValueListenableBuilder<Set<String>>(
                                valueListenable: selectedKeys,
                                builder: (context, _, __) => KeyBlockMoveGrab(
                                  places: _selectedKeyPlaces(),
                                  axis: axis,
                                  stretch: stretch,
                                  magnet: magnet,
                                  snapTargets: snap,
                                  onMove: _moveHeldKeys,
                                  onStage: _writeHeldKeys,
                                  project: scope.app.project,
                                  staggerUnits: _staggerUnits,
                                ),
                              ),
                            ),
                            // Only the blocks in view are built, the rest
                            // held open by two blanks — so the stack keeps
                            // the height every overlay around it is drawn
                            // in this area's own pixels against, while a
                            // long precomp costs what is on screen.
                            LazyBlocks(
                              owner: comp,
                              rowAt: (i) => rows[i].id,
                              // Named so a budget test can read the layer's
                              // own paint count: a playhead-only change must
                              // leave it alone.
                              key: const ValueKey<String>('tl-lane-blocks'),
                              controller: vScroll,
                              heights: blockHeights,
                              viewport: box.maxHeight,
                              raised: layerDrag.raised,
                              memo: memo,
                              builder: (context, i) =>
                                  // The block slides by the same rule and
                                  // the same heights the outline's does, so
                                  // a layer dragged up the stack takes its
                                  // bar and its lanes with it.
                                  LayerDragSlide(
                                drag: layerDrag,
                                heights: blockHeights,
                                index: i,
                                side: LiftSide.trailing,
                                child: SizedBox(
                                  height: blockHeights[i],
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.stretch,
                                    children: [
                                      // **The layer selection is listened to
                                      // here**, the same way the outline row
                                      // listens to it: a bar draws itself lit
                                      // from its own layer's slice, so a click
                                      // that lights one bar rebuilds one bar
                                      // (docs/impl/ui-performance.md §4.4).
                                      // The group's combined bar, level with
                                      // its header row in the outline:
                                      // the earliest member's in point to the
                                      // latest one's out, and dragging it
                                      // slides every member as one step.
                                      if (rows[i].groupHeader != null)
                                        GroupBar(
                                          key: ValueKey<String>(
                                              'tl-groupbar-${rows[i].groupHeader!.id}'),
                                          header: rows[i].groupHeader!,
                                          actions: groupActions,
                                          xOfFrame: axis.xOf,
                                          framesOfDx: (dx) =>
                                              axis.framesOfPx(dx).round(),
                                        ),
                                      // The header's own effect lanes,
                                      // level with the outline's rows for
                                      // them: the same _lane the layer fold
                                      // uses, keyed under the group's own
                                      // prefix so its key selection filters
                                      // to these lanes and no layer's.
                                      if (rows[i]
                                          .drawnGroupRows
                                          .isNotEmpty)
                                        _LayerKeys(
                                          keys: selectedKeys,
                                          layerId: groupFoldPrefix(rows[i]
                                              .groupHeader!
                                              .group
                                              .id),
                                          builder: (context) => Column(
                                            key: ValueKey<String>(
                                                'tl-group-lanes-${rows[i].groupHeader!.id}'),
                                            children: [
                                              for (final row
                                                  in rows[i].drawnGroupRows)
                                                SizedBox(
                                                  height: t.density.laneRow,
                                                  child: _lane(t, rows[i].entry, row, snap, comp),
                                                ),
                                            ],
                                          ),
                                        ),
                                      if (rows[i].bodyDrawn &&
                                          rows[i].sequenceExtra == null)
                                        LayerBlock(
                                          selection: selection,
                                          layerId: rows[i].id,
                                          // A bar draws the span and the lit
                                          // state, nothing the property
                                          // selection moves: picking a key row
                                          // must not redraw the bar above it.
                                          onlyLit: true,
                                          audioOnly: rows[i].entry.info.kind == BridgeLayerKind.audio ||
                                              rows[i].entry.info.kind == BridgeLayerKind.bus,
                                          onEffectDropped: (data) => data
                                              .landOn(rows[i].entry.layer,
                                                  atFrame: Provider.of<LumitUiState>(
                                                          context,
                                                          listen: false)
                                                      .playheadFrame
                                                      .value)
                                              .then((_) => onChanged()),
                                          builder: (context, mine) => Bar(
                                            key: ValueKey<String>(
                                                'tl-bar-${rows[i].id}'),
                                            comp: comp,
                                            entry: rows[i].entry,
                                            hScroll: hScroll,
                                            axis: axis,
                                            razor: razor,
                                            selected: mine.selected,
                                            playheadFrame: () => playhead.value,
                                            onRazor: (frame) =>
                                                onRazor(rows[i].entry, frame),
                                            razorFrameAt: razorFrameAt,
                                            onSelect: () =>
                                                onSelect(rows[i].entry.layer),
                                            // A Sequence layer's view, or the
                                            // comp a Precomp draws (owner,
                                            // 2026-08-31) — the same opens a
                                            // double-click on the outline's
                                            // name performs; the panel's
                                            // handler tells the kinds apart.
                                            onOpenSequence: hasTimelineClips(rows[i].entry) ||
                                                    rows[i].entry.info.kind ==
                                                        BridgeLayerKind
                                                            .precomp ||
                                                    rows[i].captions
                                                ? () => onOpenSequence
                                                    ?.call(rows[i].entry)
                                                : null,
                                            captions: rows[i].captions &&
                                                    rows[i].sequenceExtra ==
                                                        null
                                                ? captions?.track(rows[i].id)
                                                : null,
                                            onChanged: onChanged,
                                            dragPreview: dragPreview,
                                            bounds: bounds[rows[i].id] ??
                                                BarBounds.free,
                                            summaryKeys: rows[i].summaryKeys,
                                            fps: fps,
                                            snapTargets: snap,
                                            magnet: magnet,
                                            showName: barNames,
                                            quantiseSound: quantiseSound,
                                            selectionMove: selectionMove,
                                          ),
                                        ),
                                      // A Sequence layer's own clips and
                                      // their speed envelope, in the room
                                      // the row grew for them —
                                      // the same `sequenceExtra` the
                                      // outline left the gap for, so the
                                      // view and its room are one answer.
                                      if (rows[i].bodyDrawn && rows[i].sequenceExtra != null)
                                        ClockedRows(
                                          layer: rows[i].entry.layer,
                                          axis: axis,
                                          builder: (axis, mirrored) => SequenceViewFrb(
                                            snapTargets: onOwnClock(snap, axis),
                                            magnet: magnet,
                                            sourceWaves: sourceWaves,
                                            mediaRevision: mediaRevision,
                                            key: ValueKey<String>(
                                                'tl-seq-${rows[i].id}'),
                                            entry: rows[i].entry,
                                            comp: comp,
                                            axis: axis,
                                            fps: fps,
                                            fpsNum: fpsNum,
                                            fpsDen: fpsDen,
                                            hScroll: hScroll,
                                            style: waveformStyle,
                                            razor: razor,
                                            onRazor: (frame) =>
                                                onRazor(rows[i].entry, frame),
                                            razorFrameAt: (x) => razorFrameAt(mirrored ? axis.width - x : x),
                                            onSelect: () =>
                                                onSelect(rows[i].entry.layer),
                                            onClose: () => onOpenSequence
                                                ?.call(rows[i].entry),
                                            propertiesOpen: clipPropertiesOpen,
                                            onClipProperties: onClipProperties == null
                                                ? null : (clip) => onClipProperties!(rows[i].id, clip),
                                            graphHeight: rows[i].sequenceExtra! -
                                                (captions?.track(rows[i].id)?.speech.isNotEmpty == true ? captionSpeechHeight : 0) -
                                                sequenceClipExtraHeight(rows[i].entry),
                                            onGraphHeight: (h) => onGraphHeight
                                                ?.call(rows[i].entry, h),
                                            onChanged: onChanged,
                                            wrapClips: (body, motion) => Stack(children: [
                                            Padding(padding: EdgeInsets.only(bottom: captions?.track(rows[i].id)?.speech.isNotEmpty == true ? captionSpeechHeight : 0), child: body),
                                            if (rows[i].captions)
                                              if (captions?.track(rows[i].id) case final track?)
                                                Positioned.fill(child: CaptionsRowFrb(
                                                motion: motion,
                                                key: ValueKey<String>(
                                                    'tl-captions-row-${rows[i].id}'),
                                                entry: rows[i].entry,
                                                track: track,
                                                axis: axis,
                                                fpsNum: fpsNum,
                                                fpsDen: fpsDen,
                                                hScroll: hScroll,
                                                snapTargets: onOwnClock(snap, axis),
                                                magnet: magnet,
                                                razor: razor,
                                                razorFrameAt: (x) => razorFrameAt(mirrored ? axis.width - x : x),
                                                onSelect: () =>
                                                    onSelect(rows[i].entry.layer),
                                                onClose: () => onOpenSequence
                                                    ?.call(rows[i].entry),
                                                onChanged: () {
                                                  captions?.reread(
                                                      rows[i].entry.layer);
                                                  onChanged();
                                                },
                                              )),
                                          ])),
                                        ),
                                      // One lane per fold-out row the outline shows,
                                      // from the same list it builds: keyframe rows
                                      // draw their diamonds, the waveform row its
                                      // peaks, the rest leave their room.
                                      // **The key selection is listened
                                      // to here, one layer at a time** —
                                      // the seam that keeps a click on a
                                      // property's name off the layers it
                                      // did not touch.
                                      if (rows[i].bodyDrawn && rows[i].open)
                                        _LayerKeys(
                                          keys: selectedKeys,
                                          layerId: rows[i].id,
                                          ownsPath: rows[i].ownsPath,
                                          builder: (context) => Column(
                                            key: ValueKey<String>(
                                                'tl-lanes-${rows[i].id}'),
                                            children: [
                                              for (final row
                                                  in rows[i].drawnRows)
                                                SizedBox(
                                                  height: t.density.laneRow,
                                                  child: rows[i].lane(row, fps, axis.perFrame, (part, band) => _lane(
                                                      t, rows[i].entry, part, snap,
                                                      onClock(comp, rows[i].entry.layer),
                                                      owner: rows[i], band: band)),
                                                ),
                                            ],
                                          ),
                                        ),
                                    ],
                                ),
                                ),),
                            ),
                            // The same wash again, over the bars this time: under
                            // them it was invisible along any row that had a layer
                            // in it, which is exactly the rows being looked at. Kept
                            // light, so what is out of range is dimmed rather than
                            // hidden.
                            WorkAreaGround(
                              key: const ValueKey<String>('tl-lane-wash'),
                              preview: workPreview,
                              committed: work,
                              axis: axis,
                              inside: t.m.inkAt(0),
                              outside:
                                  t.m.timeline.outside.withValues(alpha: 0.55),
                            ),
                            // The markers' regions, over the bars for the same
                            // reason: a region is there to line a layer up
                            // against, and behind the bars it would be hidden
                            // by the very rows it is being read on.
                            MarkerRegionsGround(
                              key: const ValueKey<String>('tl-lane-regions'),
                              comp: comp,
                              axis: axis,
                              preview: markerPreview,
                            ),
                            // The row hairlines, over everything and touching
                            // nothing: they run the full width of the lane
                            // area so the eye can track a row across the table,
                            // and they are drawn rather than given to each row as
                            // a border because a decorated box absorbs pointers —
                            // which would eat the marquee underneath.
                            //
                            // Anchored on the **panel's** pixel grid, not the
                            // content's: this painter rides the scrolled content, so
                            // it hands `rowSeamOffsets` the scroll offset as its
                            // rounding origin and listens to the scroll for the
                            // fractional part.
                            Positioned.fill(
                              child: IgnorePointer(
                                child: AnimatedBuilder(
                                  // The drag's band as well: this overlay is
                                  // above every block, so a layer in hand is
                                  // lifted over the seams by the seams
                                  // standing clear of it.
                                  animation: Listenable.merge([
                                    vScroll,
                                    layerDrag.band,
                                    layerDrag.seams,
                                    layerDrag.mark,
                                  ]),
                                  builder: (context, _) => CustomPaint(
                                    // The line marking a drop's place, for a
                                    // drag that is not carried. This overlay
                                    // rides the rows, so the mark is in its
                                    // pixels already.
                                    foregroundPainter:
                                        switch (layerDrag.mark.value) {
                                      final y? => DropMarkPainter(
                                          y: y, colour: t.m.drop),
                                      null => null,
                                    },
                                    painter: RowDividerPainter(
                                      stops: dividers,
                                      colour: t.m.timeline.seam,
                                      // Only the fraction: rounding is
                                      // invariant under whole-pixel shifts,
                                      // so a whole-pixel scroll changes
                                      // nothing and repaints nothing.
                                      origin:
                                          -((positionOf(vScroll)?.pixels ?? 0) %
                                              1.0),
                                      moves: layerDrag.seamMoves(blockHeights),
                                      lifted: layerDrag.band.value?.blank,
                                    ),
                                  ),
                                ),
                              ),
                            ),
                            // The marquee's box, over the bars and the seams
                            // it is dragged across.
                            MarqueeOverlay(box: marquee),
                            // The block-selection box, over the keys it holds
                            // and over the seams that cross it: it is
                            // the one thing here that describes the *whole*
                            // selection, so anything drawn on top of it would
                            // be drawn on top of the answer. It is also the one
                            // thing here that cannot be gated per layer, for
                            // the same reason — so it listens whole, being a
                            // single overlay.
                            // The keyframes the others in a shared project
                            // have selected, each ringed in its person's
                            // colour, under this person's own block.
                            if (sharing)
                              Positioned.fill(
                              child: ShareKeys(
                                comp: comp,
                                places: (held) => [
                                  for (final key
                                      in _keyPlaces(held.containsKey))
                                    (
                                      Offset(axis.xOf(key.frame),
                                          key.top + key.height / 2),
                                      held['${key.rowId}#${key.index}'] ??
                                          const <int>[],
                                    ),
                                ],
                              ),
                            ),
                            Positioned.fill(
                                child: ValueListenableBuilder<Set<String>>(
                                    valueListenable: selectedKeys,
                                    builder: (context, _, __) =>
                                        KeyBlockOverlay(
                                          scope: scope,
                                          places: _selectedKeyPlaces(),
                                          axis: axis,
                                          stretch: stretch,
                                          magnet: magnet,
                                          snapTargets: snap,
                                          fpsNum: fpsNum,
                                          fpsDen: fpsDen,
                                          comp: comp,
                                          onEase: onEase,
                                          onMove: _moveHeldKeys,
                                          onStage: _writeHeldKeys,
                                          onSelectKey: _selectKey,
                                          onKeyMenu: onKeyMenu,
                                        ))),
                          ],
                        ),
                        ),
                      ),
                    ),
                  ),
                )))),
              ],
            ),
            MarkerLinesGround(comp: comp, axis: axis, hScroll: hScroll),
            if (sharing) SharePlayheads(comp: comp, xOf: axis.xOf),
            if (sharing) ShareNotes(comp: comp, xOf: axis.xOf),
            // The playhead rides above every bar so it is never hidden behind
            // one, and it is the only thing here that redraws when it moves —
            // on its own layer, so that is true of the *painting* and not only
            // of the rebuilding (see [PlayheadOverlay]).
            PlayheadOverlay(playhead: playhead, xOf: axis.xOf),
          ],
        ));
  }

  /// One fold row's lane: diamonds for a keyed property, the waveform for
  /// the waveform row, empty room otherwise.
  /// Everything a lane key can land on (docs/07 §4.5), built once for the
  /// panel from the read model and the memoised marker list — so it costs no
  /// bridge calls, and no lane pays for another lane's targets.
  List<SnapTarget> _snapTargets() => timelineSnapTargets(
        captions: captions,
        rows: rows,
        comp: comp,
        playhead: playhead,
        work: work,
        fps: fps,
        frames: axis.frames,
      );

  Widget? _lane(LumitTheme t, BridgeLayerEntry entry, LayerFoldRow row,
      List<SnapTarget> snapTargets, CompositionReference comp,
      {LayerRow? owner, ClipLane? band}) {
    final id = entry.layer.internallayerId.toString();
    final artwork = owner?.artwork[row]?.placement;
    final rowId = owner?.pathOf(row) ?? foldRowPath(id, row);
    if (row is FoldWaveformRow) {
      // The mode store is listened to here, so flipping a chip repaints this
      // lane and nothing else — the toggle never rebuilds the table.
      return ListenableBuilder(
        // The chip's choice and the summary in hand, both of which change
        // this lane's picture and nothing else on the table.
        listenable: Listenable.merge([laneModes, summaries]),
        builder: (context, _) => ValueListenableBuilder<BarDragPreview?>(
        valueListenable: dragPreview,
        builder: (context, preview, _) {
          // Whether the drag in flight carries **this** layer — its own bar,
          // or a selection-mate's drag it rides along with.
          final p = preview != null && preview.layers.contains(id) ? preview : null;
          final fanned = p?.fan?[id];
          final span = entry.info.span;
          // The span as drawn — the document's frames plus any drag in flight —
          // and where its source starts, so a bar being dragged or trimmed
          // carries its transients with it in realtime.
          final ownShift = ownKeyShift(preview, entry, fps);
          final clocked = clockOf(entry.layer) != null;
          final (num inFrame, num outFrame) = p?.trims[id] ??
              (!clocked
                  ? (
                      entry.info.inFrame + (fanned ?? p?.deltaIn ?? 0),
                      entry.info.outFrame + (fanned ?? p?.deltaOut ?? 0)
                    )
                  : (id == p?.layerId ? p?.own : null) ??
                      switch (ownSpan(entry, fps)) {
                        (final from, final to) =>
                          (from + ownShift, to + ownShift),
                      });
          final startOffset = rationalSeconds(span.startOffset) +
              (clocked ? ownShift : fanned ?? p?.offsetShift ?? 0) / fps;
          final mode = laneModes.of(id);
          return ClockedRows(
            layer: entry.layer,
            axis: axis,
            builder: (axis, _) {
          final pieces = fps <= 0
              ? const <AxisPiece>[]
              : axis.pieces(inFrame, outFrame);
          return Stack(
            children: [
              // Spectral mode draws its texture in a boundary of its own, so
              // the image repaints without re-recording the block around it;
              // the wave keeps its plain painter, exactly as before.
              if (mode == LaneMode.spectral)
                for (final (nth, piece) in pieces.indexed)
                RepaintBoundary(
                  key: ValueKey<String>(
                      nth == 0 ? 'tl-spectral-$id' : 'tl-spectral-$id@$nth'),
                  child: SizedBox(
                    width: axis.width,
                    height: t.density.laneRow,
                    child: SpectralLane(
                      grid: summaries.spectra[id],
                      originSeconds: piece.origin / fps - startOffset,
                      secondsPerPixel: piece.step / fps,
                      left: piece.left,
                      right: piece.right,
                      height: t.density.laneRow * 2,
                    ),
                  ),
                )
              else if (mode == LaneMode.wave && sourceWaves != null &&
                  TimelineSourceWaves.directLayer(entry) != null)
                CustomPaint(
                  key: ValueKey<String>('tl-wave-$id'),
                  size: Size(axis.width, t.density.laneRow),
                  painter: SourceWavePainter(
                    views: sourceWaves!.views, id: id, row: 'compositing-layers',
                    scroll: hScroll, contentLeft: 0,
                    start: axis.xOf(inFrame), end: axis.xOf(outFrame),
                    step: 1 / (axis.perFrame * fps),
                    shift: (inFrame - entry.info.inFrame.toInt()) / fps +
                        rationalSeconds(span.startOffset) - startOffset,
                    colour: t.waveform.rest, colours: t.waveform, style: waveformStyle,
                    full: t.error,
                    gainDb: entry.info.audioGainDb, height: t.density.laneRow * 2,
                  ),
                )
              else
              for (final (nth, piece) in pieces.indexed)
                WaveformView(
                paintKey: ValueKey<String>(nth == 0 ? 'tl-wave-$id' : 'tl-wave-$id@$nth'),
                size: Size(axis.width, t.density.laneRow),
                peaks: summaries.peaks[id],
                painter: (peaks, reveal) => WaveformPainter(
                  peaks: peaks,
                  reveal: reveal,
                  // Canvas x 0 is the axis's left padding, comp time 0 sits a
                  // padding's width in, and the source's own clock runs from
                  // there less wherever the layer starts it.
                  originSeconds: piece.origin / fps - startOffset,
                  secondsPerPixel: piece.step / fps,
                  left: piece.left,
                  right: piece.right,
                  colours: t.waveform,
                  // The chip's answer, not the setting's alone: the stack for
                  // a stack lane, the single wave otherwise, sitting wherever
                  // the Settings choice puts every wave.
                  style: WaveformStyle(
                    multiwave: mode == LaneMode.stack,
                    fromBottom: waveformStyle.fromBottom,
                    combined: waveformStyle.combined,
                    scale: waveformStyle.scale,
                  ),
                  gainDb: entry.info.audioGainDb,
                  full: t.error,
                  // Both rows: the lane's own, and the empty one
                  // belonging to the **Waveform** twirl directly above it. A
                  // centred wave then sits on the divider between the two
                  // rather than inside half of one, and a wave rising from
                  // the floor has the pair to rise through. The paint reaches
                  // up; the row does not grow, so the outline and the lanes
                  // stay level.
                  height: t.density.laneRow * 2,
                ),
              ),
              // The volume rubber band ON the wave (the board): the
              // Volume curve as a line the pointer takes hold of, claiming
              // only the pixels near itself so the marquee keeps the rest of
              // the row.
              Positioned.fill(
                child: VolumeBand(
                  entry: entry,
                  axis: axis,
                  fps: fps,
                  fpsNum: fpsNum,
                  fpsDen: fpsDen,
                  barShift: clocked ? ownShift : keyShiftOf(preview, id),
                  rowHeight: t.density.laneRow,
                  snapTargets: snapTargets,
                  magnet: magnet,
                  onChanged: onChanged,
                ),
              ),
            ],
          );
            },
          );
        },
        ),
      );
    }
    // The line under a keyed row with an expression over its keys: the text,
    // pressed to open it, as a row with no keys shows it in its own lane.
    if (row case FoldExpressionRow(:final parent)) {
      final channels = graphChannels(
        scope: scope,
        layers: [entry],
        selected: [owner?.pathOf(parent) ?? foldRowPath(id, parent)],
        artworkOf: (_) => artwork,
      );
      final driven = [
        for (final channel in channels)
          if (channel.scalar is BridgeScalar_Expression) channel,
      ];
      if (driven.isEmpty) return null;
      return ExpressionLane(
        key: ValueKey<String>('tl-expression-lane-$rowId'),
        channels: driven,
        named: channels.length > 1,
        comp: comp,
        hScroll: hScroll,
        locked: entry.info.switches.locked,
        onChanged: onChanged,
      );
    }
    if (row is FoldTrackPointRow) {
      return TrackPointLane(layer: entry.layer, point: row.point, axis: axis);
    }
    // A shut heading draws the keys of what it holds,
    // as a shut layer's bar does.
    if (row is FoldGroupRow) {
      final keys = keysOfRows(row.inside);
      if (keys.isEmpty) return null;
      return ValueListenableBuilder<BarDragPreview?>(
        valueListenable: dragPreview,
        builder: (context, preview, _) => KeySummary(
          key: ValueKey<String>('tl-key-summary-$rowId'),
          keys: owner?.keysOnProgramme(row, keys) ?? keys,
          fps: fps,
          shift: keyShiftOf(preview, id),
          on: comp,
          ownShift: ownKeyShift(preview, entry, fps),
          axis: axis,
        ),
      );
    }
    final rowKeys = owner?.keysOf(row) ?? laneKeysOf(row);
    final summary = owner?.foldedKeysOf(row) ?? const <BridgeKeyframe>[];
    if (rowKeys.isEmpty && summary.isEmpty && row is! FoldAnimationRow) {
      // A row an expression drives has no keys to draw, so its lane shows the
      // expression, and that is where it is opened to be written. Only the
      // lead axis is read first, and a transform row may hold one on another.
      if (foldRowScalar(row) is! BridgeScalar_Expression &&
          row is! FoldTransformRow) {
        return null;
      }
      final channels = graphChannels(scope: scope, layers: [entry], selected: [rowId],
          artworkOf: (_) => artwork);
      final driven = [
        for (final channel in channels)
          if (channel.scalar is BridgeScalar_Expression) channel,
      ];
      if (driven.isEmpty) return null;
      return ExpressionLane(
        key: ValueKey<String>('tl-expression-lane-$rowId'),
        channels: driven,
        named: channels.length > 1,
        comp: comp,
        hScroll: hScroll,
        locked: entry.info.switches.locked,
        onChanged: onChanged,
      );
    }
    // The diamonds travel with a bar being moved, live (§6.26) — the same
    // reading the waveform above already takes from the same preview, and for
    // the same reason: a key that jumps only on release was never seen to
    // move. A trim leaves them where they are, which is what the release
    // writes too, since keys cross on the comp's clock by way of the layer's
    // start offset and only a move carries that offset with it.
    return ValueListenableBuilder<BarDragPreview?>(
      valueListenable: dragPreview,
      builder: (context, preview, _) => KeyLane(
        key: ValueKey<String>('tl-keys-$rowId'),
        entry: artwork?.entry ?? entry,
        row: row,
        rowId: rowId,
        band: band,
        keys: rowKeys,
        summaryKeys: summary,
        axis: axis,
        fps: fps,
        fpsNum: fpsNum,
        fpsDen: fpsDen,
        magnet: magnet,
        barShift: comp is ClockedComp ? 0 : keyShiftOf(preview, id),
        on: comp,
        ownShift: ownKeyShift(preview, entry, fps),
        snapTargets: snapTargets,
        // The **whole** selection, not this layer's share of it: a lane draws
        // only its own diamonds from it, but a drag started here carries every
        // key in hand, and those sit on rows this lane cannot see. What the
        // per-layer gate above decides is when to rebuild, not what to hand
        // over.
        selectedKeys: selectedKeys.value,
        stretch: stretch,
        onKeyMenu: (index, position) => onKeyMenu('$rowId#$index', position),
        onSelectKey: (index, additive) => _selectKey('$rowId#$index', additive),
        onMoveKeys: _moveHeldKeys,
        onStageKeys: _writeHeldKeys,
        project: scope.app.project,
        staggerUnits: _staggerUnits,
        onChanged: onChanged,
      ),
    );
  }
}

/// Rebuilds one layer's lanes only when *that layer's* selected keyframes
/// change — the lane half's `_LayerBlock`, and the same rule.
///
/// A `ValueListenableBuilder` here would not do: the selection is one set for
/// the whole table, so it changes for every layer at once and every layer's
/// lanes would redraw to fill one row's diamonds. The ids carry the row path,
/// and a row path starts with its layer's id, so a layer's own share is a
/// filter on that. The share is what this **compares**; what the lanes are
/// handed is still the whole selection, because a key drag started on one row
/// carries keys on rows this layer does not own.
class _LayerKeys extends StatefulWidget {
  const _LayerKeys({
    required this.keys,
    required this.layerId,
    this.ownsPath,
    required this.builder,
  });

  final ValueListenable<Set<String>> keys;
  final String layerId;
  final bool Function(String)? ownsPath;
  final WidgetBuilder builder;

  @override
  State<_LayerKeys> createState() => _LayerKeysState();
}

class _LayerKeysState extends State<_LayerKeys> {
  late Set<String> _mine = _read();

  Set<String> _read() => {
        for (final id in widget.keys.value)
          if (widget.ownsPath?.call(id) ?? isUnderPath(widget.layerId, id)) id,
      };

  @override
  void initState() {
    super.initState();
    widget.keys.addListener(_follow);
  }

  @override
  void didUpdateWidget(covariant _LayerKeys old) {
    super.didUpdateWidget(old);
    if (old.keys != widget.keys) {
      old.keys.removeListener(_follow);
      widget.keys.addListener(_follow);
    }
    // The area is rebuilding anyway — an edit, a zoom — so this is the free
    // moment to take the current share rather than hold one the notifier has
    // moved past.
    _mine = _read();
  }

  @override
  void dispose() {
    widget.keys.removeListener(_follow);
    super.dispose();
  }

  void _follow() {
    final next = _read();
    if (setEquals(next, _mine)) return;
    setState(() => _mine = next);
  }

  @override
  Widget build(BuildContext context) => widget.builder(context);
}
