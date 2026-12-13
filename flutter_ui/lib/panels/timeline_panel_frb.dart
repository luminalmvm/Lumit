// The Timeline panel, on the flutter_rust_bridge API.
//
// Two columns side by side over one shared time axis: an **outline** on the
// left (layer number, label chip, name, switches, blend mode, parent) and a
// **layer area** on the right (the ruler, the playhead, one bar per layer, the
// work area and the markers). Everything draws from the comp read model
// (state/comp_model.dart); edits go out through the reference handles.
//
// **What is here.** Adding every layer kind, deleting, duplicating, reordering,
// the eight switches, blend mode, parenting, dragging and trimming a layer's
// bar, scrubbing the playhead, the work area and marker cues.
//
// The **Graph** button swaps the layer area for the graph editor
// (graph_editor_frb.dart), which shapes the selected layer's curves.
//
// **The one rule the drags follow.** A bar drag is a live *preview* of nothing —
// unlike an effect or transform drag there is no cheap render to show, because
// moving a layer in time changes what every frame contains. So a bar drag holds
// its offset in Dart and commits one `set_span` on release: one op, one undo
// step, even when the gesture moved the in point and the start offset together.
//
// **What is left in this file** is the panel and the one state that holds the
// whole of it: what is twirled open, what is selected, the zoom and the two
// scroll positions, the keyboard, and the three build methods the halves are
// laid out in. Everything it draws with lives beside it, a file per piece —
// the shared numbers in timeline_metrics_frb.dart, then the toolbar, the
// outline and its row, the fold rows, the lane area, one lane, the key block,
// the bar and the bottom bar. This file re-exports the lot, so every name that
// was reachable through it before the split still is.

import 'dart:async';
import 'dart:collection';
import 'dart:math';

import 'package:clock/clock.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart' show FootageReference;
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/state/keymap.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/icons.dart' show iconSize;
import '../icons/lumit_icon.dart' as glyph_set;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart'
    show copySelectionFrb, exportFrb, pasteSelectionFrb;
import '../shell/model_settings_dialog.dart'
    show modelLightNames, showDroppedModelSettingsFrb;
import '../shell/precompose_dialog_frb.dart' show showPrecomposeDialogFrb;
import '../state/comp_model.dart';
import '../state/dock.dart';
import '../state/copies.dart' show clipHasAuthoredLayer;
import '../state/drag_payloads.dart';
import '../state/panel_folds.dart';
import '../state/settings.dart';
import '../state/share.dart';
import '../state/timeline_columns.dart';
import '../state/tools.dart';
import '../theme/motion.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
export 'timeline_extras_frb.dart' show rulerLabelStepSeconds, rulerLabelOf;

import 'timeline_metrics_frb.dart';
import 'timeline_layer_rows_frb.dart';
import 'timeline_bar_frb.dart';
import 'layer_source_menu.dart' show canReplaceSource, replaceLayerSources;
import 'timeline_toolbar_frb.dart';
import 'timeline_outline_frb.dart';
import 'timeline_lane_area_frb.dart';
import 'timeline_key_lane_frb.dart';
import 'timeline_key_block_frb.dart';
import '../widgets/marquee.dart' show MarqueeSelect;
import 'timeline_lane_bottom_bar_frb.dart';

import 'package:lumit_flutter/src/rust/api/project.dart';
import 'ease_popover.dart';
import 'easing_curve.dart';
import 'key_block.dart';
import 'easing_editor.dart';
import 'graph_editor_frb.dart';
import 'graph_lens_guides.dart' show GraphLensSwitch;
import 'graph_maths.dart';
import 'comp_graph_panel.dart' show CompGraphPanel;
import 'graph_box_lanes.dart';
import 'retime_commands.dart';
import '../shell/menu_layer_frb.dart' show selectedEntries;
import 'graph_panel.dart' show DrivenParam, drivenParamsOf;
import 'key_ease_fields.dart' show KeyEaseClaim;
import 'timeline_extras_frb.dart';
import 'timeline_navigator.dart';
import '../state/effect_target.dart';
import 'sequence_view_frb.dart';
import '../state/caption_tracks.dart';
import 'timeline_captions_frb.dart';
import 'sound_mix_row_frb.dart';
import 'spectral_lane_frb.dart';
import 'stagger.dart';
import 'timeline_razor.dart';
import 'timeline_snap.dart' show SnapTarget, snappedDelta, snapSuspended, withKeyTargets;
import 'layer_fold_frb.dart';
import 'clip_artwork_controls.dart';
import 'artwork_edit_target.dart';
import 'clip_artwork_binding.dart';
import 'model_fold_rows.dart' show modelPartPath, modelPartReveal;
import 'shape_entries.dart';
import 'template_place.dart' show placeTemplateInTimeline;
import 'package:lumit_flutter/src/rust/api/retime.dart';
import '../widgets/share_marks.dart';
import '../widgets/smooth_zoom.dart';
import '../widgets/zoom_anchored_scroll.dart';
import 'waveform_frb.dart';
import 'timeline_source_wave.dart';
import 'timeline_group_row_frb.dart';
import 'timeline_outline_row_frb.dart' show renameLayerInView;
import 'transform_rows_frb.dart';
import 'viewer_tool_cursor.dart' show handPanLayer;
import 'text_animator_rows_frb.dart'
    show
        TextAnimatorValue,
        animatorsMovedNote,
        watchAnimatorOrder,
        removeTextAnimatorValue,
        removeTextAnimators;

export 'timeline_metrics_frb.dart';
export 'timeline_layer_rows_frb.dart';
export 'timeline_mask_rows_frb.dart';
export 'timeline_shape_rows_frb.dart';
export 'timeline_retime_row_frb.dart';
export 'timeline_bar_frb.dart';
export 'timeline_toolbar_frb.dart';
export 'timeline_outline_frb.dart';
export 'timeline_outline_row_frb.dart';
export 'timeline_lane_area_frb.dart';
export 'timeline_key_lane_frb.dart';
export 'timeline_key_block_frb.dart';
export 'timeline_lane_bottom_bar_frb.dart';

part 'timeline_cut_rows.dart';

class TimelinePanelFrb extends StatefulWidget {
  final Widget Function(TimelineCutRows)? cutLanes;
  const TimelinePanelFrb({super.key, this.cutLanes});

  @override
  State<TimelinePanelFrb> createState() => _TimelinePanelFrbState();
}

class _TimelinePanelFrbState extends State<TimelinePanelFrb>
    with TickerProviderStateMixin {
  late final _cutRows = TimelineCutRows._(this);
  Panel get _host => widget.cutLanes == null ? Panel.timeline : Panel.cutTimeline;
  /// What is twirled open: layer ids, and the paths of the groups under them
  /// (`<layer>/transform`, `<layer>/effects/<effect>`, `<layer>/audio`). Held by
  /// the panel rather than by each row so the lane side can leave room for
  /// exactly the rows the outline draws — the two halves are one table, and a
  /// name that does not line up with its bar is worse than no fold-out at all.
  late final Set<String> _open = _folds.timelineOpen;

  /// Which **layer groups** are folded shut, by group id. Session
  /// state, held beside [_open] and for the same reason: a fold changes how
  /// many rows the table has, and the outline and the lanes have to leave room
  /// for exactly the same ones. Not document state — whether a band is twirled
  /// open is no more part of the composition than whether a layer is.
  late final Set<String> _foldedGroups = _folds.foldedGroups;

  /// Which group headers have their **effect lanes** twirled open, by
  /// group id — the fx tick's own fold, session state like the two above.
  /// The per-effect twirls under it live in [_open] under the header's
  /// group-prefixed paths, so the ordinary toggle road serves them unchanged.
  late final Set<String> _openGroupFx = _folds.groupFxOpen;

  /// The project's folds, which the three sets above are part of, so they
  /// outlive the panel and are saved with the project's view.
  PanelFolds get _folds =>
      Provider.of<LumitUiState>(context, listen: false).folds;

  /// Whether [id]'s twirl is down.
  ///
  /// One set now: the flat-sheet twirl set went with Keys mode and with the
  /// graph's own outline — both views that opened every layer by default, and
  /// neither of which exists now. Both remaining views are the Layers outline,
  /// where shut-by-default is the right answer.
  bool _isOpen(String id) =>
      _underReveal(id) ? !_revealShut.contains(id) : _open.contains(id);

  bool _underReveal(String path) {
    if (path.startsWith('c:') && _cutRows.hasReveal(path.split('/').first)) {
      return true;
    }
    if (_revealed.isEmpty) return false;
    if (widget.cutLanes != null && path.startsWith('c:')) {
      final owner = _cutRows.ownerOf(path);
      if (owner != null) return _revealed.containsKey(owner);
    }
    final pick = _ui?.cutClip.value;
    if (pick != null && (path == clipFoldPrefix(pick.clip) || path.startsWith('${clipFoldPrefix(pick.clip)}/'))) {
      return _revealed.containsKey(pick.layer.internallayerId.toString());
    }
    return _revealed.containsKey(layerIdOfPath(path));
  }

  /// Open or shut one twirl. The paths reach below the layer
  /// (`<layer>/transform` and the rest).
  ///
  /// Exactly this path: shutting a group leaves what was open *inside* it
  /// remembered, so twirling it back down finds it as it was.
  void _setOpen(String path, bool open) {
    // A heading inside a revealed layer folds without ending the reveal:
    // shutting the one keyed effect must not bring back Transform and every
    // other effect. The filter lasts until the layer's own twirl turns.
    if (_underReveal(path)) {
      open ? _revealShut.remove(path) : _revealShut.add(path);
      return;
    }
    // The layer's own twirl, by hand or by another reveal, so it stops
    // answering the last single `U`.
    _revealed.remove(path);
    _cycleOpened.remove(path);
    _revealShut.removeWhere((p) => isUnderPath(path, p));
    if (open) {
      _open.add(path);
    } else {
      _open.remove(path);
    }
  }

  /// Shut [id] and forget everything opened inside it — what a reveal key does
  /// before it opens the rows it names, so a reveal shows what it says rather
  /// than adding to whatever the last one left open.
  void _shutLayerDeep(String id) {
    _revealed.remove(id);
    _cycleOpened.remove(id);
    _revealShut.removeWhere((p) => isUnderPath(id, p));
    _open.removeWhere((p) => p == id || isUnderPath(id, p));
  }

  /// Which layers' sources carry sound, by id. Cached because answering it
  /// probes the file with FFmpeg, which must never happen in a build — the same
  /// reason the Project panel caches missing media. Absent means "not asked
  /// yet", and a layer with no entry simply shows no Audio group until the
  /// answer arrives.
  final Map<String, bool> _hasAudio = {};

  /// Which layers have a picture to show, by id — the mirror of
  /// [_hasAudio], cached for the same reason and filled in the same pass.
  /// A layer with no entry is assumed to have one: the visibility switch is
  /// the one nearly every layer uses.
  final Map<String, bool> _hasPicture = {};

  /// Project item changes, which is how a relink reaches this panel.
  StreamSubscription<ScopedChange>? _itemChanges;

  /// Each open lane's peaks and spectrogram, by layer id — the stretch of
  /// source it is currently showing, summarised to one bucket per pixel
  /// column.
  ///
  /// Refetched when the zoom or the scroll moves the window far enough to
  /// matter, which is what keeps the drawn detail level with the zoom instead
  /// of blocky. Peaks belong to the file, so the painter maps them through the
  /// live in/out/offset and a drag or a trim carries the transients with it
  /// without asking again. The lanes listen to the store for the answers, so
  /// an arrival never rebuilds the table ([AudioLaneSummaries]).
  final AudioLaneSummaries _summaries = AudioLaneSummaries();

  /// What each layer's peaks were fetched for: the window, the bucket count
  /// and the wave style. Equal keys mean the answer in hand is still the right
  /// one, so nothing is asked again — a scroll of a few pixels rounds to the
  /// same key by design ([WaveformRequest]).
  final Map<String, String> _peakKeys = {};

  /// What each spectral-mode lane's spectrogram was fetched for — the peaks'
  /// own bargain, for the other picture. A layer holds one summary or the
  /// other, never both: the mode decides which fetch runs, and the loser's
  /// entry is dropped so a long session does not keep two summaries of every
  /// lane it has looked at.
  final Map<String, String> _spectraKeys = {};

  /// A lane-mode chip changed: fetch what the new mode needs. No
  /// rebuild here — the chips and the lanes listen to [laneModes] themselves,
  /// which is what keeps the toggle off the rest of the table.
  void _onLaneMode() {
    if (!mounted) return;
    _refreshPeaks(_lastLayers);
  }

  /// The lanes' viewport width as the last layout measured it. Written during
  /// build and never read to decide layout.
  ///
  /// Two things read it: how much audio a waveform lane is showing, which is
  /// what the peak window is worked out from; and the zoom, which
  /// needs the width at magnification 1 to know what a frame is worth in
  /// pixels *now* — it cannot ask the axis, because the axis is rebuilt from
  /// the zoom itself ([_laneFrames] is its other half).
  double _laneViewport = 0;

  /// Each Footage layer's source length in comp frames, by layer id. Cached
  /// for the same reason [_hasAudio] is: the answer comes from probing the
  /// file with FFmpeg, which must never happen in a build. Absent means "not
  /// asked yet"; a null value means the answer never came (no media feature,
  /// missing file), which leaves that layer's ends free.
  final Map<String, int?> _footageFrames = {};

  Map<String, BarBounds> _barBounds = {};

  /// The document revision [_barBounds] was worked out at. A precomp's length
  /// and a layer's Retime are both one edit away from changing, so the bounds
  /// are taken again whenever the document moves — and never in between, which
  /// is what keeps a rebuild free of bridge calls.
  int? _boundsRevision;

  /// The comp those bounds were taken on. The master fader and the mix mark
  /// read beside them are the comp's own, and fronting another comp moves no
  /// document revision, so the guard holds both - as the work area does.
  CompositionReference? _boundsComp;

  /// Whether a layer's name is written along its bar — Settings ▸ Interface ▸
  /// Panels, off by default. Read here, once per build of the panel,
  /// and handed down to the bars.
  bool get _barNames => Provider.of<LumitUiState>(context, listen: false)
      .workspace
      .interface
      .layerNamesOnBars;

  bool get _quantiseSound => Provider.of<LumitUiState>(context, listen: false)
      .workspace
      .interface
      .quantiseSound;

  /// What the chrome says — Settings ▸ Appearance ▸ Interface ▸ *Chrome
  /// labels*, read once per build of the panel and handed down.
  ///
  /// Held in a field rather than looked up by each toggle: the column toggles
  /// rebuild on every hover in the bar, and a settings lookup per toggle per
  /// hover is exactly the pattern that must stay out of the paint path.
  ChromeLabels _chromeLabels = ChromeLabels.icons;

  WaveformStyle get _waveformStyle {
    final interface =
        Provider.of<LumitUiState>(context, listen: false).workspace.interface;
    return WaveformStyle(
      multiwave: interface.multiwaveWaveforms,
      fromBottom: interface.waveformsFromBottom,
      scale: interface.waveformScale,
    );
  }

  final _waveReads = WaveformReads();
  late final _sourceWaves = TimelineSourceWaves(_ui!, this);
  bool _waveRefreshQueued = false;

  void _queueWaveRefresh() {
    if (_waveRefreshQueued) return;
    _waveRefreshQueued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _waveRefreshQueued = false;
      if (mounted && widget.cutLanes == null) _refreshPeaks(_lastLayers);
    });
  }

  /// Fetch peaks for every layer whose Waveform twirl is open, over the stretch
  /// of audio the lanes are showing right now.
  ///
  /// **This is what makes the resolution follow the zoom.** The old lane asked
  /// once for 2 048 buckets across the whole source and kept them for the
  /// session, so zooming in stretched the same coarse summary until it was a
  /// staircase. Now the window is the visible one and the buckets are the
  /// visible pixel columns, so a wave has as much detail as there is room to
  /// show, at any zoom.
  ///
  /// Called from the build *and* from the lanes' scroll, because scrolling
  /// moves the window without changing anything the panel rebuilds for. The
  /// request rounds itself off, so an ordinary scroll asks nothing new and only
  /// a real move sends a fetch.
  void _refreshPeaks(List<BridgeLayerEntry> layers) {
    final ui = _ui;
    if (ui == null) return;
    _sourceWaves.motion(context, playing: ui.playing.value);
    final frames = ui.model.durationFrames;
    final fps = ui.model.fps;
    final width = _laneViewport * _zoom;
    if (frames <= 0 || fps <= 0 || width <= 0 || _laneViewport <= 0) return;
    final maxOffset = max(0.0, width - _laneViewport);
    final offset =
        (positionOf(_hLane)?.pixels ?? 0.0).clamp(0.0, maxOffset);
    final secondsPerPixel = frames / fps / width;
    final viewStart = offset * secondsPerPixel;
    final viewEnd = (offset + _laneViewport) * secondsPerPixel;

    final visible = <String>{};
    final mediaRevision = context.read<LumitState>().itemsRevision;
    for (final entry in layers) {
      final id = entry.layer.internallayerId.toString();
      if (!hasLayerWaveform(entry.info) || !_open.contains(waveformPath(id))) {
        // A shut lane keeps nothing: the window it was fetched for is stale by
        // the time it opens again, and the memory is a whole track's summary.
        _waveReads.forget(id);
        _summaries.peaks.remove(id);
        _peakKeys.remove(id);
        _summaries.spectra.remove(id);
        _spectraKeys.remove(id);
        continue;
      }
      final span = entry.info.span;
      final startOffset = rationalSeconds(span.startOffset);
      // The layer's own source clock: comp time less where its source starts.
      final request = WaveformRequest.forView(
        startSeconds: viewStart - startOffset,
        endSeconds: viewEnd - startOffset,
        pixels: _laneViewport,
      );
      if (request == null) continue;
      // A retimed layer's buckets are taken through its Retime map, so
      // reshaping the map changes the answer without moving the window. Only a
      // retimed layer pays for that: an ordinary one keys on the window alone
      // and an edit anywhere else in the document asks for nothing.
      final retimed =
          entry.info.retime == null ? '' : '|${ui.model.heldRevision}';
      // The lane's mode decides which picture is fetched: the
      // spectrogram in spectral mode, the peaks otherwise — never both.
      final mode = laneModes.of(id);
      final source = mode == LaneMode.wave
          ? TimelineSourceWaves.directLayer(entry.info) : null;
      if (source != null) {
        final start = entry.info.inFrame.toDouble() / fps;
        final end = entry.info.outFrame.toDouble() / fps;
        final lo = max(start, viewStart);
        final hi = min(end, viewEnd);
        if (hi > lo) {
          visible.add(id);
          _sourceWaves.footage(
              id, 'compositing-layers', source, entry.info.waveformStreams ?? const [],
              (time) => start - startOffset + time, lo - start, hi - start,
              secondsPerPixel, revision: mediaRevision,
              bounds: (start - startOffset, end - startOffset));
        }
        _waveReads.forget(id);
        _summaries.peaks.remove(id);
        _peakKeys.remove(id);
        _summaries.spectra.remove(id);
        _spectraKeys.remove(id);
        continue;
      }
      if (mode == LaneMode.spectral) {
        _summaries.peaks.remove(id);
        _peakKeys.remove(id);
        final key = '${request.key}$retimed';
        if (_spectraKeys[id] == key) continue;
        _spectraKeys[id] = key;
        _waveReads.request(id, () => entry.layer.audioSpectrogram(
            startSeconds: request.startSeconds, endSeconds: request.endSeconds,
            columns: request.buckets), (grid) {
          if (!mounted || _spectraKeys[id] != key) return;
          _summaries.spectra[id] = grid;
          _summaries.changed();
        }, onError: () {
          if (_spectraKeys[id] == key) _spectraKeys.remove(id);
        });
        continue;
      }
      _summaries.spectra.remove(id);
      _spectraKeys.remove(id);
      final bands = mode == LaneMode.stack;
      final key = '${request.key}|$bands$retimed';
      // Claimed before the fetch starts, so a rebuild mid-decode does not ask
      // twice for the same window.
      if (_peakKeys[id] == key) continue;
      _peakKeys[id] = key;
      _waveReads.request(id, () => entry.layer.audioPeaks(
        startSeconds: request.startSeconds, endSeconds: request.endSeconds,
        buckets: request.buckets, multiwave: bands,
      ).then((peaks) => withSamples(peaks, secondsPerPixel, request,
          (a, b) => entry.layer.audioSamples(startSeconds: a, endSeconds: b))), (peaks) {
        if (!mounted || _peakKeys[id] != key) return;
        _summaries.peaks[id] = peaks;
        _summaries.changed();
      }, onError: () {
        if (_peakKeys[id] == key) _peakKeys.remove(id);
      });
    }
    _sourceWaves.views.keepRow('compositing-layers', visible);
    _refreshMixPeaks(ui, viewStart, viewEnd);
  }

  /// The Sound mix row's peaks over the lanes' window - the comp's own mix,
  /// which changes with every edit, so the document revision is part of the
  /// key where a layer's peaks key on the window alone.
  ///
  /// An empty answer is the engine still preparing the mix (or a machine
  /// with nothing to play it through): the row asks again after a moment, a
  /// handful of times, then leaves it until the window or the document moves.
  void _refreshMixPeaks(LumitUiState ui, double viewStart, double viewEnd) {
    if (!_mixRowShown) {
      _mixPeaks = null;
      _mixPeakKey = null;
      _mixRetry?.cancel();
      _waveReads.forget('mix');
      return;
    }
    final comp = ui.selectedComp;
    if (comp == null) return;
    final request = WaveformRequest.forView(
        startSeconds: viewStart, endSeconds: viewEnd, pixels: _laneViewport);
    if (request == null) return;
    final key = '${request.key}|${ui.model.heldRevision}';
    if (_mixPeakKey == key) return;
    if (_mixAskKey != key) {
      _mixAsks = 0;
      _mixAskKey = key;
    }
    _mixPeakKey = key;
    _waveReads.request('mix', () => comp.audioMixPeaks(
      startSeconds: request.startSeconds,
      endSeconds: request.endSeconds,
      buckets: request.buckets,
    ), (peaks) {
      if (!mounted || _mixPeakKey != key) return;
      if (peaks.buckets == 0) {
        if (_mixAsks >= 12) return;
        _mixAsks += 1;
        _mixRetry?.cancel();
        _mixRetry = Timer(waveMixRetry(_mixAsks), () {
          _mixRetry = null;
          if (!mounted || _mixPeakKey != key) return;
          _mixPeakKey = null;
          _refreshPeaks(_lastLayers);
        });
        return;
      }
      setState(() => _mixPeaks = peaks);
    }, onError: () {
      if (_mixPeakKey == key) _mixPeakKey = null;
    });
  }

  /// The lanes scrolled: the visible window moved, so the waveforms may want a
  /// finer summary of somewhere else. Nothing is rebuilt here — the fetch calls
  /// `setState` only when an answer actually arrives.
  void _onLaneScroll() {
    if (_peakKeys.isEmpty &&
        _summaries.peaks.isEmpty &&
        _spectraKeys.isEmpty &&
        !_mixRowShown) {
      return;
    }
    _refreshPeaks(_lastLayers);
  }

  List<BridgeLayerEntry> _lastLayers = const [];

  /// Work out how far every layer's ends may be dragged.
  ///
  /// Two costs, kept apart. A **footage** length means opening the file, so it
  /// is asked once per layer, off the build, and kept until the project's
  /// items change ([_onItemsChanged]). Everything else is a cheap read that
  /// an edit can change (a precomp lengthened in its comp settings, Retime
  /// switched on), so the whole table is rebuilt when — and only when — the
  /// document revision moves.
  void _refreshBounds(CompModel model, int fpsNum, int fpsDen) {
    final layers = model.layers;
    for (final entry in layers) {
      final id = entry.layer.internallayerId.toString();
      if (entry.info.kind != BridgeLayerKind.footage ||
          _footageFrames.containsKey(id)) {
        continue;
      }
      // Claim the slot first, so a rebuild mid-probe does not probe twice.
      _footageFrames[id] = null;
      final ItemReference? source;
      try {
        source = entry.layer.getSourceItem();
      } catch (_) {
        continue;
      }
      if (source is! ItemReference_Footage) continue;
      source.field0.mediaInfo().then((info) {
        if (!mounted || info == null) return;
        setState(() {
          _footageFrames[id] = footageSourceFrames(info, fpsNum, fpsDen);
          // The answer changes the bounds, and the document has not moved:
          // forget the revision so the next build works them out again.
          _boundsRevision = null;
        });
      });
    }

    final revision = model.revision;
    final comp = _ui?.selectedComp;
    if (revision != null &&
        revision == _boundsRevision &&
        comp == _boundsComp) {
      return;
    }
    _boundsRevision = revision;
    _boundsComp = comp;
    // The master fader and the mix mark, for the Sound mix row - one read
    // each per revision, on the same bargain as everything below.
    try {
      _masterDb = comp?.masterVolumeDb() ?? 0;
      _soundMix = comp?.soundMix() ?? false;
    } catch (_) {}
    _barBounds = {
      for (final entry in layers)
        entry.layer.internallayerId.toString():
            _boundsOf(entry, fpsNum, fpsDen),
    };
    // The Flow group's parameters and the Volume scalar, for the fold-out's
    // rows: neither is in the read model, so they are read here — once per
    // document revision, on the same bargain as the bounds — and ride down on
    // the rows rather than being asked for per rebuild.
    final flowParams = <String, BridgeFlowParams>{};
    final volumeDb = <String, BridgeScalar>{};
    final driven = <String, Map<String, DrivenParam>>{};
    for (final entry in layers) {
      final id = entry.layer.internallayerId.toString();
      if (_hasAudio[id] ?? false) volumeDb[id] = entry.info.volumeDb;
      _readFoldExtras(entry, flowParams, driven);
    }
    _flowParams = flowParams;
    _volumeDb = volumeDb;
    _driven = driven;
  }

  void _foldExtrasReady() => setState(() {});

  void _readFoldExtras(BridgeLayerEntry entry, Map<String, BridgeFlowParams> flowParams,
      Map<String, Map<String, DrivenParam>> driven) {
    final id = entry.layer.internallayerId.toString();
    try {
      if (entry.info.flow) flowParams[id] = entry.layer.getFlowParams();
      // Which parameters a wire is deciding, so a fold-out
      // row draws its *driven* mark where its stopwatch would be. Only a
      // layer with an effect stack can have one, and the answer rides down
      // on the row rather than being asked for per rebuild.
      //
      // **And only a layer with a wire in it at all**. Reading the
      // graph is the most expensive question on this walk, and it was asked
      // of every layer carrying effects on every document revision — 49
      // crossings and 17 ms per click on the owner's project — to hear "no
      // wires" from every one of them. The model says so for nothing.
      if (entry.info.wired && entry.info.effects.isNotEmpty) {
        final wired = drivenParamsOf(entry.layer);
        if (wired.isNotEmpty) driven[id] = wired;
      }
    } catch (_) {
      // A layer gone between the model read and this: its rows go too.
    }
  }

  Map<String, BridgeFlowParams> _flowParams = {};
  Map<String, BridgeScalar> _volumeDb = {};
  Map<String, Map<String, DrivenParam>> _driven = {};

  ({int start, int end, bool whole})? _workArea;

  /// The ruler's staged span while a work-area edge is mid-drag: substituted
  /// for the document's below, so the lane and graph highlights move with the
  /// hand while the write still lands once, on release.
  ///
  /// **A notifier, not a field the panel rebuilds on**. The grounds that draw
  /// the band listen to it for themselves ([WorkAreaGround]), so a pointer move
  /// repaints three washes instead of rebuilding the whole Timeline — the
  /// outline, every row, the lanes, the key counts and the snap targets — which
  /// is what made an edge drag crawl on a real project. Its value is still read
  /// at build time, so a rebuild that happens mid-drag for its own reasons draws
  /// the staged span rather than jumping back.
  final ValueNotifier<({int start, int end, bool whole})?> _workPreview =
      ValueNotifier(null);

  /// The marker a drag on the ruler has staged, for the same reason: a
  /// region's band in the lanes and the graph follows its flag by listening,
  /// not by this panel rebuilding on every pointer move.
  final ValueNotifier<MarkerPreview?> _markerPreview = ValueNotifier(null);
  int? _workRevision;
  CompositionReference? _workComp;

  BarBounds _boundsOf(BridgeLayerEntry entry, int fpsNum, int fpsDen) {
    final info = entry.info;
    // Retime frees both ends (docs/04-RETIMING.md). One question now, not two:
    // the Retime property is the only map, so the read model's own field is
    // the whole answer and the bar no longer crosses the bridge to ask a
    // second time.
    final retimed = info.retime != null;
    int? sourceFrames;
    try {
      switch (info.kind) {
        case BridgeLayerKind.footage:
          sourceFrames = _footageFrames[entry.layer.internallayerId.toString()];
        case BridgeLayerKind.precomp:
          sourceFrames = info.sourceFrames;
        default:
          // Every generated kind: nothing to run out of, both ends free.
          sourceFrames = null;
      }
    } catch (_) {
      // A layer that has gone, or a source that cannot be read: free ends
      // rather than a bar pinned to a guess.
      return BarBounds.free;
    }
    return barBounds(
      startOffsetFrame: frameOfTime(info.span.startOffset, fpsNum, fpsDen),
      sourceFrames: sourceFrames,
      retimed: retimed,
    );
  }

  /// Twirl a fold open or shut. Shutting one drops the selection inside it: a
  /// selected property that is no longer on screen is a highlight with nowhere
  /// to sit, and it came back as soon as the fold reopened — on a layer the user
  /// had since stopped working on.
  ///
  /// **A twirl on a selected row moves every selected row with it** (§6.4, the
  /// rule the Effect controls' twirls follow): five layers picked out and one
  /// of their twirls clicked opens all five, and they all take the clicked
  /// row's new state, so a mixed set comes out even rather than inverted row
  /// by row. A twirl on a row that is *not* in the selection is still about
  /// that row alone — clicking something unselected has never meant "and the
  /// selection too".
  void _toggle(String path) => setState(() {
        final opening = !_isOpen(path);
        for (final row in rowsTwirledWith(path, _twirlSelection(path))) {
          _setOpen(row, opening);
          if (!opening) _dropSelectionUnder(row);
        }
      });

  void _setCutClipOpen(String layer, String path, bool opening) => setState(() {
        opening ? _open.add(path) : _open.remove(path);
        if (_animatedOnly || _revealed.containsKey(layer)) {
          opening ? _revealShut.remove(path) : _revealShut.add(path);
        }
        if (!opening) _dropSelectionUnder(path);
      });

  void _toggleTimelinePath(String path) {
    final owner = _cutRows.ownerOf(path);
    if (owner != null && !path.contains('/')) {
      _cutRows.toggleClip(owner, UuidValue.fromString(path.substring(2)));
    } else {
      _toggle(path);
    }
  }

  void _foldPaths(List<String> paths, bool open) => setState(() {
        for (final path in paths) {
          _setOpen(path, open);
          if (!open) _dropSelectionUnder(path);
        }
      });

  /// The layers Expand all and Collapse all act on: the selected ones, or every
  /// one with none selected.
  List<BridgeLayerEntry> get _foldTargets {
    final ui = _ui;
    if (ui == null) return const [];
    final picked = ui.selectedLayerIds;
    return [
      for (final e in ui.model.layers)
        if (picked.isEmpty || picked.contains(e.layer.internallayerId)) e,
    ];
  }

  /// Open each layer and the groups under it, as far as the rows that show
  /// what is keyed. An effect stays shut, or one Levels would fill the panel.
  void _expandLayers() => setState(() {
        for (final entry in _foldTargets) {
          final id = entry.layer.internallayerId.toString();
          _setOpen(id, true);
          _open.addAll([
            transformPath(id),
            if (widget.cutLanes != null || entry.info.effects.isNotEmpty) effectsPath(id),
            if (entry.info.masks.isNotEmpty) masksPath(id),
          ]);
        }
      });

  void _collapseLayers() => setState(() {
        for (final entry in _foldTargets) {
          final id = entry.layer.internallayerId.toString();
          _shutLayerDeep(id);
          _dropSelectionUnder(id);
        }
      });

  TimelineFoldRows _foldRows() {
    final ids = [
      for (final e in _foldTargets) e.layer.internallayerId.toString()
    ];
    return (
      expand: ids.any((id) => !_isOpen(id)) ? _expandLayers : null,
      collapse: ids.any(_isOpen) ? _collapseLayers : null,
      reveal: _ui?.requestRevealFilter,
      anyPicked: _selectedProperties.isNotEmpty,
    );
  }

  /// Every row [path]'s twirl could carry with it, as the paths [_open] is
  /// keyed by: the selected layers for a layer's twirl, the selected
  /// properties for a heading's. Never both, or shutting a picked heading
  /// would shut the selected layer round it.
  Set<String> _twirlSelection(String path) => layerIdOfPath(path) == null
      ? {
          for (final id in _ui?.selectedLayerIds ?? const <UuidValue>{})
            id.toString(),
        }
      : {..._selectedProperties};

  void _dropSelectionUnder(String path) {
    // The heading itself stays picked: it is still on show, and a click that
    // shuts it is the same click that picks it, for Delete to act on.
    _selectedProperties.removeWhere((p) => isUnderPath(path, p));
    _laneKeySelection.removeWhere((id) {
      final hash = id.lastIndexOf('#');
      if (hash <= 0) return false;
      final row = id.substring(0, hash);
      return row == path || isUnderPath(path, row);
    });
    _graphKeySelection.clear();
  }

  /// Nothing selected: no layer, no properties, no keyframes.
  ///
  /// Clicking empty space in either half of the table is how you get here. An
  /// editor with no way *out* of a selection makes every following command
  /// ambiguous — Delete, U and the Retime chord all read the selection first,
  /// and until now the only way to change it was to pick something else.
  void _deselectAll(LumitUiState ui) {
    if (ui.selectedLayer.value == null &&
        _selectedProperties.isEmpty &&
        _laneKeySelection.isEmpty &&
        _graphKeySelection.isEmpty &&
        _highlighted == null) {
      return;
    }
    setState(() {
      // Clears the list as well as the primary — `_syncSelection` only follows
      // the primary the other way (one layer set becomes the whole selection),
      // so dropping it alone would leave the list holding what was let go.
      ui.clearSelection();
      _selectedProperties.clear();
      _publishPickedPart();
      _laneKeySelection.clear();
      _graphKeySelection.clear();
      _highlighted = null;
    });
  }

  /// Select a layer by click: plain replaces, Ctrl toggles, Shift extends the
  /// range down the stack — the same three rules a property row follows
  /// ([_selectProperty]), because a selection that behaved one way for rows
  /// and another for layers would be two selections to learn.
  ///
  /// The list is the shell's, so this hands the work to
  /// [LumitUiState.setSelection] and [LumitUiState.toggleSelected] rather than
  /// keeping a second idea of what is selected: the Viewer's boxes, Delete and
  /// the split all read that one list.
  ///
  /// A layer's properties are not selected with it: a click on a layer's name
  /// means "this layer", and leaving a property of the layer before it lit is
  /// a highlight belonging to nothing on screen.
  ///
  /// **Published, not `setState`** (docs/impl/ui-performance.md §4.4). A layer
  /// click used to redraw the whole panel to move one row's lit state: measured
  /// at one 39–67 ms build frame on the owner's comp, which is four frames of
  /// the 8.3 ms budget for a click that changes the shading of two blocks. The
  /// rows and the bars listen for their own slice of [TimelineSelection]
  /// instead, so what redraws is the layer let go of and the layer taken up.
  /// Graph mode is the exception the property paths already carve out: the
  /// picked properties *are* its curves, and dropping them gives it a new
  /// picture to draw.
  /// Everything a **layer group's** two rows can be asked to do, built
  /// once per build and handed to both halves so the header and its combined
  /// bar act on one set rather than two that agree.
  ///
  /// Every one of them is a forward: the engine decides what grouping means,
  /// what a broadcast switch does and how far a drag may travel, and the panel
  /// only says which group and how much. The single exception is the fold
  /// itself, which is session state and has no business in the document.
  GroupActions _groupActions(LumitUiState ui, CompositionReference comp) =>
      GroupActions(
        onToggleFold: (id) => setState(() {
          if (!_foldedGroups.remove(id)) _foldedGroups.add(id);
        }),
        // Choosing the header chooses the band, which is what makes every
        // command that runs over the selection — the stack drag included —
        // reach the whole group without a second road for groups.
        onSelect: (g) {
          final byId = {
            for (final e in ui.model.layers) e.layer.internallayerId: e.layer,
          };
          ui.setSelection([
            for (final m in g.members)
              if (byId[m] != null) byId[m]!,
          ]);
          // After the write, not before: setting the selection notifies the
          // listener that clears this, so the order is what leaves it set.
          _selectedGroup = g.id;
          // The header is now the Effect controls panel's subject —
          // after setSelection for the same clears-then-sets reason above.
          ui.selectedGroupHeader.value = g.id;
          // Published, not `setState` — [_selectLayer]'s own rule (WP-2): the
          // rows and bars listen for their slice of [TimelineSelection], so
          // what redraws is the band lit and the layers let go. The header
          // click used to rebuild the whole panel on top of the publish,
          // which is why choosing a group was "far slower than selecting any
          // other layer" (owner, 2026-08-31). Graph mode keeps the rebuild
          // the layer path keeps: the picked properties are its picture.
          _publishRowSelection();
          _publishLaneKeys();
          if (_graph) setState(() {});
        },
        onRename: (g, name) {
          comp.setGroupName(group: g.id, name: name);
          ui.model.refresh();
        },
        onLabel: (g, label) {
          comp.setGroupLabel(group: g.id, label: label);
          ui.model.refresh();
        },
        onSwitch: (g, which, on) {
          comp.setGroupSwitch(group: g.id, switch_: which, on_: on);
          ui.model.refresh();
        },
        onUngroup: (g) {
          comp.ungroup(group: g.id);
          _foldedGroups.remove(g.id.toString());
          ui.model.refresh();
        },
        // The heavy fold, from the light one's own menu: the group's members
        // handed to the precompose dialogue that already existed, so there is
        // one implementation of "pack these into a comp" rather than a
        // group-shaped copy of one.
        onPrecompose: (g) {
          final byId = {
            for (final e in ui.model.layers) e.layer.internallayerId: e.layer,
          };
          final layers = [
            for (final m in g.members)
              if (byId[m] != null) byId[m]!,
          ];
          if (layers.isEmpty) return;
          showPrecomposeDialogFrb(
            context: context,
            comp: comp,
            selectedLayers: layers,
            ui: ui,
            workspace: ui.workspace,
            // Named so the engine carries the header's effect stack onto the
            // new Precomp layer and retires the emptied band.
            group: g.id,
          );
        },
        onShift: (g, delta) {
          comp.shiftGroup(group: g.id, delta: delta);
          ui.model.refresh();
        },
        onToggleFxFold: (id) => setState(() {
          if (!_openGroupFx.remove(id)) _openGroupFx.add(id);
        }),
      );

  void _selectLayer(LumitUiState ui, LayerReference? layer,
      {List<BridgeLayerEntry> among = const []}) {
    _aimLayerSelection(ui, layer, among);
    _publishRowSelection();
    _publishLaneKeys();
    if (_graph) setState(() {});
  }

  /// The click rules themselves, so [_selectLayer] can say what happens after
  /// them without a closure around every early return.
  void _aimLayerSelection(
      LumitUiState ui, LayerReference? layer, List<BridgeLayerEntry> among) {
    if (ui.selectedLayer.value?.internallayerId != layer?.internallayerId) {
      // The one place this is decided, shared with the listener that catches a
      // selection made in the Viewer. The highlight goes with the
      // property selection it belongs to: left behind, the previous layer's
      // row stayed lit after a click on a different layer.
      _dropLayerLocalSelection();
    }
    if (layer == null) {
      ui.clearSelection();
      return;
    }
    final keys = HardwareKeyboard.instance;
    if (keys.isControlPressed || keys.isMetaPressed) {
      ui.toggleSelected(layer);
      return;
    }
    final held = ui.selectedLayer.value;
    if (keys.isShiftPressed && held != null) {
      final a = among
          .indexWhere((e) => e.layer.internallayerId == held.internallayerId);
      final b = among
          .indexWhere((e) => e.layer.internallayerId == layer.internallayerId);
      if (a >= 0 && b >= 0) {
        // The clicked layer stays the primary — it is the one just asked for,
        // and everything that acts on one layer acts on that.
        ui.setSelection([
          layer,
          for (var i = a < b ? a : b; i <= (a < b ? b : a); i++)
            if (i != b) among[i].layer,
        ]);
        return;
      }
    }
    ui.setSelection([layer]);
  }

  void _refreshAudio(List<BridgeLayerEntry> layers) {
    for (final entry in layers) {
      final id = entry.layer.internallayerId.toString();
      if (_hasAudio.containsKey(id)) continue;
      // Claim the slot first, so a rebuild mid-probe does not probe twice.
      _hasAudio[id] = false;
      // Asked here, beside the audio question, and never from a build: it is
      // synchronous across the seam, so a build asking it would probe on the
      // UI thread. The answer decides whether the row draws a visibility
      // switch at all, so it is wanted for every layer, not only footage.
      _hasPicture[id] = entry.layer.hasPicture();
      entry.layer.hasAudio().then((has) {
        if (!mounted || _hasAudio[id] == has) return;
        setState(() {
          _hasAudio[id] = has;
          // A layer with sound has a Volume scalar to fetch, and the document
          // has not moved: forget the revision so the next build reads it.
          _boundsRevision = null;
        });
      });
    }
  }

  /// A relink can bring a missing clip's sound and picture back, or change
  /// how long its footage runs, so those are asked again.
  void _onItemsChanged(ScopedChange event) {
    if (!event.items || !mounted) return;
    setState(() {
      _hasAudio.removeWhere((_, has) => !has);
      _footageFrames.clear();
      _boundsRevision = null;
    });
  }

  String _search = '';

  /// The shy filter (docs/07 §4.2): while on, layers whose shy switch is set
  /// disappear from the list — not from the picture; shy never renders.
  bool _hideShy = false;

  /// Whether the Sound mix row's twirl is down, so a mixed comp's Audio
  /// layers stand in the stack for a look. Shut to begin with and forgotten
  /// by the next mount: what folds them is the comp's own mark, and this is
  /// only a peek behind it.
  bool _mixPeek = false;

  /// Whether the comp has been mixed (docs/09 §1) - read once per revision
  /// beside the master fader. The Audio timeline writes it the first time it
  /// shows a comp; the row and the fold follow it and nothing else.
  bool _soundMix = false;

  /// Whether the last build drew the Sound mix row, so a scroll's peaks
  /// refresh knows to ask for the mix's window too.
  bool _mixRowShown = false;

  /// The comp mix's peaks over the lanes' window, what they were fetched for,
  /// and how many times an empty answer has been asked again - the Sound
  /// mix row's own copy of the layer lanes' bargain. An empty answer means
  /// the engine is still preparing the mix, so the row asks again shortly;
  /// a machine with no sound device answers empty forever, so it stops
  /// asking after a few tries until the window or the document moves.
  BridgeAudioPeaks? _mixPeaks;
  String? _mixPeakKey;
  int _mixAsks = 0;

  /// Which key that count belongs to. The ask-again drops [_mixPeakKey] to
  /// come back through the fetch, so the count is held here instead: against
  /// the key alone it would clear itself on every retry and never bite.
  String? _mixAskKey;

  Timer? _mixRetry;

  /// The master fader in dB, read once per document revision beside the
  /// bounds, so the Sound mix row's well costs no bridge call in a build.
  double _masterDb = 0;

  /// The master fader's value while it is being scrubbed, so the number
  /// follows the hand and the write still lands once, on release.
  double? _masterDrag;

  /// The outline's column groups in their current order. Dragging a header
  /// group reorders them as a unit. The order, the widths and the hidden
  /// groups are kept in the workspace store and come back on the next launch
  /// ([_saveColumns]).
  List<TimelineGroup> _groupOrder = [...defaultGroupOrder];

  Map<TimelineGroup, double> _groupWidths = {...defaultGroupWidths};

  /// The column groups the bottom bar has switched **off** (§12A.1),
  /// so the outline pares down to names and bars when the columns are not in
  /// use. Kept with the order and the widths. The identity group is
  /// never in here: names and bars are what "pared down" means, and a table
  /// with no first column is a table of nothing.
  final Set<TimelineGroup> _hiddenGroups = <TimelineGroup>{};

  void _saveColumns() => _ui?.workspace.setTimelineColumns(
      columnsToJson(_groupOrder, _groupWidths, _hiddenGroups));

  /// The groups a bottom-bar toggle offers, in the order the bar shows them.
  /// Each toggle hides the columns its own word names: Modes is the render
  /// cluster, Compose is the matte and the blend, and Parent is the parent
  /// picker. Switches has no toggle, so the eye and the lock are always there.
  static const List<TimelineGroup> _toggleableGroups = [
    TimelineGroup.render,
    TimelineGroup.compose,
    TimelineGroup.parent,
  ];

  void _toggleGroup(TimelineGroup group) => setState(() {
        if (!_hiddenGroups.remove(group)) _hiddenGroups.add(group);
        _saveColumns();
      });

  Future<void> _showColumnMenu(Offset position) async {
    final timings = _ui?.renderTimings;
    final fold = _foldRows();
    final picked = await showMenuAt<String>(
      context: context,
      position: position,
      width: 240,
      rows: (close) => [
        ...timelineFoldRows(fold, () => close(null)),
        const MenuDivider(),
        for (final group in _toggleableGroups)
          MenuRow(
            key: ValueKey<String>('tl-column-menu-${group.name}'),
            onPressed: () => close(group.name),
            child: MenuLabel(columnGroupLabel(group),
                ticked: !_hiddenGroups.contains(group)),
          ),
        if (timings != null) ...[
          const MenuDivider(),
          MenuRow(
            key: const ValueKey('tl-column-menu-timings'),
            onPressed: () => close(TimelineGroup.timings.name),
            child: MenuLabel(l10n.timeColumn, ticked: timings.measuring),
          ),
        ],
      ],
    );
    if (picked == null || !mounted) return;
    final group = TimelineGroup.values.byName(picked);
    if (group == TimelineGroup.timings) {
      timings?.setMeasuring(!timings.measuring);
    } else {
      _toggleGroup(group);
    }
  }

  /// The width a seam drag is currently showing, or null when no seam is being
  /// dragged (T4). **The outline follows the hand**: the rows redraw at this
  /// width as the drag moves — which is what "the Layers column updates live"
  /// asks for, and what makes a switch column's hide ladder legible, since the
  /// cells going away are the whole of what the drag does.
  ///
  /// A notifier rather than `setState` because only the outline half depends on
  /// a column width. The panel's own rebuild — every lane, every bar, every
  /// waveform — is what made this drag lag when it was tried before, and none
  /// of that is left of the seam.
  final ValueNotifier<MapEntry<TimelineGroup, double>?> _liveResize =
      ValueNotifier(null);

  /// Where a seam drag of [delta] would put [group]: never past what its cells
  /// need or can use, and settled on the nearest whole cell or on the width it
  /// shipped at ([snapGroupWidth]).
  double _resizedWidth(TimelineGroup group, double delta) =>
      snapGroupWidth(group, (_groupWidths[group] ?? 0) + delta);

  /// Widen (or narrow) one group — and not at all for a fixed-width group (the
  /// render-time readout, sized for its own number).
  void _resizeGroup(TimelineGroup group, double delta) => setState(() {
        _liveResize.value = null;
        if (groupIsFixedWidth(group)) return;
        _groupWidths = {..._groupWidths, group: _resizedWidth(group, delta)};
        _saveColumns();
      });

  /// The same width, mid-drag: published for the outline to draw and not
  /// written to [_groupWidths] until the hand lets go, so a cancelled drag
  /// leaves the column where it was.
  void _liveResizeGroup(TimelineGroup group, double? delta) =>
      _liveResize.value = delta == null || groupIsFixedWidth(group)
          ? null
          : MapEntry(group, _resizedWidth(group, delta));

  /// The drawn widths with a seam drag's live width in place of the stored
  /// one. The matte toggles' room is added back the same way the build adds
  /// it, so a dragged compose column keeps its two pickers in step.
  Map<TimelineGroup, double> _liveWidths(Map<TimelineGroup, double> widths,
          MapEntry<TimelineGroup, double>? live, bool matteToggles) =>
      live == null || !widths.containsKey(live.key)
          ? widths
          : {
              ...widths,
              live.key: live.value +
                  (live.key == TimelineGroup.compose && matteToggles
                      ? matteToggleWidth
                      : 0),
            };

  /// The layer whose fold-out was last touched — drawn a shade dimmer than
  /// the selected layer, so "which layer do these rows belong to" has an
  /// answer at a glance without stealing the selection.
  String? _highlighted;

  /// The selected properties, as fold paths (`<layer>/effects/<fx>/<param>`),
  /// in selection order — clicking a property's name selects it, Ctrl+click
  /// toggles it, Shift+click extends the range, across layers (docs/07 §4.3,
  /// §5). Each is a coloured curve in the graph editor.
  final List<String> _selectedProperties = [];

  /// The same two answers, published for the rows to listen to
  /// ([TimelineSelection]). Kept beside the fields rather than replacing them
  /// because every rule in this panel reads and edits the list in place; this
  /// is the snapshot the outline watches, and it is what makes a click repaint
  /// the rows whose selectedness changed instead of the whole Timeline.
  final ValueNotifier<TimelineSelection> _rowSelection =
      ValueNotifier(const TimelineSelection());

  late final ShareState _share;

  Map<String, List<Color>> _colourOfChannels(List<GraphChannel> channels) {
    final t = ThemeScope.of(context).theme;
    final out = <String, List<Color>>{};
    for (final channel in channels) {
      (out[channel.path] ??= [])
          .add(t.curve[channel.colourIndex % t.curve.length]);
    }
    return out;
  }

  /// Tell the others in a shared project which keyframes this person has
  /// selected, in whichever view is showing. Always as the lanes name them,
  /// `path#index`, so the other end can mark them in either view. Nothing is
  /// gathered when the project is not shared.
  void _shareKeys() {
    if (!_share.active) return;
    if (!_graph) {
      _share.keys(Set<String>.of(_laneKeySelection));
      return;
    }
    final pathOf = {for (final c in _channelsNow()) c.id: c.path};
    _share.keys({
      for (final id in _graphKeySelection)
        if (id.lastIndexOf('#') case final hash when hash > 0)
          if (pathOf[id.substring(0, hash)] case final path?)
            '$path${id.substring(hash)}',
    });
  }

  /// The keyframes the others have selected, as the graph names its own:
  /// `channelId#index`, with the colour of whoever holds each. A key on a
  /// lane stands for every axis of its row, so it rings each of them. Empty,
  /// and nothing walked, when the project is not shared.
  Map<String, List<int>> _otherGraphKeys(List<GraphChannel> channels) {
    if (!_share.active) return const {};
    final out = <String, List<int>>{};
    for (final person in _share.inComp(_ui?.selectedComp)) {
      for (final id in person.keys) {
        final hash = id.lastIndexOf('#');
        if (hash <= 0) continue;
        final path = id.substring(0, hash);
        final index = int.tryParse(id.substring(hash + 1));
        if (index == null) continue;
        for (final channel in channels) {
          if (channel.path != path) continue;
          if (channel.ownKeyIndex(index) case final own?) {
            (out['${channel.id}#$own'] ??= []).add(person.colour);
          }
        }
      }
    }
    return out;
  }

  /// Someone in the shared project came, went or selected something else.
  /// The rows follow by themselves. The graph is drawn by the panel, so with
  /// it showing the panel is what redraws.
  void _onRoster() {
    _publishRowSelection();
    if (!mounted) return;
    if (_graph || _sharing != _share.active) {
      setState(() => _sharing = _share.active);
    }
  }

  /// Whether the project was shared the last time anyone was heard from,
  /// which is what puts the others' marks in the lanes and takes them out.
  bool _sharing = false;

  /// Hand the rows the selection as it now stands. Silent when nothing they
  /// draw has changed, so a publish that says the same thing costs no repaint.
  void _publishRowSelection([Map<String, List<Color>>? colours]) {
    // Whatever changed the rows may have emptied the graph's key selection
    // with them. Not when a build is what asks, which hands its colours in:
    // nothing is sent to anyone from a build.
    if (colours == null) _shareKeys();
    final others = _share.inHand(_ui?.selectedComp);
    final next = TimelineSelection(
      // The shell's list as the rows read it: strings, because that is
      // what a block is keyed by on both sides of the table.
      layers: {
        for (final layer in _ui?.selectedLayers.value ?? const [])
          layer.internallayerId.toString(),
      },
      properties: List<String>.unmodifiable(_selectedProperties),
      highlighted: _highlighted,
      colours: colours ?? _colourOfChannels(_channelsNow()),
      others: others,
    );
    final held = _rowSelection.value;
    if (held.highlighted == next.highlighted &&
        setEquals(held.layers, next.layers) &&
        listEquals(held.properties, next.properties) &&
        _sameColours(held.colours, next.colours) &&
        _sameColours(held.others, next.others)) {
      return;
    }
    _rowSelection.value = next;
  }

  static bool _sameColours<T>(Map<String, List<T>> a, Map<String, List<T>> b) {
    if (a.length != b.length) return false;
    for (final entry in a.entries) {
      if (!listEquals(entry.value, b[entry.key])) return false;
    }
    return true;
  }

  /// The graph editor's selected keyframes, as `channelId#index` — owned here
  /// so the bottom bar's buttons and the shortcuts act on the same set.
  final Set<String> _graphKeySelection = {};

  /// The Sequence layers whose view is open, and how tall each one's graph
  /// is, kept on the UI state so a remount (a change of look) keeps them.
  Set<String> get _sequenceOpen => _ui!.sequenceOpen;
  Map<String, double> get _sequenceGraph => _ui!.sequenceGraph;

  Map<String, double> get _sequenceExtra {
    final sequences = {
      for (final entry in _ui!.model.heldLayers)
        if (hasTimelineClips(entry))
          entry.layer.internallayerId.toString(): entry,
    };
    final theme = ThemeScope.of(context).theme;
    final captions = captionRowHeight(theme);
    return {
      for (final id in _sequenceOpen)
        if (_captions.has(id))
          id: captions
        else if (sequences[id] case final entry?)
          id: sequenceClipExtraHeight(entry) + (_sequenceGraph[id] ?? 0),
    };
  }

  CaptionTracks get _captions => _ui!.captionTracks;

  /// Captions read again: a layer may have become a caption layer, or its
  /// marks moved. After the frame when the read came in mid-build.
  void _onCaptions() {
    if (!mounted) return;
    if (SchedulerBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) setState(() {});
      });
      return;
    }
    setState(() {});
  }

  /// Where each open sequence view sits down the table, as (top, bottom) in
  /// the rows' own coordinates — what the row seams skip over, so an open view
  /// reads as one cell rather than six ruled rows.
  List<(double, double)> _sequenceBlanks(List<LayerRow> rows) {
    final out = <(double, double)>[];
    var y = 0.0;
    for (final row in rows) {
      final extra = row.sequenceExtra;
      if (extra != null && extra > 0) {
        out.add((y + row.rowHeight, y + row.rowHeight + extra));
      }
      y += row.height;
    }
    return out;
  }

  /// What a double-click on a layer opens: a Sequence layer's view,
  /// in place, or the comp a Precomp draws — fronted the way the outline's
  /// name, the Project panel and the Hierarchy already front it. The lane
  /// bar reaches here too (owner, 2026-08-31: "if I double click a precomp
  /// in the lane area, please can it open the precomp"). Any other kind is
  /// left alone until it has a window of its own to open.
  void _openLayerView(BridgeLayerEntry entry) {
    if (entry.info.kind == BridgeLayerKind.precomp) {
      final ItemReference? source;
      try {
        source = entry.layer.getSourceItem();
      } catch (_) {
        // A layer that has gone: nothing to open, and never a crash.
        return;
      }
      if (source is! ItemReference_Composition) return;
      Provider.of<LumitUiState>(context, listen: false)
          .openNestedComp(entry.layer, source.field0);
      return;
    }
    final id = entry.layer.internallayerId.toString();
    if (!hasTimelineClips(entry) && !_captions.has(id)) {
      return;
    }
    setState(() {
      if (!_sequenceOpen.remove(id)) _sequenceOpen.add(id);
    });
  }

  GraphLens _graphLens = GraphLens.value;

  /// Auto-fit: the graph frames its curves vertically by itself; toggled off,
  /// the wheel pans and `Alt`+wheel zooms the value axis (docs/07 §5.3).
  bool _graphAutoFit = true;

  /// Break handles: a handle drag in the graph moves its own side only.
  bool _graphBreakHandles = false;

  GraphScope _graphScope = GraphScope.selected;

  /// Whether the graph last showed a selected layer's curves because nothing
  /// was picked ([_shownChannels]). A key clicked there then picks nothing:
  /// picking its property ended the fallback, and the layer's other curves
  /// went from the graph the moment one of their neighbours' keys was taken.
  bool _graphLayerFallback = false;

  final GlobalKey<GraphEditorFrbState> _graphPane = GlobalKey();

  /// The property rows currently on screen, in display order — what a
  /// Shift+click range runs along. Rebuilt by every build.
  List<String> _visiblePropertyPaths = const [];

  Map<String, int> _visibleKeyCounts = const {};

  /// Every lane key id belonging to [path] — `path#0`, `path#1`, and so on.
  ///
  /// A row's keys are numbered by their place in the row's own list, which is
  /// the same numbering the marquee, the lanes and the block tools all use, so
  /// a selection made from a name and one made from a box are the same thing.
  Set<String> _keysOfProperty(String path) => {
        for (var i = 0; i < (_visibleKeyCounts[path] ?? 0); i++) '$path#$i',
      };

  /// Select [path] by click: plain replaces, Ctrl toggles, Shift extends from
  /// the last selected along the visible rows. Marks its layer either way.
  ///
  /// **A property's name is its row's "select all"**: picking a row picks its
  /// keyframes too, so the block box, the Ease popover and the F9 family act on
  /// the row that was just clicked without the user drawing a box round diamonds
  /// they can already see are all of them. Each of the three click rules carries
  /// its keys the same way it carries its rows — Ctrl toggles the row's keys in
  /// and out of the standing selection, Shift takes the keys of every row the
  /// run passes over.
  ///
  /// The stopwatch and the value well are not this gesture: they animate and
  /// they edit, and neither re-aims the selection.
  /// **Published, not `setState`.** A click on a name lights a row and fills
  /// that row's diamonds, and nothing else on screen can say anything about
  /// either — so the two halves of the table listen for their own share and
  /// redraw that (measured: 1144 widgets down to a fraction of it). Graph view
  /// is the exception, as it is for an effect picked over in the Effect
  /// controls panel: the picked properties *are* its curves, so it has a new
  /// picture to draw.
  void _selectProperty(String path) {
    final keys = HardwareKeyboard.instance;
    if (keys.isControlPressed || keys.isMetaPressed) {
      if (_selectedProperties.remove(path)) {
        _laneKeySelection.removeAll(_keysOfProperty(path));
      } else {
        _selectedProperties.add(path);
        _laneKeySelection.addAll(_keysOfProperty(path));
      }
    } else if (keys.isShiftPressed && _selectedProperties.isNotEmpty) {
      final a = _visiblePropertyPaths.indexOf(_selectedProperties.last);
      final b = _visiblePropertyPaths.indexOf(path);
      if (a < 0 || b < 0) {
        if (!_selectedProperties.contains(path)) {
          _selectedProperties.add(path);
        }
        _laneKeySelection.addAll(_keysOfProperty(path));
      } else {
        for (var i = a < b ? a : b; i <= (a < b ? b : a); i++) {
          if (!_selectedProperties.contains(_visiblePropertyPaths[i])) {
            _selectedProperties.add(_visiblePropertyPaths[i]);
          }
          _laneKeySelection.addAll(_keysOfProperty(_visiblePropertyPaths[i]));
        }
      }
    } else {
      _selectedProperties
        ..clear()
        ..add(path);
      _laneKeySelection
        ..clear()
        ..addAll(_keysOfProperty(path));
    }
    _graphKeySelection.clear();
    _highlighted = layerIdOfPath(path) ?? _highlighted;
    _openRetimeInItsDefaultLens(path);
    _publishEffectSelection();
    _publishPropertySelection();
    _publishRowSelection();
    _publishLaneKeys();
    if (_graph) setState(() {});
    _publishPickedPart();
  }

  /// The other direction: an effect picked in the Effect controls panel lights
  /// its row here. A no-op when the selection is already what this
  /// panel published, which is what keeps the two from bouncing.
  void _onEffectSelectionChanged() {
    if (!mounted) return;
    final ui = _ui!;
    final owner = ui.selectedEffectTarget?.path;
    final wanted = owner == null
        ? const <String>[]
        : [for (final id in ui.selectedEffects.value) effectPath(owner, '$id')];
    final held = [
      for (final path in _selectedProperties)
        if (effectIdOfPath(path) != null) path,
    ];
    if (held.length == wanted.length &&
        List.generate(held.length, (i) => held[i] == wanted[i])
            .every((same) => same)) {
      return;
    }
    _selectedProperties
      ..clear()
      ..addAll(wanted);
    _graphKeySelection.clear();
    if (owner != null) _highlighted = ui.selectedEffectTarget?.layer.internallayerId.toString();
    // **Published, not `setState`.** An effect picked over in the Effect
    // controls panel changes which rows are lit and nothing else, so the rows
    // whose lighting changed are what redraws (measured: 858 widgets down to a
    // handful). Graph view is the exception — the picked properties *are* its
    // curves, so it has a new picture to draw.
    _publishRowSelection();
    if (_graph) setState(() {});
  }

  /// Hand the effect headings among the selected rows to the shell, so
  /// Copy — and the Effect controls panel, which lights the same effects —
  /// sees what was picked here.
  ///
  /// Derived from the row selection rather than kept beside it: the Timeline
  /// has one idea of what is selected, and an effect heading is a row in it.
  /// Rows on more than one layer resolve to the first layer with an effect
  /// picked, because a `.lumfx` document is one layer's stack.
  /// Tell the rest of the shell which property rows are picked, so the
  /// Viewer can outline the layer they belong to and show the points of a mask
  /// whose Path row is among them.
  void _publishPropertySelection() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    ui.selectedProperties.value =
        List<String>.unmodifiable(_selectedProperties);
  }

  void _followArtworkProperty() {
    final ui = _ui!;
    final paths = ui.selectedProperties.value;
    if ((!paths.any((path) => artworkClipIdOf(path) != null) &&
            !_selectedProperties.any((path) => artworkClipIdOf(path) != null)) ||
        listEquals(_selectedProperties, paths)) {
      return;
    }
    _selectedProperties
      ..clear()
      ..addAll(paths);
    _graphKeySelection.clear();
    _publishRowSelection();
    _publishLaneKeys();
    if (_graph) setState(() {});
  }

  void _followArtworkClip() {
    final picked = _ui?.cutClip.value?.clip.toString();
    final count = _selectedProperties.length;
    _selectedProperties.removeWhere((path) {
      final id = artworkClipIdOf(path);
      return id != null && id != picked;
    });
    if (_selectedProperties.length == count) return;
    _graphKeySelection.clear();
    _publishPropertySelection();
    _publishRowSelection();
    _publishLaneKeys();
    if (_graph) setState(() {});
  }

  /// The Viewer asking for a row to be picked — a mask path it has just
  /// dragged, whose keyframe moved and whose row should therefore be the one
  /// showing.
  void _onSelectPropertyRequested() {
    if (!mounted) return;
    final cutRequest = widget.cutLanes != null && _ui?.cutCurveRequest.value != null;
    final path = cutRequest ? _ui?.cutCurveRequest.value : _ui?.selectPropertyRequest.value;
    if (path == null) return;
    if (cutRequest) {
      _ui!.cutCurveRequest.value = null;
    } else {
      _ui!.selectPropertyRequest.value = null;
    }
    if (cutRequest || _ui!.selectPropertyShowsGraph) {
      _ui!.selectPropertyShowsGraph = false;
      if (!_graph) _setMode(TimelineMode.graph);
      final parts = path.split('/');
      setState(() {
        final pick = _ui!.cutClip.value;
        if (path.startsWith('c:') && pick != null && widget.cutLanes == null) {
          _sequenceOpen.add(pick.layer.internallayerId.toString());
        }
        if (widget.cutLanes != null && parts.elementAtOrNull(1) == 'transform') {
          _setOpen(effectsPath(parts.first), true);
        }
        for (var i = 1; i < parts.length; i++) {
          _setOpen(parts.sublist(0, i).join('/'), true);
        }
        _foldToShow = path;
      });
    }
    if (_selectedProperties.length == 1 && _selectedProperties.first == path) {
      return;
    }
    _selectedProperties
      ..clear()
      ..add(path);
    _graphKeySelection.clear();
    _highlighted = layerIdOfPath(path) ?? _highlighted;
    _publishPropertySelection();
    // Published, not `setState`, for the same reason [_selectOnEdit] is: a row
    // arriving lit is two rows' shading, not a new panel.
    _publishRowSelection();
    if (_graph) setState(() {});
  }

  void _publishEffectSelection() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    String? layerId;
    final picked = <UuidValue>[];
    for (final path in _selectedProperties) {
      final effect = effectIdOfPath(path);
      if (effect == null) continue;
      final owner = layerIdOfPath(path)!;
      layerId ??= owner;
      if (owner == layerId) picked.add(UuidValue.fromString(effect));
    }
    if (layerId == null) {
      ui.clearEffectSelection();
      return;
    }
    final openOwner = widget.cutLanes == null ? null : _cutRows.ownerOf(layerId);
    final owner = openOwner == null ? null : ui.model.byId(UuidValue.fromString(openOwner), placement: true);
    final clip = owner == null ? ui.cutClip.value
        : (layer: owner.layer, clip: UuidValue.fromString(layerId.substring(2)));
    if (clip != null && layerId == clipFoldPrefix(clip.clip)) {
      final entry = ui.model.byId(clip.layer.internallayerId, placement: true);
      final stack = entry?.info.clips.where((c) => c.id == clip.clip).firstOrNull?.effects;
      ui.setEffectSelection(clip.layer,
          [for (final fx in stack ?? const <BridgeEffectInstanceInfo>[]) if (picked.contains(fx.id)) fx.id],
          clip: clip.clip);
      return;
    }
    for (final entry in _lastLayers) {
      if (entry.layer.internallayerId.toString() != layerId) continue;
      // Stack order, not click order: the same rule the engine's copy follows.
      final stack = [for (final e in entry.info.effects) e.id];
      ui.setEffectSelection(
        entry.layer,
        [
          for (final id in stack)
            if (picked.contains(id)) id
        ],
      );
      return;
    }
    ui.clearEffectSelection();
  }

  /// Opening a **Retime** row lands in the lens the user asked for:
  /// with *Retime opens to Speed* on, the speed view — which in that mode
  /// is the Vegas envelope.
  ///
  /// Only on the way *in*, and only for a Retime: switching lens by hand
  /// afterwards must stick, and selecting Position must not drag the Retime
  /// preference onto it. Turn the preference off, reopen the row, and the Time
  /// view is back — which is the point of it being a preference, not a mode.
  void _openRetimeInItsDefaultLens(String path) {
    if (!_vegas(context)) return;
    final owner = layerIdOfPath(path);
    if (owner == null || path != retimePath(owner)) return;
    _graphLens = GraphLens.speed;
    _publishEasingClaim();
  }

  /// Settings ▸ Interface ▸ Editing ▸ *Video arrives as a Sequence layer*.
  /// Forwarded to the engine, which decides whether this particular media is
  /// something to cut.
  bool _videoAsSequence(BuildContext context) =>
      Provider.of<LumitUiState>(context, listen: false)
          .workspace
          .interface
          .videoAsSequenceLayer;

  /// Settings ▸ Interface ▸ Editing ▸ *Retime opens to Speed*, which the
  /// Retiming workspace has on whatever the setting says.
  bool _vegas(BuildContext context) =>
      _retiming ||
      Provider.of<LumitUiState>(context, listen: false)
          .workspace
          .interface
          .retimeOpensToSpeed;

  /// Editing a value or keying a property selects it too (docs/07 §4.3) —
  /// quietly: an already-selected property stays where it is in the order.
  ///
  /// Published rather than `setState` for the same reason [_selectProperty] is,
  /// and it matters here as much: a plain click on a property's name *is* this
  /// gesture first — the press picks the row before the tap does — so
  /// leaving it a panel-wide redraw would have left the click costing one
  /// anyway.
  ///
  /// In the layer view a press on a row with picked keys narrows everything to
  /// that row, so a value edit there moves those keys and no others.
  void _selectOnEdit(String path) {
    if (!_graph && _keysPickedOn(path).isNotEmpty) {
      _laneKeySelection.removeWhere((id) => !id.startsWith('$path#'));
      _publishLaneKeys();
      if (_selectedProperties.any((p) => p != path)) {
        _selectedProperties.clear();
      }
    }
    if (_selectedProperties.contains(path)) return;
    _selectedProperties
      ..clear()
      ..add(path);
    _graphKeySelection.clear();
    _highlighted = layerIdOfPath(path) ?? _highlighted;
    _publishPropertySelection();
    _publishRowSelection();
    if (_graph) setState(() {});
  }

  /// The keys picked on [path]'s row, by index, in whichever view is up. A
  /// graph key on either axis of a row counts for the row, as a lane key does.
  /// A Text layer's animators moved, renamed or taken out (or one of their
  /// selectors): the keys picked on their rows go with them, and those of an
  /// animator that is gone are let go.
  void _onAnimatorsMoved() {
    final note = animatorsMovedNote.value;
    if (note == null || !mounted) return;
    for (final picked in [_laneKeySelection, _graphKeySelection]) {
      final kept = {
        for (final id in picked)
          if (note.timelineKey(id) case final m?) m,
      };
      picked
        ..clear()
        ..addAll(kept);
    }
    setState(() {});
  }

  Set<int> _keysPickedOn(String path) {
    final channels = _channelsFor(context.read<LumitUiState>(), [path]);
    // An index means the same key on each axis only while they are keyed
    // together. Apart, a value edit is the ordinary edit at the playhead.
    if (channels.any((c) =>
        c.scalar is BridgeScalar_Keyframed &&
        c.rowKeys != null &&
        c.rowKeys!.length != c.keys.length)) {
      return const {};
    }
    final rows = _graph ? {for (final c in channels) c.id} : {path};
    return {
      for (final id in _graph ? _graphKeySelection : _laneKeySelection)
        if (id.lastIndexOf('#') case final hash
            when hash > 0 && rows.contains(id.substring(0, hash)))
          if (int.tryParse(id.substring(hash + 1)) case final i?) i,
    };
  }

  /// Which of the two views is up (§12A.1).
  ///
  /// One field rather than a flag per mode: two booleans can say "both at
  /// once", and a state that cannot be drawn is a state that will one day be
  /// reached. The graph editor replaces the layer area rather than sitting
  /// beside it — it wants the same width, and a curve squeezed into half a
  /// panel is not a curve you can shape.
  TimelineMode _mode = TimelineMode.layers;

  bool get _graph => _mode == TimelineMode.graph;

  /// Switch views. The easing claim follows, because which panel owns the
  /// selected keys' easing depends on which view is up.
  void _setMode(TimelineMode mode) {
    // The other view has a key selection of its own, which is now the one
    // the others in a shared project should see.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _shareKeys();
    });
    if (mode == _mode) return;
    if (widget.cutLanes != null) _cutRows.transferWindow(mode);
    setState(() => _mode = mode);
    _publishEasingClaim();
    // The lanes come back from the graph built fresh at the top, so put them
    // level with the outline, which kept its place.
    if (mode == TimelineMode.layers) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _followScroll(_vOutline, _vLane);
      });
    }
  }

  /// Whether the razor is armed — which is now the *toolbar's* answer:
  /// the Razor tool (`C`) and this panel's own menu item are two doors into one
  /// state, because two razors that could disagree is one razor too many. The
  /// menu item arms and disarms the tool.
  bool _razorArmed(LumitUiState ui) => ui.tools.tool.group == ToolGroup.razor;

  void _toggleRazor(LumitUiState ui) => _razorArmed(ui)
      ? ui.tools.select(ToolMode.select)
      : ui.tools.select(ToolMode.razor);

  /// The toolbar's state, subscribed to once.
  ///
  /// The armed tool lives on its own notifier beside the rest of the shell's UI
  /// state, so watching `LumitUiState` does not hear about it: without this the
  /// lanes kept whatever the razor was when the panel last drew, and arming it
  /// from the toolbar — or from this panel's own menu — changed nothing until
  /// something else happened to rebuild.
  ToolsState? _boundTools;

  void _onToolChanged() {
    if (mounted) setState(() {});
  }

  void _bindTools(LumitUiState ui) {
    if (identical(_boundTools, ui.tools)) return;
    _boundTools?.removeListener(_onToolChanged);
    _boundTools = ui.tools..addListener(_onToolChanged);
  }

  /// Cut at [frame]: the layer that was clicked, or — with Shift — every layer
  /// that spans that moment (docs/07 §4.4).
  void _razorCutAt(
    LumitUiState ui,
    BridgeLayerEntry? clicked,
    int frame,
    VoidCallback onChanged,
  ) {
    final keys = HardwareKeyboard.instance;
    final comp = ui.selectedComp;
    if (comp != null && clicked != null && hasTimelineClips(clicked) &&
        !keys.isShiftPressed) {
      try {
        final result = comp.cutRazor(
          layers: [clicked.layer],
          atFrame: frame,
          linked: ui.cutLinked.value && !keys.isAltPressed,
        );
        if (result == BridgeCutResult.done) onChanged();
      } catch (_) {
      }
      return;
    }
    final targets = razorTargets(
      ui.model.layers,
      frame,
      clicked: clicked,
      allLayers: keys.isShiftPressed,
    );
    final made = razorCut(targets, frame);
    if (!made.cut) return;
    // The half after the cut is the one you go on working with, so the cut
    // hands the selection to it.
    if (made.halves.isNotEmpty) ui.setSelection(made.halves);
    onChanged();
  }

  /// `Ctrl+Shift+D`: cut every selected layer at the playhead (docs/07 §4.4).
  ///
  /// A command, not a tool — it does not care which tool is armed, and it cuts
  /// where the playhead is rather than where the pointer is. The rules are the
  /// razor's, and they are read from the razor rather than written a second
  /// time: [razorTargets] says what a cut at that frame can land on (strictly
  /// inside the layer), [razorCut] makes it, and a cut the engine refuses is
  /// silence.

  /// `[` and `]`: move the selected layers so that end lands on the playhead;
  /// with `Alt`, trim that end to it instead (docs/07 §4.4).
  ///
  /// A move carries the layer's content with it and a trim does not, and
  /// neither may run past the source or turn a bar inside out. Those are the
  /// bar drag's rules, so they are read from the bar drag's own clamp rather
  /// than written a second time here — a key and a drag that disagreed about
  /// where a layer may end would be two different edits wearing one name.
  bool _moveOrTrimSelection(LumitUiState ui, String action) {
    final comp = ui.selectedComp;
    final selected = ui.selectedLayerIds;
    if (comp == null || selected.isEmpty) return false;

    final grab = switch (action) {
      'layer.trim.in' => BarGrab.trimIn,
      'layer.trim.out' => BarGrab.trimOut,
      _ => BarGrab.move,
    };
    final atIn = action == 'layer.move.in' || action == 'layer.trim.in';
    final frame = ui.playheadFrame.value;
    final (fpsNum, fpsDen) = ui.model.fpsExact;

    var changed = false;
    for (final entry in ui.model.layers) {
      if (!selected.contains(entry.layer.internallayerId)) continue;
      final span = entry.info.span;
      final inFrame = frameOfTime(span.inPoint, fpsNum, fpsDen);
      final outFrame = frameOfTime(span.outPoint, fpsNum, fpsDen);
      final delta = clampBarDelta(
        grab: grab,
        // The out point is the frame after the last one shown, so the end
        // lands a frame past the playhead and keeps the playhead's frame, as
        // After Effects does.
        delta: atIn ? frame - inFrame : frame + 1 - outFrame,
        inFrame: inFrame,
        outFrame: outFrame,
        bounds: _barBounds[entry.layer.internallayerId.toString()] ??
            BarBounds.free,
      );
      if (delta == 0) continue;
      final newIn = inFrame + (grab == BarGrab.trimOut ? 0 : delta);
      final newOut = outFrame + (grab == BarGrab.trimIn ? 0 : delta);
      if (newOut <= newIn) continue;
      entry.layer.setSpan(
        span: BridgeSpan(
          inPoint: comp.timeOfFrame(frame: newIn),
          outPoint: comp.timeOfFrame(frame: newOut),
          // Moving carries the content with the bar, so time zero travels too.
          startOffset: grab == BarGrab.move
              ? comp.timeOfFrame(
                  frame: frameOfTime(span.startOffset, fpsNum, fpsDen) + delta)
              : span.startOffset,
        ),
      );
      changed = true;
    }
    if (changed) ui.model.refresh();
    return changed;
  }

  /// One reveal key: the selected layers open showing exactly what the key
  /// names, and pressing it again shuts them (docs/07 §4.3).
  ///
  /// AE's `P`, `S`, `R`, `T`, `A`, `E`, `M` and `Shift+L`. `U` is not one of
  /// these — it asks the engine what qualifies and has its own cycle
  /// ([_revealTap]); these know their row up front. `R` on a 3D layer reveals
  /// all three rotation rows, because the engine lists them as three groups.
  bool _reveal(LumitUiState ui, String action) {
    if (_cutRows.hasPickedClips &&
        (revealTransformAxis(action) != null ||
            action == 'reveal.effects' ||
            action == 'reveal.masks')) {
      setState(() => _cutRows.revealNamedClips(action));
      return true;
    }
    final selected = ui.selectedLayerIds;
    if (selected.isEmpty) return false;
    setState(() {
      for (final entry in ui.model.layers) {
        if (!selected.contains(entry.layer.internallayerId)) continue;
        final id = entry.layer.internallayerId.toString();
        final wanted = _revealPaths(id, entry, action);
        // Already showing this and nothing else: the key is a toggle, so the
        // second press shuts the layer rather than reopening what is open.
        final showing = _isOpen(id) &&
            wanted.every(_open.contains) &&
            !_open.any((p) => isUnderPath(id, p) && !wanted.contains(p));
        // Every reveal starts from the layer closed, so it shows what it says
        // rather than adding to whatever the last one left open.
        _shutLayerDeep(id);
        _dropSelectionUnder(id);
        if (showing) continue;
        _setOpen(id, true);
        _open.addAll(wanted);
      }
    });
    return true;
  }

  /// The FX console has planted a key and wants its row visible: open
  /// the layer and the named row, leaving whatever else is open alone.
  void _onRevealRequested() {
    final request = _ui?.revealPropertyRequest.value;
    if (request == null || !mounted) return;
    _ui!.revealPropertyRequest.value = null;
    final (layerId, action) = request;
    setState(() {
      for (final entry in _ui!.model.layers) {
        if (entry.layer.internallayerId != layerId) continue;
        final id = layerId.toString();
        _setOpen(id, true);
        _open.addAll(_revealPaths(id, entry, action));
        if (action.startsWith('reveal.part/')) {
          final path =
              modelPartPath(id, action.substring('reveal.part/'.length));
          _selectedProperties
            ..clear()
            ..add(path);
          _foldToShow = path;
          _publishPickedPart();
        }
      }
    });
  }

  void _onRevealRowRequested() {
    final request = _ui?.revealRowRequest.value;
    if (request == null || !mounted) return;
    _ui!.revealRowRequest.value = null;
    if (request.row == null && widget.cutLanes != null) {
      _cutRows.showCutLayer?.call(request.layer);
      return;
    }
    final id = request.layer.toString();
    final row = request.row;
    setState(() {
      if (row == null) {
        _layerToShow = id;
        return;
      }
      _setOpen(id, true);
      _open.addAll(request.open);
      if (widget.cutLanes != null && request.open.contains(transformPath(id))) _open.add(effectsPath(id));
      _foldToShow = row;
    });
    if (row != null) _ui!.requestSelectProperty(row);
  }

  void _onFoldAllRequested() {
    if (!mounted) return;
    final fold = _foldRows();
    ((_ui?.foldAllExpand ?? true) ? fold.expand : fold.collapse)?.call();
  }

  void _publishPickedPart() {
    final path = _selectedProperties.lastOrNull;
    final segments = path?.split('/') ?? const <String>[];
    _ui?.pickedPart.value = segments.length >= 3 && segments[1] == 'parts'
        ? (layer: UuidValue.fromString(segments[0]), part: segments[2])
        : null;
  }

  String? _foldToShow;

  String? _layerToShow;

  void _renameInView(UuidValue layer) {
    if (!mounted) return;
    // Set afresh, so a second Rename on the same layer is heard.
    _renameRequest.value = null;
    _renameRequest.value = layer;
    setState(() => _layerToShow = layer.toString());
  }

  void _scrollToFold(List<LayerRow> rows, String path) {
    var y = 0.0;
    for (final row in rows) {
      var at = y + row.rowHeight + (row.sequenceExtra ?? 0);
      for (final fold in row.foldRows) {
        if (row.pathOf(fold) == path) {
          if (!_vOutline.hasClients) return;
          final view = _vOutline.position;
          // Enough for a part's own rows under it. A property row has none.
          final block = fold is FoldGroupRow
              ? row.rowHeight * 11
              : row.rowHeight;
          if (at >= view.pixels &&
              at + block <= view.pixels + view.viewportDimension) {
            return;
          }
          final to = (at - row.rowHeight * 2).clamp(0.0, view.maxScrollExtent);
          _vOutline.animateTo(to,
              duration: const Duration(milliseconds: 180),
              curve: Curves.easeOut);
          return;
        }
        at += row.rowHeight;
      }
      y += row.height;
    }
  }

  List<LayerRow> _shownRows = const [];

  void _scrollToLayer(String id) {
    if (!_vOutline.hasClients) return;
    var y = 0.0;
    for (final row in _shownRows) {
      if (row.id == id) {
        final top = y +
            (row.groupHeader == null
                ? 0
                : row.rowHeight * (1 + row.drawnGroupRows.length));
        final view = _vOutline.position;
        final bottom = view.pixels + view.viewportDimension;
        final to = top < view.pixels
            ? top - row.rowHeight
            : top + row.rowHeight > bottom
                ? top + row.rowHeight * 2 - view.viewportDimension
                : null;
        if (to == null) return;
        _vOutline.animateTo(to.clamp(0.0, view.maxScrollExtent),
            duration: const Duration(milliseconds: 180),
            curve: Curves.easeOut);
        return;
      }
      y += row.height;
    }
  }

  /// Which fold paths a reveal key opens under [id]. Empty means the layer's
  /// own row and nothing beneath it — what the Retime chord leaves behind, and
  /// what `E` or `M` come to on a layer with no effects or masks to show.
  List<String> _revealPaths(String id, BridgeLayerEntry entry, String action,
      {bool layerEffects = true}) {
    final axis = revealTransformAxis(action);
    if (axis != null) {
      return [
        if (layerEffects && widget.cutLanes != null) effectsPath(id),
        for (final group in transformGroups(
          threeD: entry.info.switches.threeD,
          modes: entry.info.axisModes,
          kind: entry.info.kind,
          twoNode: entry.info.camera?.twoNode ?? false,
          light: entry.info.light,
          material: entry.info.material,
        ))
          if (group.axes.first.prop.name.startsWith(axis))
            transformGroupPath(id, group),
      ];
    }
    return switch (action) {
      'reveal.effects' =>
        entry.info.effects.isEmpty && widget.cutLanes == null ? const [] : [effectsPath(id)],
      'reveal.masks' => entry.info.masks.isEmpty ? const [] : [masksPath(id)],
      'reveal.volume' || 'reveal.audio' => [audioPath(id)],
      _ when action.startsWith('reveal.part/') => switch (entry.info.modelRows) {
          final rows? =>
            modelPartReveal(id, rows, action.substring('reveal.part/'.length)),
          null => const [],
        },
      _ => const [],
    };
  }

  /// The bar drag in flight, if any — a notifier rather than panel state so
  /// only the waveform lanes redraw as the pointer moves, not the whole table.
  final ValueNotifier<BarDragPreview?> _barDrag = ValueNotifier(null);

  /// A bar is being moved or trimmed. Its layers are in this person's hand,
  /// which the others in a shared project are told.
  void _barsTravel() => sayInHand(_barDrag, [...?_barDrag.value?.layers]);

  /// What a move drag starting on a selected bar carries: every
  /// **unlocked** selected layer — a locked one sits still, the way it sits
  /// out a switch batch — and the earliest in frame among them, the wall the
  /// whole set stops at. Asked from the drag's start handler, never from a
  /// build, so it reads the selection of the moment the hand closed.
  SelectionMove _selectionMove(LumitUiState ui) {
    final picked = ui.selectedLayerIds;
    final ids = <UuidValue>[];
    final ins = <int>[];
    int? minIn;
    for (final entry in ui.model.layers) {
      if (!picked.contains(entry.layer.internallayerId)) continue;
      if (entry.info.switches.locked) continue;
      ids.add(entry.layer.internallayerId);
      final inFrame = entry.info.inFrame.toInt();
      ins.add(inFrame);
      if (minIn == null || inFrame < minIn) minIn = inFrame;
    }
    return SelectionMove(ids, ins, minIn ?? 0,
        staggerOrder: inStaggerOrder(ids, ui.workspace.staggerOrder,
            clicked: ui.selectionInClickOrder, layerOf: (id) => id));
  }

  /// The block stretch in flight, on the same terms and for the same
  /// reason: the box and every lane it crosses have to move together, and only
  /// they need to repaint while a handle is being dragged.
  final ValueNotifier<KeyStretch?> _keyStretch = ValueNotifier(null);

  /// Keyframes are travelling in the lanes, by one key's drag or by the
  /// block's. Their rows are in this person's hand, which the others in a
  /// shared project are told. A row someone else is changing does not
  /// travel: the travel is taken back as it is made, so the release finds
  /// nothing to write.
  void _keysTravel() {
    final rows = {
      for (final key in _keyStretch.value?.keys ?? const <String>{})
        key.substring(0, key.lastIndexOf('#')),
    };
    if (!rows.every(valuesInHand.value.contains) && heldByOthers(rows)) {
      _keyStretch.value = null;
      return;
    }
    sayInHand(_keyStretch, rows.toList());
  }

  final ValueNotifier<Rect?> _laneMarquee = ValueNotifier(null);

  /// The lane view's selected keyframes, as `rowId#index` (docs/07 §4.3) —
  /// what the marquee gathered. Session state, like the twirl set.
  final Set<String> _laneKeySelection = {};

  /// The same set, published for the lanes to listen to — the lane half's
  /// [_rowSelection], and there for the same reason. Kept beside the field
  /// rather than replacing it because every rule in this panel edits the set
  /// in place.
  ///
  /// What it carries is a **view onto the live set**, not a copy of it: a key
  /// drag captures the selection the instant the pointer goes down, after the
  /// press has just added the key under it, and a copy taken at the last build
  /// would be the selection as it stood before that press. So the lanes read
  /// through to the set itself, and this only says *when* to look again.
  late final ValueNotifier<Set<String>> _laneKeys =
      ValueNotifier(UnmodifiableSetView(_laneKeySelection));

  /// What was last published, so a publish that says the same thing can be
  /// told from one that does not — a view onto the live set cannot compare
  /// itself against the set it is a view of.
  Set<String> _laneKeysPublished = const {};

  /// Hand the lanes the key selection as it now stands. Silent when it says
  /// the same thing, so a publish that changes nothing costs no repaint. A
  /// fresh view each time, because a notifier holding the value it already has
  /// tells nobody anything.
  void _publishLaneKeys() {
    if (setEquals(_laneKeysPublished, _laneKeySelection)) return;
    _laneKeysPublished = Set<String>.of(_laneKeySelection);
    _laneKeys.value = UnmodifiableSetView(_laneKeySelection);
    _shareKeys();
  }

  /// The layer drag in flight, read by both halves of the table. A
  /// notifier rather than panel state: a drag slides rows, and rebuilding the
  /// whole panel per pointer move to do it would cost the table its bridge
  /// budget (docs/13).
  final LayerDragState _layerDrag = LayerDragState();

  /// The layer `Enter` has asked to rename. A notifier for the same
  /// reason the drag is one: only the row it names has anything to do, and
  /// rebuilding the whole table to tell it would be the panel's budget spent
  /// on a text field.
  final ValueNotifier<UuidValue?> _renameRequest = ValueNotifier(null);

  /// The outline's and the lanes' vertical scrolls, linked both ways so the
  /// two halves of the table stay one table; the lanes' side owns the visible
  /// scrollbar. In graph view the outline scrolls alone.
  final ScrollController _vOutline = ScrollController();
  final ScrollController _vLane = ScrollController();

  /// Bumped when layout moves the outline's scroll, such as a precomp with
  /// fewer rows pulling it back up. Flutter doesn't tell the controller about
  /// that, so the seams and the lanes listen to this as well.
  final ValueNotifier<int> _outlineSettled = ValueNotifier(0);

  /// The lanes' horizontal scroll, once zoomed past fit.
  ///
  /// Anchored: a zoom hands it the frame to hold and where to hold it,
  /// and it makes the offset agree with the new width **during layout**, which
  /// is the only moment the two are known together. Jumping it from outside
  /// layout put the offset past the end of content that had not been laid out
  /// yet, and the spring back — with the scrollbar drawn from a position and a
  /// length that disagreed — is the twitching thumb a zoom drag showed.
  final ZoomAnchoredScrollController _hLane = ZoomAnchoredScrollController();

  /// Time zoom: 1 is fit-to-panel, and it **flies** rather than cutting
  /// (docs/07 §4.6). The Viewer's magnification flies too, and this is the
  /// same helper, so the two read as one application rather than two.
  ///
  /// Only the **lane side** rebuilds when it moves: the whole panel used to,
  /// sixty times a second through a flight, which put the outline's every row —
  /// and the work-area and cache reads that come with it — inside the zoom.
  /// Nothing left of the seam depends on the zoom.
  late final SmoothZoom _zoomMotion;

  /// What the flight is holding still: the frame that was under the pointer (or
  /// the playhead, for the bottom bar's slider) and where on screen it was.
  /// Re-applied on **every tick**, because the content grows all through the
  /// flight — hold the offset still instead and the anchor slides out from
  /// under the cursor, which is the drift the Viewer's own note warns about.
  double _zoomAnchorFrame = 0;
  double _zoomAnchorViewportX = 0;

  double get _zoom => _zoomMotion.value;

  /// How many frames the lanes span — [_laneViewport]'s other half, recorded in
  /// build so the zoom can work out the pixels a frame is worth at any
  /// magnification without reading the axis it is itself rebuilding.
  int _laneFrames = 1;

  /// How a zoom flies under the shell's shape and motion setting, read in
  /// build where the theme scope is in reach — the same arrangement the
  /// Viewer's zoom uses.
  MotionSpec _zoomFlight = MotionSpec.still;

  /// The room the lanes leave either side of the frames
  /// ([TimelineAxis.padFor]), read in build beside [_zoomFlight] so the
  /// scroll arithmetic outside it measures against the axis that is drawn.
  double _axisPad = TimelineAxis.pad;

  double get _perFrameNow => _laneFrames <= 0
      ? 0
      : max(0.0, _laneViewport * _zoomMotion.value - _axisPad * 2) /
          _laneFrames;

  /// How many frames full zoom-in shows across the lanes (owner, 2026-08-06).
  ///
  /// A *count of frames*, not a magnification, because that is the thing the
  /// number means to a person: at the right-hand end of the slider you are
  /// looking at twenty frames, whether the composition is five seconds or ten
  /// minutes. The visible span is `frames / zoom` whatever the panel's width,
  /// so the ceiling that gives it is simply `frames / 20`.
  static const int _framesAtFullZoom = 20;

  double get _maxZoom => max(1.0, _laneFrames / _framesAtFullZoom.toDouble());

  /// The body the Project panel drops onto, so a drop can be measured against
  /// it: where in the stack the pointer let go is where the footage lands.
  final GlobalKey _dropArea = GlobalKey();
  final GlobalKey _laneContent = GlobalKey();
  final ValueNotifier<_DropLanding?> _dropLanding = ValueNotifier(null);
  List<SnapTarget>? _dropSnap;
  int? _dropCompFrames;

  /// Whether a dragged keyframe sticks to whole frames (docs/07 §4.5). On by
  /// default: landing between frames is the deliberate exception.
  bool _magnet = true;

  /// The **Animated filter** (6.43): with it on the outline lists only
  /// the rows that carry keyframes, across every layer; off, the twirl-down
  /// lists come back exactly as they were.
  ///
  /// Off by default, because Layers mode is the layer stack first and a filter
  /// on at rest is a panel that appears to be missing rows. The strip's answer
  /// covers the whole comp and stays on until it is switched off; a single `U`
  /// asks the same question of the layers it revealed and lets go of them the
  /// moment anything else touches their twirls ([_revealed]).
  bool _animatedOnly = false;

  /// Layers a reveal opened onto **the rows it named alone**, and which rule
  /// each was opened by.
  ///
  /// The reveal cycle used to open a layer's *groups* — Transform, the effects,
  /// Audio — and a group opens whole, so revealing one keyed Intensity also
  /// unrolled every other parameter on that effect and every transform property
  /// beside a keyed one. `U` names the property, not the heading, so it filters
  /// the rows the way the Animated strip does and stops at the keys. The menu's
  /// three Reveal rows are the same machinery under a wider rule each, which is
  /// why the filter is stored per layer rather than the layer merely marked.
  ///
  /// Dropped per layer by [_setOpen] and [_shutLayerDeep] when the layer's own
  /// twirl turns, by hand or by another reveal key. The headings inside it
  /// fold without ending it ([_revealShut]).
  final Map<String, RevealFilter> _revealed = {};

  /// The headings twirled shut by hand inside a revealed layer. A reveal
  /// draws every heading it keeps as open, so these are the exceptions.
  final Set<String> _revealShut = {};

  /// The rows picked when Reveal selected properties ran, which it keeps
  /// while the pick moves on.
  Set<String> _revealPicked = const {};

  /// The comp's size when the last **modified** reveal was run, kept for the
  /// builds after it: that reveal asks whether a layer has been moved, and
  /// unmoved means the middle of the comp — a fact about the document that a
  /// build may not go and ask for.
  double _revealCompWidth = 0;
  double _revealCompHeight = 0;

  bool _syncingScroll = false;

  /// The zoom `\` came away from, so pressing it again goes back there. Null
  /// until it has been used, and dropped by any other zoom — going back to a
  /// magnification the user has since left is not what "the previous zoom"
  /// means.
  double? _zoomBeforeFit;

  @override
  void initState() {
    super.initState();
    renameLayerInView = _renameInView;
    animatorsMovedNote.addListener(_onAnimatorsMoved);
    _zoomMotion = SmoothZoom(vsync: this, initial: 1, min: 1, max: 64)
      ..addListener(_onZoomTick);
    _vOutline.addListener(() => _followScroll(_vOutline, _vLane));
    _vLane.addListener(() => _followScroll(_vLane, _vOutline));
    // Scrolling sideways moves which stretch of audio the waveform lanes show,
    // and a summary is only as detailed as the window it was taken over.
    // Nothing else about the panel changes, so this listens rather than the
    // panel rebuilding on every scrolled pixel.
    _hLane.addListener(_onLaneScroll);
    // A lane-mode chip flipping to spectral needs data the peaks fetch never
    // asked for. Fetch only: the lanes and chips listen to the store
    // themselves, so the toggle repaints them without this panel rebuilding.
    laneModes.addListener(_onLaneMode);
    HardwareKeyboard.instance.addHandler(_onKey);
    // Claim Delete for the finer selection this panel holds. The state
    // is kept, not looked up again: `dispose` runs after the element is
    // deactivated, where an ancestor lookup is no longer safe.
    _ui = Provider.of<LumitUiState>(context, listen: false);
    _revealHeldSequence();
    // Folds and picks follow the animators through undo and redo too.
    watchAnimatorOrder(_ui!);
    final columns = columnsFromJson(_ui!.workspace.timelineColumns);
    _groupOrder = columns.order;
    _groupWidths = columns.widths;
    _hiddenGroups.addAll(columns.hidden);
    _itemChanges =Provider.of<LumitState>(context, listen: false)
        .onChange
        .listen(_onItemsChanged);
    _captions.addListener(_onCaptions);
    // Someone else selecting a layer marks its row. The roster, not the whole
    // notifier, which also fires for every playhead and pointer move.
    _share = Provider.of<LumitState>(context, listen: false).share
      ..roster.addListener(_onRoster);
    _keyStretch.addListener(_keysTravel);
    _barDrag.addListener(_barsTravel);
    _sharing = _share.active;
    // Chained, not overwritten: Effect controls may hold the claim already.
    if (widget.cutLanes == null) {
      _priorDeleteClaim = _ui!.deleteClaim;
      _priorCopyClaim = _ui!.copyClaim;
      _priorPasteClaim = _ui!.pasteClaim;
      _ui!.deleteClaim = _claimDelete;
      _ui!.copyClaim = _claimCopy;
      _ui!.pasteClaim = _claimPaste;
    }
    _ui!.noteTimelineView = _rememberShownView;
    // After the frame: this runs while the tree is being built, and the Easing
    // panel listening to the claim may already be built in it.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _publishEasingClaim();
    });
    _ui!.selectedEffects.addListener(_onEffectSelectionChanged);
    // The selection can change from outside this panel — a click on the
    // picture in the Viewer is the everyday case. The property
    // selection, the graph's key selection and the row highlight all belong to
    // whichever layer was chosen, so they are cleared wherever the choosing
    // happened rather than only in this panel's own click path. Without this,
    // picking a different layer on the picture left the *previous* layer's
    // rows lit in the Timeline: two layers appearing chosen at once, which is
    // the ambiguity this clears.
    _primary = _ui!.selectedLayer.value?.internallayerId;
    _ui!.selectedLayer.addListener(_onPrimaryChanged);
    _ui!.selectedLayers.addListener(_onLayerSelectionChanged);
    // Switching measuring off takes the render-time column away entirely, and
    // the outline is that much narrower for it — a layout change, so the panel
    // has to hear about it rather than only the cells inside the column.
    _measuringWas = _ui!.renderTimings.measuring;
    _ui!.renderTimings.addListener(_onTimingsChanged);
    // The FX console's Keyframe ring plants a key and then asks for its row to
    // be on screen. Ensure-open, not the reveal keys' toggle: showing
    // a row that is already showing must never hide it.
    _ui!.revealPropertyRequest.addListener(_onRevealRequested);
    _ui!.revealRowRequest.addListener(_onRevealRowRequested);
    // Animation ▸ Reveal …: the menu says which reveal, the panel runs
    // it over the selection, exactly as `U` does.
    _ui!.revealFilterRequest.addListener(_onRevealFilterRequested);
    _ui!.foldAllRequest.addListener(_onFoldAllRequested);
    _ui!.selectPropertyRequest.addListener(_onSelectPropertyRequested);
    _ui!.selectedProperties.addListener(_followArtworkProperty);
    _ui!.cutClip.addListener(_followArtworkClip);
    if (_ui!.selectedProperties.value.any((path) => artworkClipIdOf(path) != null)) {
      _selectedProperties.addAll(_ui!.selectedProperties.value);
    }
    if (widget.cutLanes != null) {
      _ui!.cutCurveRequest.addListener(_onSelectPropertyRequested);
    }
    if (widget.cutLanes == null) _ui!.cutClip.addListener(_cutRows.followClip);
    if (_ui!.selectPropertyRequest.value != null || widget.cutLanes != null && _ui!.cutCurveRequest.value != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _onSelectPropertyRequested());
    }
    // Merged **once**, not per build: a fresh `Listenable` every rebuild makes
    // every cache bar under it unsubscribe and resubscribe, which during a zoom
    // flight is sixty times a second for nothing.
    _cacheRevision = Listenable.merge([_ui!.frameArrived, _ui!.cacheChanged]);
    _ui!.playheadFrame.addListener(_edgeFollow);
    // The workspace strip landed on an arrangement: the Audio board
    // draws the Timeline with every sounding layer's waveform lane open, and
    // the dock split alone cannot say so.
    _ui!.workspace.presetApplied.addListener(_onPresetApplied);
    _ui!.model.addListener(_followRetime);
    _ui!.selectedLayers.addListener(_followRetime);
    _ui!.cutClips.addListener(_followRetime);
    _ui!.cutClip.addListener(_followRetime);
    if (_retiming) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _enterRetiming();
      });
    }
  }

  bool get _retiming =>
      _ui?.workspace.activePreset == WorkspacePreset.retiming;

  /// The view and the lens the Timeline had when Retiming changed them, to go
  /// back to on the way out. Null outside Retiming.
  (TimelineMode, GraphLens)? _beforeRetiming;
  List<String> _automaticRetimePaths = const [];

  /// The Retiming arrangement is about the speed graph, which a dock tree cannot
  /// say: the graph comes up on the speed lens, with the selected layer's Retime
  /// on it. Nothing in the document changes for choosing a workspace.
  void _enterRetiming() {
    _beforeRetiming ??= (_mode, _graphLens);
    _setMode(TimelineMode.graph);
    setState(() => _graphLens = GraphLens.speed);
    _publishEasingClaim();
    _followRetime();
  }

  /// In Retiming, a layer picked with no property of it picked brings up its
  /// Retime. After the frame, so it reads where the selection and the model
  /// came to rest, whichever of them moved first.
  void _followRetime() {
    if (!_retiming || !_graph) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final ui = _ui;
      if (ui == null || !mounted || !_retiming || !_graph) return;
      if (_selectedProperties.isNotEmpty &&
          !listEquals(_selectedProperties, _automaticRetimePaths)) return;
      final clips = retimeClips(ui);
      final paths = clips.isEmpty
          ? [for (final entry in retimeTargets(ui))
                if (entry.info.retime != null)
                  retimePath(entry.layer.internallayerId.toString())]
          : [for (final pick in clips)
                if (pick.clip.retimed) retimePath(clipFoldPrefix(pick.clip.id))];
      if (listEquals(paths, _selectedProperties)) return;
      _automaticRetimePaths = paths;
      setState(() {
        _graphKeySelection.clear();
        _selectedProperties
          ..clear()
          ..addAll(paths);
      });
      _publishPropertySelection();
      _publishRowSelection();
    });
  }

  /// A shipped preset was applied. Audio's board (docs/09 §1) draws the
  /// Timeline with the sound of every layer open — wave, rubber band, lane
  /// chip — so the preset twirls the Audio group and the Waveform lane open on
  /// every layer that carries sound, exactly as `LL` does one layer at a time.
  /// Additive only: nothing a hand has opened is shut, and the lanes stay
  /// session state a twirl can put away again.
  void _onPresetApplied() {
    final ui = _ui;
    if (ui == null || !mounted) return;
    _revealHeldSequence();
    if (_retiming) {
      _enterRetiming();
      return;
    }
    if (_beforeRetiming case (final mode, final lens)?) {
      _beforeRetiming = null;
      _setMode(mode);
      setState(() => _graphLens = lens);
      _publishEasingClaim();
    }
    if (ui.workspace.activePreset != WorkspacePreset.audio) return;
    for (final entry in ui.model.layers) {
      final id = entry.layer.internallayerId.toString();
      // Asked rather than read off [_hasAudio]: a probe still in flight holds
      // the claimed `false` there, and the engine answers a repeat ask from
      // its own cache.
      entry.layer.hasAudio().then((has) {
        if (!mounted || !has) return;
        if (ui.workspace.activePreset != WorkspacePreset.audio) return;
        setState(() {
          _hasAudio[id] = true;
          // A layer with sound has a Volume scalar to fetch, and the document
          // has not moved: forget the revision so the next build reads it.
          _boundsRevision = null;
          _setOpen(id, true);
          _open.add(audioPath(id));
          if (hasLayerWaveform(entry.info)) _open.add(waveformPath(id));
        });
      });
    }
  }

  void _revealHeldSequence() {
    if (widget.cutLanes != null || _ui?.cutClip.value == null) return;
    final pick = _ui!.cutClip.value!;
    final id = pick.layer.internallayerId;
    if (_ui!.model.heldLayers.any((entry) =>
        entry.layer.internallayerId == id &&
        hasTimelineClips(entry) &&
        entry.info.clips.any((clip) => clip.id == pick.clip))) {
      _sequenceOpen.add(id.toString());
    }
  }

  /// Keep the playhead in view during playback (docs/07 §4.6).
  ///
  /// **Page-flip**: when the playhead leaves the viewport the lanes jump so it
  /// lands back at the left edge, and the next page plays out under a still
  /// picture. A view that scrolled a pixel per frame instead would put the
  /// whole timeline in motion for the whole of playback, which is the harder
  /// thing to read — and it is the flip that After Effects' own default does.
  ///
  /// **Only while playing.** Scrubbing stops the transport, so this
  /// never fights a hand: the spec's "MUST NOT recentre while the user is
  /// dragging anything" is kept by the transport being off whenever anything
  /// is being dragged.
  void _edgeFollow() {
    final ui = _ui;
    if (ui == null || !ui.playing.value || !mounted) return;
    // Nothing to follow behind another tab; the next frame once shown does.
    if (!TickerMode.getValuesNotifier(context).value.enabled) return;
    final position = positionOf(_hLane);
    if (position == null || position.maxScrollExtent <= 0) return;
    final viewport = position.viewportDimension;
    final span = viewport + position.maxScrollExtent - _axisPad * 2;
    if (_laneFrames <= 0 || span <= 0) return;
    final x = _axisPad + ui.playheadFrame.value * span / _laneFrames;
    final at = x - position.pixels;
    if (at >= 0 && at <= viewport) return;
    _hLane.jumpTo((x - _axisPad).clamp(0.0, position.maxScrollExtent));
  }

  Listenable? _cacheRevision;

  bool _measuringWas = true;

  /// A report from [RenderTimings]: either a measured frame's numbers, which
  /// the column's cells and header redraw for themselves (each carries its own
  /// `ListenableBuilder`), or the measuring switch flipping, which takes the
  /// whole column away or puts it back — a layout change, and the one case
  /// the panel rebuilds for.
  ///
  /// It used to rebuild for both. With measuring on by default, every
  /// composited frame rebuilt two hundred rows for one column of milliseconds
  /// — the second wave the rebuild-budget gate caught on Linux CI, where the
  /// software renderer lands the first frame inside the counting window.
  void _onTimingsChanged() {
    final measuring = _ui?.renderTimings.measuring ?? _measuringWas;
    if (measuring == _measuringWas) return;
    _measuringWas = measuring;
    if (mounted) setState(() {});
  }

  /// The layer the panel's local selections belong to, so a change of primary
  /// can be told from a rebuild.
  UuidValue? _primary;

  void _onPrimaryChanged() {
    final now = _ui?.selectedLayer.value?.internallayerId;
    if (now == _primary) return;
    _primary = now;
    if (!mounted) return;
    _dropLayerLocalSelection();
    // Published rather than `setState`, for [_selectLayer]'s reason: this is
    // the same click arriving from somewhere else — the Viewer's picture, a
    // keyboard command — and it lights the same two blocks.
    _publishRowSelection();
    _publishLaneKeys();
    if (_graph) setState(() {});
    // A layer picked from somewhere else, a new one above all, comes into
    // view once the frame that lays out its row has run.
    if (now != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _scrollToLayer(now.toString());
      });
      WidgetsBinding.instance.ensureVisualUpdate();
    }
  }

  /// The selection changed without the primary moving: a select-all, a
  /// Ctrl+click adding a second layer, a Viewer marquee. The rows still have to
  /// hear it, and the primary's listener above cannot say so.
  void _onLayerSelectionChanged() {
    // Whatever changed the selection, the band a group header chose is no
    // longer what is chosen — a header click sets it back right after this
    // fires, which is the one road that keeps it.
    _selectedGroup = null;
    if (mounted) _publishRowSelection();
  }

  /// The group whose header made the current selection, or null when
  /// anything else has chosen since. What `Enter` renames when it is set: the
  /// band itself, through the same [_renameRequest] road a layer's rename
  /// takes — "we must be able to change its name the same as any
  /// other" (owner, 2026-08-31).
  UuidValue? _selectedGroup;

  void _dropLayerLocalSelection() {
    _selectedProperties.clear();
    _graphKeySelection.clear();
    _laneKeySelection.clear();
    _highlighted = null;
    // The Viewer outlines the layer a picked row belongs to, so it has to hear
    // the rows go too, or a deselected shape keeps its points on screen.
    _publishPropertySelection();
  }

  /// The shell state this panel claimed Delete on, so the claim can be dropped
  /// again when the panel goes.
  LumitUiState? _ui;

  List<GraphChannel> _channelsNow() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return _channelsFor(ui, _selectedProperties);
  }

  (CompositionReference, int?, ClipSelection)? _artworkRead;
  final _clipBindings = <ClipSelection, (int?, ClipArtworkBinding?)>{};
  final _readingClipBindings = <ClipSelection>{};

  ClipArtworkBinding? _clipBindingFor(BridgeLayerEntry entry, BridgeClip clip) {
    if (!clipHasAuthoredLayer(clip)) return null;
    final ui = _ui!;
    final comp = ui.selectedComp;
    if (comp == null) return null;
    final pick = (layer: entry.layer, clip: clip.id);
    final revision = ui.model.heldRevision;
    final held = _clipBindings[pick];
    if (held != null && held.$1 == revision) return held.$2;
    if (_readingClipBindings.add(pick)) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        _readingClipBindings.remove(pick);
        if (!mounted ||
            ui.selectedComp != comp ||
            ui.model.heldRevision != revision) {
          return;
        }
        ClipArtworkBinding? binding;
        try {
          final placement = ui.artworkTargets.read(comp, ui.model, pick);
          if (placement != null) binding = ClipArtworkBinding.read(ui, placement);
        } on Exception {
          binding = null;
        }
        final previous = held?.$2;
        if (previous != null &&
            binding != null &&
            previous.layer != binding.layer) {
          binding.followSourceCopy(previous);
        }
        setState(() => _clipBindings[pick] = (revision, binding));
      });
    }
    return held?.$2;
  }

  List<GraphChannel> _channelsFor(LumitUiState ui, List<String> paths) {
    return graphChannels(
      layers: ui.model.layers,
      selected: paths,
      artworkOf: (id) {
        if (_cutRows.revealedArtwork(id) case final artwork?) return artwork;
        for (final binding in _clipBindings.values) {
          final target = binding.$2?.placement;
          if (binding.$1 == ui.model.heldRevision && target?.host == ui.selectedComp &&
              target?.clip.id.toString() == id) return target;
        }
        final comp = ui.selectedComp;
        final pick = ui.cutClip.value;
        if (comp == null || pick == null || pick.clip.toString() != id) return null;
        if (ui.artworkTargets.hasRead(comp, ui.model, pick)) {
          return ui.artworkTargets.held(comp, ui.model, pick);
        }
        final key = (comp, ui.model.heldRevision, pick);
        if (_artworkRead != key) {
          _artworkRead = key;
          WidgetsBinding.instance.addPostFrameCallback((_) {
            if (!mounted || _artworkRead != key) return;
            _artworkRead = null;
            if (ui.selectedComp != comp || ui.cutClip.value != pick) return;
            ui.artworkTargets.read(comp, ui.model, pick);
            setState(() {});
          });
        }
        return null;
      },
    );
  }

  /// The key selection the current view acts on: the graph's own, or the lane
  /// marquee's translated onto channels (a lane diamond stands for every axis
  /// of its row, so `row#i` fans out to each channel of that path).
  Set<String> _actionKeySelection(List<GraphChannel> channels) {
    if (_graph) return _graphKeySelection;
    final out = <String>{};
    for (final id in _laneKeySelection) {
      final hash = id.lastIndexOf('#');
      if (hash <= 0) continue;
      final path = id.substring(0, hash);
      final index = int.tryParse(id.substring(hash + 1));
      if (index == null) continue;
      for (final channel in channels) {
        if (channel.path != path) continue;
        if (channel.ownKeyIndex(index) case final own?) {
          out.add('${channel.id}#$own');
        }
      }
    }
    return out;
  }

  /// The property paths the current key selection covers, **top to bottom**.
  ///
  /// In graph view that is simply the picked properties. In the lanes and in
  /// Keys mode it is read off the key selection itself, which the marquee fills
  /// by walking the rows in the order they are drawn — so the order survives,
  /// and Stagger's "top down" means what the outline shows.
  List<String> _selectionPaths() => _graph
      ? _selectedProperties
      : {
          for (final id in _laneKeySelection)
            if (id.lastIndexOf('#') > 0) id.substring(0, id.lastIndexOf('#'))
        }.toList();

  /// The channels those paths resolve to, against the read model as it stands.
  ///
  /// Re-resolved rather than remembered: an edit replaces a property's whole
  /// animation, so a channel held across one carries the curve as it was.
  List<GraphChannel> _selectionChannels(LumitUiState ui) =>
      _channelsFor(ui, _selectionPaths());

  /// The channels a **key command** acts on: the rows the key selection sits
  /// on where there is one, and the picked properties otherwise.
  ///
  /// One resolution for every key command. Copy and Paste used to ask
  /// [_channelsNow] instead — the *picked properties*, which is a different
  /// question in the lane views, where the selection speaks in row paths. The
  /// two answers agree while nothing has changed the property selection since
  /// the keys were picked, and part ways the moment anything has: editing a
  /// value on another row, picking an effect in the Effect controls panel, or
  /// any other route that re-aims [_selectedProperties] without touching
  /// [_laneKeySelection]. Copy then looked for the selected keys among
  /// channels they were not on, found none, and — this is the part that made
  /// it read as broken — **claimed the chord anyway**, leaving whatever was
  /// copied last on the clipboard for Paste to put down again.
  ///
  /// The interpolation buttons, the tangent modes and the Ease popover have
  /// always resolved it this way ([_selectionChannels]); Copy and Paste
  /// now do too, which is why they behave the way the rest of the strip does.
  List<GraphChannel> _commandChannels(LumitUiState ui) {
    final paths = _selectionPaths();
    if (paths.isEmpty) return _channelsNow();
    return _channelsFor(ui, paths);
  }

  /// The project the block tools group their writes into one undo step against.
  /// Null in a widget test with no project open.
  ProjectReference? get _project =>
      Provider.of<LumitState>(context, listen: false).project;

  /// How many keys the selection holds, as the badge and the Ease popover count
  /// them — one per *row* diamond, not one per axis, which is what the user
  /// picked up.
  int get _selectedKeyCount =>
      _graph ? _graphKeySelection.length : _laneKeySelection.length;

  /// A new lane key selection — from a box, a click, or a property's name.
  ///
  /// Picking keyframes picks their **properties** too, every distinct one the
  /// selection touches, so the outline and the graph show what is in hand
  /// (docs/07 §4.3). An empty selection leaves the properties alone: letting
  /// go of the keys is not letting go of the rows they sat on.
  void _onLaneKeysSelected(Set<String> keys) {
    setState(() {
      _laneKeySelection
        ..clear()
        ..addAll(keys);
      if (keys.isEmpty) return;
      _selectedProperties.clear();
      for (final id in keys) {
        final path = id.substring(0, id.lastIndexOf('#'));
        if (!_selectedProperties.contains(path)) {
          _selectedProperties.add(path);
        }
      }
      _highlighted = layerIdOfPath(_selectedProperties.first) ?? _highlighted;
    });
  }

  /// Remove the selected keys — the lane key menu's *Delete key*, the same
  /// removal the graph's Delete makes, and what `Delete` itself does with lane
  /// keys in hand (6.6).
  ///
  /// One undo step however many rows it reaches across: a block deleted in one
  /// gesture comes back in one. Returns whether anything went, which is
  /// what lets the Delete claim answer honestly.
  bool _deleteSelectedKeys() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final channels = _selectionChannels(ui);
    final selection = _actionKeySelection(channels);
    if (selection.isEmpty) return false;
    asOneUndoStep(
        _project,
        () => deleteKeysFromChannels(
            channels: channels, selectedKeys: selection));
    setState(_laneKeySelection.clear);
    ui.model.refresh();
    return true;
  }

  /// What `Delete` acts on in this panel, finest selection first.
  ///
  /// **Keyframes before masks and effects before layers.** The shell asks this before it
  /// deletes anything, so a rung that answers `true` is a rung that has already
  /// done the work — and each rung is a selection strictly *inside* the one
  /// below it, which is what makes the order the only sane one: picking a
  /// keyframe and pressing Delete must not cost the layer it sits on.
  ///
  /// **Graph mode's own keys are the top rung.** They were answered on the
  /// hardware keyboard instead, which does not claim anything: every handler
  /// runs on every key, so deleting a graph key also let the shell delete the
  /// layer it belonged to.
  bool _deleteClaim() {
    if (!mounted || _ui?.activePanel != _host) {
      return _priorDeleteClaim?.call() ?? false;
    }
    return (_graph && _graphKeySelection.isNotEmpty && _deleteGraphKeys()) ||
        (!_graph && _laneKeySelection.isNotEmpty && _deleteSelectedKeys()) ||
        _deleteSelectedMasks() ||
        _deleteSelectedShapeEntries() ||
        _deleteSelectedAnimators() ||
        _deleteSelectedEffects() ||
        _deleteCaptions() ||
        _deleteSequenceClip();
  }

  /// The captions picked in a caption layer's open row go, and the layer
  /// stays.
  bool _deleteCaptions() {
    final layer = captionRowPick.value;
    final ui = _ui;
    if (layer == null || ui == null) return false;
    final picked = ui.captionSelection;
    if (picked.layer != layer.internallayerId || picked.cues.isEmpty) {
      return false;
    }
    try {
      layer.removeCues(cues: picked.cues.toList());
    } catch (_) {
      Provider.of<LumitState>(context, listen: false)
          .postNotice(l10n.captionsEditFailed, error: true);
      return true;
    }
    picked.choose(layer.internallayerId, const {});
    _captions.reread(layer);
    ui.model.refresh();
    return true;
  }

  /// The clip picked in an open sequence view goes, and leaves a gap: what
  /// follows keeps the beat it was cut to. Its layer stays.
  bool _deleteSequenceClip() {
    final ui = _ui;
    final pick = ui?.cutClip.value;
    if (ui == null || pick == null) return false;
    final id = pick.layer.internallayerId;
    if (!ui.model.heldLayers.any((entry) =>
        entry.layer.internallayerId == id &&
        entry.info.kind == BridgeLayerKind.sequence &&
        entry.info.clips.any((clip) => clip.id == pick.clip))) {
      return false;
    }
    try {
      pick.layer.deleteClip(clip: pick.clip);
    } catch (_) {
      // Gone between the click and the key.
    }
    ui.clearTimelineClips();
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    _ui?.model.refresh();
    return true;
  }

  /// Delete every picked shape entry — a modifier, a piece of art or a group
  /// under Contents — rather than its layer, returning whether there was one.
  /// Their paths are `<layer>/contents/<entry>`; a value row under one is
  /// deeper and is left alone. One write per layer, so one undo step each.
  bool _deleteSelectedShapeEntries() {
    if (!mounted) return false;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final wanted = <String, Set<String>>{};
    for (final path in _selectedProperties) {
      final layerId = layerIdOfPath(path);
      if (layerId == null) continue;
      final stem = '${contentsPath(layerId)}/';
      if (!path.startsWith(stem)) continue;
      final id = path.substring(stem.length);
      if (id.isEmpty || id.contains('/')) continue;
      (wanted[layerId] ??= {}).add(id);
    }
    if (wanted.isEmpty) return false;
    var deleted = false;
    for (final entry in ui.model.layers) {
      final ids = wanted[entry.layer.internallayerId.toString()];
      if (ids == null) continue;
      try {
        var contents = entry.layer.getShapeContents();
        final before = contents.length;
        for (final id in ids) {
          contents = contents.without(UuidValue.fromString(id));
        }
        if (contents.length == before) continue;
        entry.layer.setShapeContents(contents: contents, at: null);
        deleted = true;
      } catch (_) {
        // Gone between the draw and the press; nothing left to delete.
      }
    }
    if (!deleted) return false;
    setState(() => _selectedProperties.removeWhere((path) {
          final owner = layerIdOfPath(path);
          return owner != null && isUnderPath(contentsPath(owner), path);
        }));
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    ui.model.refresh();
    return true;
  }

  /// Delete the picked text animator rows, returning whether there was one:
  /// **Animators** takes every animator off its layer, an animator's heading
  /// that animator, and one of its rows that property (a font axis, or a
  /// group put back and off the animator's list). One write per layer and
  /// pick, each its own undo step.
  bool _deleteSelectedAnimators() {
    if (!mounted) return false;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final all = <String>{};
    final whole = <String, Set<int>>{};
    final rows = <String, List<(int, TextAnimatorValue)>>{};
    for (final path in _selectedProperties) {
      final layerId = layerIdOfPath(path);
      if (layerId == null) continue;
      final head = animatorsPath(layerId);
      if (path == head) {
        all.add(layerId);
        continue;
      }
      if (!path.startsWith('$head/')) continue;
      final parts = path.substring(head.length + 1).split('/');
      final index = int.tryParse(parts.first);
      if (index == null) continue;
      if (parts.length == 1) {
        (whole[layerId] ??= {}).add(index);
      } else if (parts.length == 2) {
        final value = TextAnimatorValue.values
            .where((v) => v.name == parts[1])
            .firstOrNull;
        if (value != null) (rows[layerId] ??= []).add((index, value));
      }
    }
    if (all.isEmpty && whole.isEmpty && rows.isEmpty) return false;
    var deleted = false;
    for (final entry in ui.model.layers) {
      final id = entry.layer.internallayerId.toString();
      try {
        if (all.contains(id)) {
          if (entry.layer.getText()?.animators.isEmpty ?? true) continue;
          removeTextAnimators(entry.layer, ui: _ui);
          deleted = true;
          continue;
        }
        // The rows first, while the indices still name their animators.
        // Axes from the last slot down, so each still names its axis.
        final picked = (rows[id] ?? <(int, TextAnimatorValue)>[])
          ..sort((a, b) => b.$2.index - a.$2.index);
        for (final (index, value) in picked) {
          if (whole[id]?.contains(index) ?? false) continue;
          deleted |= removeTextAnimatorValue(entry.layer, index, value);
        }
        final gone = (whole[id]?.toList() ?? [])..sort((a, b) => b - a);
        for (final index in gone) {
          if (index < entry.layer.getText()!.animators.length) {
            removeTextAnimators(entry.layer, index: index, ui: _ui);
            deleted = true;
          }
        }
      } catch (_) {
        // Gone between the draw and the press; nothing left to delete.
      }
    }
    if (!deleted) return false;
    setState(() => _selectedProperties.removeWhere((path) {
          final owner = layerIdOfPath(path);
          return owner != null && isUnderPath(animatorsPath(owner), path);
        }));
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    ui.model.refresh();
    return true;
  }

  bool _deleteSelectedEffects() {
    if (!mounted) return false;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final wanted = {
      for (final path in _selectedProperties)
        if (effectIdOfPath(path) != null) path
    };
    if (wanted.isEmpty) return false;
    var deleted = false;
    for (final entry in ui.model.layers) {
      final owner = entry.layer.internallayerId.toString();
      if (!entry.info.effects
          .any((e) => wanted.contains(effectPath(owner, '${e.id}')))) {
        continue;
      }
      try {
        for (final instance in entry.layer.getEffects()) {
          if (wanted.contains(effectPath(owner, '${instance.id()}'))) {
            entry.layer.removeEffect(effect: instance);
            deleted = true;
          }
        }
      } catch (_) {
        // Gone between the draw and the press; nothing left to delete.
      }
    }
    if (!deleted) return false;
    setState(() => _selectedProperties.removeWhere(wanted.contains));
    ui.clearEffectSelection();
    ui.model.refresh();
    return true;
  }

  bool Function()? _priorDeleteClaim;

  bool _deleteGraphKeys() {
    final pane = _graphPane.currentState;
    if (pane == null) return false;
    pane.deleteSelectedKeys();
    return true;
  }

  /// The copy and paste claims this panel took over from panels mounted
  /// before it. Those only answer while they are the active panel, so they
  /// are asked first, and a node graph has no keys here for this panel to act
  /// on.
  bool Function()? _priorCopyClaim;
  bool Function()? _priorPasteClaim;

  bool get _onNodeGraph => _ui?.model.isNodeGraph ?? false;

  /// Over a node graph the canvas holds the keys, so this panel stands aside.
  /// [_deleteClaim] asks the chain itself when it is not the active panel.
  bool _claimDelete() => !mounted || _onNodeGraph
      ? (_priorDeleteClaim?.call() ?? false)
      : _deleteClaim();

  bool _claimCopy() =>
      (_priorCopyClaim?.call() ?? false) ||
      (!_onNodeGraph && _copySelectedKeys());

  bool _claimPaste() =>
      (_priorPasteClaim?.call() ?? false) ||
      (!_onNodeGraph && _pasteKeysIntoSelection());

  /// The right-click menu on a lane keyframe, the one every key has.
  ///
  /// A right-click on an **unselected** key selects it first, so the menu acts
  /// on the thing that was clicked; on a selected one it acts on the whole
  /// selection, which is what makes it the block's menu as well as one key's.
  void _laneKeyMenu(String id, Offset position) {
    if (!_laneKeySelection.contains(id)) _onLaneKeysSelected({id});
    final app = Provider.of<LumitState>(context, listen: false);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final (fpsNum, fpsDen) = ui.model.fpsExact;
    showMenuAt<void>(
      context: context,
      position: position,
      width: keyMenuWidth,
      rows: (close) => channelKeyMenuRows(
        context,
        close: () => close(null),
        keyPrefix: 'tl-key-menu',
        channels: () => _selectionChannels(ui),
        picked: _actionKeySelection,
        count: _selectedKeyCount,
        onChanged: ui.model.refresh,
        project: _project,
        fps: ui.model.fps,
        fpsNum: fpsNum,
        fpsDen: fpsDen,
        onEase: () => _openEasePopover(position),
        onCopy: () => copySelectionFrb(ui),
        onPaste: () => pasteSelectionFrb(
            app, ui, ui.selectedComp, ui.selectedLayer.value),
        onDelete: _deleteSelectedKeys,
      ),
    );
  }

  void _openAudioWorkspace(LumitUiState ui) =>
      ui.workspace.applyWorkspacePreset(WorkspacePreset.audio);

  /// The Sound mix row's right-click menu (docs/07 §4.2): the workspace the
  /// mix is made in, and the one road out of the fold.
  ///
  /// Convert to precomp packs the Audio layers into a nested comp and clears
  /// the comp's mark in the same undo step, so the Precomp layer it leaves
  /// selected stands where they were and the row goes with them. A refusal
  /// from the engine leaves everything as it was.
  void _soundMixMenu(
      LumitUiState ui, CompositionReference comp, Offset position) {
    showMenuAt<void>(
      context: context,
      position: position,
      rows: (close) => [
        MenuRow(
          key: const ValueKey('tl-sound-mix-open'),
          onPressed: () {
            close(null);
            _openAudioWorkspace(ui);
          },
          child: Text(l10n.soundMixOpenWorkspace),
        ),
        MenuRow(
          key: const ValueKey('tl-sound-mix-precompose'),
          onPressed: () {
            close(null);
            final LayerReference layer;
            try {
              layer = comp.precomposeSoundMix(name: l10n.timelineSoundMix);
            } catch (_) {
              return;
            }
            ui.setSelection([layer]);
            ui.model.refresh();
          },
          child: Text(l10n.soundMixConvertToPrecomp),
        ),
      ],
    );
  }

  /// Open the Ease popover on the selection, anchored at [position].
  ///
  /// Reached from the block badge, which sits where the drawing puts the
  /// popover, and from the Keys bottom bar's Ease. Nothing here shapes a curve
  /// — the popover hands back a shape and a stagger, and both land through the
  /// machinery the Easing panel and the graph editor already use.
  void _openEasePopover(Offset position) {
    if (_selectedKeyCount == 0) return;
    showEasePopover(
      context: context,
      position: position,
      count: _selectedKeyCount,
      onOpenGraph: () => _setMode(TimelineMode.graph),
      onApply: _applyEaseRequest,
      onCopyEase: _copyEase,
      onPasteEase: _pasteEase,
    );
  }

  void _copyEase() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final channels = _selectionChannels(ui);
    copySelectedEase(
        channels: channels, selectedKeys: _actionKeySelection(channels));
  }

  void _pasteEase() {
    if (!mounted) return;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final channels = _selectionChannels(ui);
    if (pasteEaseOnSelection(
      project: _project,
      channels: channels,
      selectedKeys: _actionKeySelection(channels),
    )) {
      ui.model.refresh();
    }
  }

  /// One press of the popover's Apply: the shape onto every span the selection
  /// covers, then the stagger — **one undo step for the pair**.
  ///
  /// The shape first, and the channels re-read between the two. A shape changes
  /// no key's *time*, so applying it cannot move an index out from under the
  /// selection; a stagger does move times, and running it first would leave the
  /// ease writing the times back as they were. Between them the read model is
  /// freshened, because the second write must build on the first rather than on
  /// the curves as they were before either.
  void _applyEaseRequest(EaseRequest request) {
    if (!mounted) return;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final (fpsNum, fpsDen) = ui.model.fpsExact;
    asOneUndoStep(_project, () {
      var channels = _selectionChannels(ui);
      var selection = _actionKeySelection(channels);
      if (selection.isEmpty) return;
      applyEasingToSelection(
        channels: channels,
        selectedKeys: selection,
        curve: request.curve,
      );
      if (request.stagger == 0) return;
      ui.model.refresh();
      channels = _selectionChannels(ui);
      selection = _actionKeySelection(channels);
      staggerSelection(
        channels: channels,
        selectedKeys: selection,
        order: _selectionPaths(),
        step: request.stagger,
        direction: request.order,
        fps: ui.model.fps,
        fpsNum: fpsNum,
        fpsDen: fpsDen,
      );
    });
    ui.model.refresh();
  }

  void _applyInterp(BridgeSideInterp side,
      {bool inSide = true, bool outSide = true}) {
    // In lane view the selection speaks in row paths, so the channels have to
    // cover those too, not only the selected properties.
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final channels = _selectionChannels(ui);
    final selection = _actionKeySelection(channels);
    if (selection.isEmpty) return;
    applyInterpToSelection(
      channels: channels,
      selectedKeys: selection,
      side: side,
      inSide: inSide,
      outSide: outSide,
    );
    ui.model.refresh();
  }

  /// Put the selected keys' sides into a tangent mode — the bottom bar's
  /// Tangents Auto / Clamp / Free (§6.3). The selection is resolved exactly as
  /// [_applyInterp] resolves it, so the two runs of chips act on one set of
  /// keys.
  void _applyTangentMode(TangentMode mode) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final channels = _selectionChannels(ui);
    final selection = _actionKeySelection(channels);
    if (selection.isEmpty) return;
    applyTangentModeToSelection(
      channels: channels,
      selectedKeys: selection,
      mode: mode,
    );
    ui.model.refresh();
  }

  /// Stamp a shaped ease onto the selection — the easing editor's Apply.
  ///
  /// The selection is resolved the same way [_applyInterp] resolves it, so the
  /// bottom bar's one-click eases and a shaped one act on exactly the same
  /// keys. Where they differ is the unit: a side is stamped key by key, a curve
  /// span by span (`applyEasingToSelection`).
  ///
  /// Value lens only, and locked twice: the bottom bar hides the button in the
  /// speed lens, and this refuses the call. A shape is drawn against value
  /// travel, so stamping one from the speed lens would edit a graph the user is
  /// not looking at.
  /// The Easing… button: dock the Easing panel, or — with Settings ▸ Interface
  /// ▸ Editing ▸ *Shape eases in a popup* on — open the same editor over the
  /// footer.
  ///
  /// Docking rather than only focusing: the button is how the panel is
  /// discovered, and a button that does nothing because the panel is already in
  /// an arrangement the user cannot see is worse than one that opens it twice.
  /// `setPanelVisible` is a no-op when it is already there, so a second press
  /// only brings it to the front of its tab group.
  void _openEasing(BuildContext buttonContext) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (ui.workspace.interface.easingInPopup) {
      final box = buttonContext.findRenderObject() as RenderBox?;
      if (box == null) return;
      showEasingPopup(
        context: buttonContext,
        position: box.localToGlobal(Offset.zero),
        onApply: _applyEasing,
      );
      return;
    }
    setPanelVisible(ui.split, Panel.easing, true);
    activatePanelTab(ui.split, Panel.easing);
    ui.activePane.value = Panel.easing.pane();
    ui.workspace.touch();
  }

  /// What the Easing panel and the popup both press. Published to the shell as
  /// [LumitUiState.easingApply] while this panel can take a shape, so the panel
  /// can grey its Apply when it cannot.
  ///
  /// The popup is an overlay entry, so it outlives the panel that opened it —
  /// a re-dock while it is up would otherwise land an Apply on a dead State.
  void _applyEasing(EasingCurve curve, EaseSides sides) {
    if (!mounted) return;
    if (_graph && _graphLens != GraphLens.value) return;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final channels = _selectionChannels(ui);
    final selection = _actionKeySelection(channels);
    if (selection.isEmpty) return;
    // One press, one undo step, however many layers the selection spans — the
    // batch writes one op per layer, and the rule is that a multi-selection
    // edit is one edit.
    asOneUndoStep(_project, () {
      applyEasingToSelection(
        channels: channels,
        selectedKeys: selection,
        curve: curve,
        sides: sides,
      );
    });
    ui.model.refresh();
  }

  /// Publish — or withdraw — the shell's easing claim.
  ///
  /// Withdrawn in exactly the case [_applyEasing] refuses: the graph showing
  /// any lens but value. Called from the four places `_graph` and `_graphLens`
  /// move, and from [initState] and [dispose]; a notifier write inside a
  /// `setState` callback is fine, one during `build` would not be, which is why
  /// this is not simply read off in the tree.
  void _publishEasingClaim() {
    _ui?.easingApply.value =
        _graph && _graphLens != GraphLens.value ? null : _applyEasing;
  }

  /// Publish the one selected key's speed and influence to the shell
  /// ([LumitUiState.easingKey]), or null while the selection is not exactly
  /// one key - what the Easing panel shows under its editor.
  ///
  /// Read off the build, because every road that changes the answer - a
  /// click, a drag's commit, undo, the lens - ends in a build here, and the
  /// numbers are on [channels] already. The write itself waits for the frame
  /// to end: the panel is a sibling, not a descendant, and a listener woken
  /// mid-build would be told off for building out of turn. A claim equal to
  /// the one standing is not sent again.
  void _publishKeyEase(LumitUiState ui, List<GraphChannel> channels) {
    KeyEaseClaim? next;
    final selection = _actionKeySelection(channels);
    if (selection.length == 1) {
      final id = selection.first;
      final hash = id.lastIndexOf('#');
      final index = hash < 0 ? null : int.tryParse(id.substring(hash + 1));
      if (index != null) {
        final channelId = id.substring(0, hash);
        for (final channel in channels) {
          if (channel.id != channelId || index >= channel.keys.length) {
            continue;
          }
          next = KeyEaseClaim(
            channelId: channelId,
            index: index,
            frame: keyFrame(channel.keys[index], ui.model.fps).round(),
            unit: graphChannelUnit(channel),
            ease: keyEaseOf(channel.keys, index),
            apply: _applyKeyEase,
          );
          break;
        }
      }
    }
    EasingCurve? span;
    if (selection.length > 1) {
      for (final channel in channels) {
        for (var i = 0; span == null && i + 1 < channel.keys.length; i++) {
          if (selection.contains('${channel.id}#$i') &&
              selection.contains('${channel.id}#${i + 1}')) {
            span = easingCurveOfSpan(channel.keys, i);
          }
        }
        if (span != null) break;
      }
    }
    if (next == ui.easingKey.value && span == ui.easingSpan.value) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      ui.easingKey.value = next;
      ui.easingSpan.value = span;
    });
  }

  /// The write behind [_publishKeyEase]'s claim: typed numbers onto one key,
  /// the channel looked up afresh because the claim is a snapshot.
  void _applyKeyEase(String channelId, int index, KeyEase edit) {
    if (!mounted) return;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    for (final channel in _channelsNow()) {
      if (channel.id != channelId || index >= channel.keys.length) continue;
      commitChannelEdits({
        channel:
            BridgeScalar.keyframed(keysWithEase(channel.keys, index, edit)),
      });
      ui.model.refresh();
      return;
    }
  }

  /// The Timeline's keyboard commands: `Shift+F3` toggles the graph, the F9
  /// family sets easing, `Ctrl+Shift+D` cuts the selection at the playhead,
  /// `F` re-frames the graph, `Ctrl+C`/`Ctrl+V` copy and
  /// paste keyframes, Delete removes the graph's selected keys. Registered on
  /// the hardware keyboard (panels do not hold focus); a focused text field
  /// keeps its keys.
  bool _onKey(KeyEvent event) {
    if (event is! KeyDownEvent || !mounted) return false;
    // A dialogue is up: its keys are its own. These commands are
    // registered on the hardware keyboard rather than on focus, so without
    // this the Pre-compose dialogue's `Enter` also renamed the layer behind it.
    if (lumitModalOpen) return false;
    final focused = FocusManager.instance.primaryFocus?.context;
    if (focused != null &&
        (focused.widget is EditableText ||
            focused.findAncestorWidgetOfExactType<EditableText>() != null)) {
      return false;
    }
    // What this chord means in the Timeline — or in the graph editor while it
    // is open, which has bindings of its own. The engine answers;
    // nothing here compares keys at all. Copy and paste were the last two
    // comparisons, and they are bound actions now like everything else.
    final ui = Provider.of<LumitUiState>(context, listen: false);
    // Over a node graph this panel draws the canvas, which has keys of its own.
    if (ui.model.isNodeGraph || (_host == Panel.cutTimeline && ui.activePanel != _host) ||
        (_host == Panel.timeline && ui.activePanel == Panel.cutTimeline)) {
      return false;
    }
    // This panel is one surface with two views, so a chord bound in either
    // context works in both — the view's own context first, the other as the
    // fallback. It used to fall back one way only (graph → timeline), which is
    // why the F9 family did nothing in lane view: easing is bound in the graph
    // context (docs/07 §15) while keyframes are selectable in both, so F9 over
    // the lanes looked up no action at all.
    final action = ui.keymap.actionFor(
          _graph ? BridgeKeyContext.graph : BridgeKeyContext.timeline,
          event,
        ) ??
        ui.keymap.actionFor(
          _graph ? BridgeKeyContext.timeline : BridgeKeyContext.graph,
          event,
        );

    if (action == 'graph.toggle') {
      _setMode(_graph ? TimelineMode.layers : TimelineMode.graph);
      return true;
    }
    if (widget.cutLanes != null && !_cutRows.ownsKeys &&
        !(action?.startsWith('reveal.') ?? false) && !(action?.startsWith('timeline.expand.') ?? false) &&
        !(action?.startsWith('timeline.collapse.') ?? false)) {
      return false;
    }
    if (widget.cutLanes != null &&
        (action?.startsWith('reveal.') ?? false) &&
        ui.keymap.actionFor(BridgeKeyContext.cut, event) != null) {
      return false;
    }
    if (action == 'reveal.animated') {
      return _revealTap();
    }
    if (action == 'reveal.changed') {
      ui.requestRevealFilter(RevealFilter.modified);
      return true;
    }
    if (action == 'reveal.audio') {
      return _revealAudioTap(ui);
    }
    // Enter renames the selected layer in place (docs/07 §15): the row
    // it names opens its own editor, which is why this sets a value rather
    // than reaching into a row. Only while this is the focused panel — the
    // Project panel and Effect controls answer the same key for their own
    // selections now, and two renames on one press is a mess.
    if (action == 'layer.rename') {
      // A different panel is focused: its own rename answers this key. No
      // panel focused yet falls to the Timeline, as it always did.
      final active = ui.activePanel;
      if (active != null && active != Panel.timeline) return false;
      if (_selectedProperties.length == 1) {
        final parts = _selectedProperties.single.split('/');
        if (parts.length == 3 && parts[1] == 'contents') {
          ui.renameItemRequest.value = parts[2];
          return true;
        }
        if (effectIdOfPath(_selectedProperties.single) != null &&
            ui.model.layers
                .any((e) => e.layer.internallayerId.toString() == parts[0])) {
          foldEffectRenaming.value = _selectedProperties.single;
          return true;
        }
      }
      // A group header chose the current selection: Enter renames the band
      // itself, through the same request road (the owner's "the same as any
      // other"). Checked against the model so a group that has since been
      // ungrouped falls through to the layer below.
      final group = _selectedGroup;
      if (group != null && ui.model.groups.any((g) => g.id == group)) {
        _renameRequest.value = group;
        return true;
      }
      final layer = ui.selectedLayer.value;
      if (layer == null) return false;
      _renameRequest.value = layer.internallayerId;
      return true;
    }
    if (action == 'layer.split') {
      return splitSelectionAtPlayhead(
          ui, Provider.of<LumitState>(context, listen: false).project);
    }
    if (action == 'layer.move.in' ||
        action == 'layer.move.out' ||
        action == 'layer.trim.in' ||
        action == 'layer.trim.out') {
      return _moveOrTrimSelection(ui, action!);
    }
    // The single-property reveals (docs/07 §4.3). `layer.retime.enable` is the
    // shell's command, not this panel's — it lands here only to *show* the row
    // the shell has just switched on, which is view state and so ours.
    if (action != null &&
        (action.startsWith('reveal.') || action == 'layer.retime.enable')) {
      return _reveal(ui, action);
    }
    // The zoom keys (docs/07 §4.6): `=` in, `-` out, `\` between the whole
    // composition and wherever the zoom was before. They hold the **playhead**
    // still, because a key press has no pointer to zoom about — the same
    // answer the bottom bar's slider gives. They land at once: keys repeat,
    // and a flight on every repeat makes a held key feel late.
    if (action == 'timeline.zoom.in' || action == 'timeline.zoom.out') {
      _zoomBeforeFit = null;
      _setZoom(
          zoomNudged(_zoomMotion.target,
              inward: action == 'timeline.zoom.in', maxZoom: _maxZoom),
          fly: false);
      return true;
    }
    if (action == 'timeline.zoom.fit') {
      // A toggle, the way After Effects' own `\` is: away from the whole comp
      // and back to it, keeping the magnification it left.
      final was = _zoomBeforeFit;
      if (_zoomMotion.target > 1) {
        _zoomBeforeFit = _zoomMotion.target;
        _setZoom(1, fly: false);
      } else {
        _zoomBeforeFit = null;
        _setZoom((was ?? 1).clamp(1.0, _maxZoom), fly: false);
      }
      return true;
    }
    if (action == 'timeline.fit.keys') {
      return _fitKeys(ui);
    }
    if (action == 'timeline.expand.all') {
      _foldRows().expand?.call();
      return true;
    }
    if (action == 'timeline.collapse.all') {
      _foldRows().collapse?.call();
      return true;
    }
    if (action == 'graph.ease' ||
        action == 'graph.ease.in' ||
        action == 'graph.ease.out') {
      _applyInterp(
        easyEase,
        inSide: action != 'graph.ease.out',
        outSide: action != 'graph.ease.in',
      );
      return true;
    }
    if (action == 'graph.reverse') {
      final (fpsNum, fpsDen) = ui.model.fpsExact;
      asOneUndoStep(_project, () {
        final channels = _selectionChannels(ui);
        reverseSelection(
          channels: channels,
          selectedKeys: _actionKeySelection(channels),
          fps: ui.model.fps,
          fpsNum: fpsNum,
          fpsDen: fpsDen,
        );
      });
      ui.model.refresh();
      return true;
    }
    // Delete with a mask row selected is not handled here: every one of these
    // handlers runs, in registration order, so a `true` from this one would not
    // stop the shell's Delete removing the layer as well. The Timeline claims
    // the key through [LumitUiState.deleteClaim] instead, which the shell asks
    // *before* it deletes anything — and the graph pane's own keys are
    // on that claim for the same reason. Copy and paste are claimed the same
    // way: they used to be compared against `Ctrl+C`/`Ctrl+V` here,
    // which was fine while the shell had no copy of its own and became a
    // double action the moment it did.

    if (!_graph) return false;

    if (action == 'graph.fit') {
      _fitGraph();
      return true;
    }
    if (action == 'graph.frame.all') {
      _fitGraph(everything: true);
      return true;
    }
    return false;
  }

  /// Delete every selected mask row, returning whether there was one.
  ///
  /// The shell's Delete calls this before it deletes the selected layers, so a
  /// picked mask row is what the key acts on — the mask sits *on* the selected
  /// layer, and deleting the layer instead is the opposite of what was asked.
  ///
  /// The same call the row's own context menu makes, so there is one way a mask
  /// is deleted. One op per mask, as deleting several layers is one op each.
  /// Copy claims the chord when keyframes are selected — and when whole
  /// property *rows* are, with no individual keys picked, in which case it
  /// copies those rows: every key of an animated one, the plain value of one
  /// with no keyframes at all. With neither the chord falls through to the
  /// shell, which copies the picked effects or the layer.
  bool _copySelectedKeys() {
    if (!mounted) return false;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final comp = ui.selectedComp;
    if (comp == null) return false;
    final channels = _commandChannels(ui);
    final selection = _actionKeySelection(channels);
    // The answer, not an assumption: a copy that took nothing must not claim
    // the chord, or `Ctrl+C` is swallowed and the clipboard still holds
    // whatever was copied before — which is the shape "Copy does nothing" took
    // on the owner's desktop.
    final copied = selection.isEmpty
        ? copyChannels(comp: comp, channels: channels, fps: ui.model.fps)
        : copySelectedKeys(
            comp: comp,
            channels: channels,
            selectedKeys: selection,
            fps: ui.model.fps,
          );
    // Keys are now the last thing copied, so a paste onto picked layers puts
    // keys down rather than a layer copied earlier.
    if (copied) ui.clipboard.clear();
    return copied;
  }

  /// Paste claims it when there are channels to paste *into* and keyframes to
  /// paste — or when nothing else is on the clipboard at all, which is what
  /// leaves keyframe text copied out of another tool a way in.
  bool _pasteKeysIntoSelection() {
    if (!mounted) return false;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    // The same channels Copy took them from, resolved the same way — so a
    // copy and the paste that follows it are looking at one list.
    final channels = _commandChannels(ui);
    final (fpsNum, fpsDen) = ui.model.fpsExact;
    if (channels.isEmpty) {
      final picked = ui.selectedLayerIds;
      if (graphKeyClipboard.isEmpty ||
          !ui.clipboard.isEmpty ||
          picked.isEmpty) {
        return false;
      }
      final pasted = pasteKeysOntoLayers(
        targets: [
          for (final entry in ui.model.layers)
            if (picked.contains(entry.layer.internallayerId)) entry,
        ],
        playheadFrame: ui.playheadFrame.value,
        fps: ui.model.fps,
        fpsNum: fpsNum,
        fpsDen: fpsDen,
        project: _project,
        onPasted: _selectPasted,
      );
      if (pasted) ui.model.refresh();
      return pasted;
    }
    if (graphKeyClipboard.isEmpty && !ui.clipboard.isEmpty) return false;
    final app = Provider.of<LumitState>(context, listen: false);
    final fromText = graphKeyClipboard.isEmpty;
    pasteKeysAtPlayhead(
      channels: channels,
      playheadFrame: ui.playheadFrame.value,
      fps: ui.model.fps,
      fpsNum: fpsNum,
      fpsDen: fpsDen,
      // One press, one step, however many layers the clipboard reaches.
      project: _project,
      onPasted: _selectPasted,
    ).then((pasted) {
      if (pasted && mounted) ui.model.refresh();
      // The system clipboard held no keyframe text, so Paste goes on as if no
      // row were picked: a picture, or a copy from another window.
      if (!pasted && fromText && mounted) {
        pasteSelectionFrb(app, ui, ui.selectedComp, ui.selectedLayer.value,
            claims: false);
      }
    });
    return true;
  }

  void _selectPasted(List<PastedKey> pasted) {
    if (!mounted || pasted.isEmpty) return;
    if (!_graph) {
      _onLaneKeysSelected({for (final k in pasted) '${k.path}#${k.index}'});
      _publishLaneKeys();
      return;
    }
    setState(() {
      _graphKeySelection
        ..clear()
        ..addAll({for (final k in pasted) '${k.id}#${k.index}'});
      _selectedProperties
        ..clear()
        ..addAll({for (final k in pasted) k.path});
    });
  }

  bool _deleteSelectedMasks() {
    if (!mounted) return false;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    // Mask paths are `<layer>/masks/<mask>`, so the layer and the mask are both
    // read straight off the selection — no lookup table to keep in step.
    final wanted = <String, Set<String>>{};
    for (final path in _selectedProperties) {
      final layerId = layerIdOfPath(path);
      if (layerId == null) continue;
      if (!isUnderPath(masksPath(layerId), path)) continue;
      (wanted[layerId] ??= {})
          .add(path.substring(masksPath(layerId).length + 1));
    }
    if (wanted.isEmpty) return false;

    var deleted = false;
    for (final entry in ui.model.layers) {
      final ids = wanted[entry.layer.internallayerId.toString()];
      if (ids == null) continue;
      for (final mask in entry.info.masks) {
        if (!ids.contains(mask.id.toString())) continue;
        try {
          entry.layer.deleteMask(id: mask.id);
          deleted = true;
        } catch (_) {
        }
      }
    }
    if (!deleted) return false;
    setState(() => _selectedProperties.removeWhere((path) {
          final owner = layerIdOfPath(path);
          return owner != null && isUnderPath(masksPath(owner), path);
        }));
    ui.model.refresh();
    return true;
  }

  DateTime? _lastReveal;
  int _revealTaps = 0;

  /// How long a second `U` still counts as the same gesture. Timed on `clock`,
  /// which a widget test drives, so a slow machine cannot split `UU` in two.
  /// Long enough to type deliberately, short enough that a `U` a moment later
  /// is a fresh press rather than the next step of the cycle.
  static const Duration _revealWindow = Duration(milliseconds: 500);

  /// Layers the last `U` or `UU` opened. A fresh `U` on them shuts them again,
  /// as in After Effects. A layer leaves the set when its own twirl turns or
  /// another reveal opens it. Held with the folds, as [_open] is, so a
  /// workspace change between two presses does not forget it.
  late final Set<String> _cycleOpened = _folds.revealCycle;

  /// One press of the reveal key: `U` opens the **keyed rows**, `UU` opens
  /// every modified property whole, `UUU` shuts the layer again. A `U` after
  /// the window shuts what the cycle opened, so a second press always closes
  /// rather than depending on how quickly it came.
  ///
  /// The *counting* is ours, because a multi-tap is a gesture like a
  /// double-click and gestures are the frontend's. Which groups qualify is the
  /// engine's, and it is asked afresh on each tap — the answer depends on the
  /// document, and the document may have changed between taps.
  ///
  /// **The first tap stops at the keys**. It used to open the *groups*
  /// holding animation, and a group opens whole: one keyed Intensity unrolled
  /// the whole of Glow, and one keyed Position unrolled every transform
  /// property beside it, so "reveal animated properties" reliably showed rows
  /// with nothing on them. It now filters to the keyed rows themselves, keeping
  /// the headings above them — the Animated strip's own arithmetic
  /// ([animatedFoldRows]), asked of these layers rather than of the comp.
  /// `UU` is where everything still opens.
  bool _revealTap() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    // With nothing selected the reveal is the whole composition's:
    // "show me what is animated" is a question about the comp as often as
    // about one layer, and refusing to answer it unless something was selected
    // made the commonest use of the key the one it did not serve.
    //
    // **The whole selection, not its primary**: reading `selectedLayer`
    // meant `Ctrl+A` then `U` revealed the top layer alone, and looked like a
    // dead key whenever that one layer carried no keys.
    final selected = ui.selectedLayers.value;
    final layers = selected.isNotEmpty
        ? selected
        : [for (final entry in ui.model.layers) entry.layer];
    if (layers.isEmpty) return false;

    final now = clock.now();
    final last = _lastReveal;
    _revealTaps = (last != null && now.difference(last) <= _revealWindow)
        ? _revealTaps + 1
        : 1;
    _lastReveal = now;
    if (_cutRows.hasPickedClips) {
      if (_revealTaps == 1 && _cutRows.pickedClipsRevealed) _revealTaps = 3;
      setState(() {
        _cutRows.revealPickedClips(switch (_revealTaps) {
          1 => RevealFilter.keyframed,
          2 => RevealFilter.modified,
          _ => null,
        });
        if (_revealTaps >= 3) {
          _revealTaps = 0;
          _lastReveal = null;
        }
      });
      return true;
    }
    // A fresh `U` on layers the cycle has open, with nothing else open beside
    // them and nothing folded inside them, shuts them: the key toggles, as `P`
    // and the other reveal keys do.
    final open = [
      for (final l in layers)
        if (_isOpen(l.internallayerId.toString()))
          l.internallayerId.toString()
    ];
    if (_revealTaps == 1 &&
        open.isNotEmpty &&
        open.every((id) =>
            _cycleOpened.contains(id) &&
            !_revealShut.any((p) => isUnderPath(id, p)))) {
      _revealTaps = 3;
    }

    setState(() {
      // Every tap starts from the layers closed, so a reveal shows exactly
      // what it says rather than adding to whatever was already open.
      for (final layer in layers) {
        final id = layer.internallayerId.toString();
        _shutLayerDeep(id);
        _dropSelectionUnder(id);
      }
      if (_revealTaps >= 3) {
        _revealTaps = 0;
        _lastReveal = null;
        return;
      }
      // `U`: the keyed rows and the headings over them, and nothing else. The
      // rows decide which layers open, as the menu's reveal does: the engine's
      // groups know nothing of a shape's or a mask's own keys, so a circle
      // keyed on its Size left its layer shut.
      if (_revealTaps == 1) {
        final ids = {for (final l in layers) l.internallayerId.toString()};
        final entries = [
          for (final entry in ui.model.layers)
            if (ids.contains(entry.layer.internallayerId.toString())) entry
        ];
        if (widget.cutLanes != null) _cutRows.captureReveal(entries);
        final rows = layerRows(
          layers: entries,
          selectedClip: ui.cutClip.value,
          cutClips: _cutRows.openedClips,
          cutLayout: widget.cutLanes != null,
          revealedClips: _cutRows.revealedClips,
          open: _open,
          rowHeight: 1,
          hasAudio: _hasAudio,
          hasPicture: _hasPicture,
          sequenceExtra: _sequenceExtra,
          flowParams: _flowParams,
          volumeDb: _volumeDb,
          driven: _driven,
          reveal: {for (final id in ids) id: RevealFilter.keyframed},
          revealPicked: _revealPicked,
        );
        for (final row in rows) {
          if (row.foldRows.isEmpty) continue;
          _setOpen(row.id, true);
          _revealed[row.id] = RevealFilter.keyframed;
          _cycleOpened.add(row.id);
        }
        return;
      }
      for (final layer in layers) {
        final id = layer.internallayerId.toString();
        final groups = layer.revealGroups(kind: BridgeRevealKind.modified);
        // Nothing qualifies: leave the layer shut rather than opening it onto
        // a list of headings the reveal just said were empty.
        if (!groups.any) continue;
        _setOpen(id, true);
        _cycleOpened.add(id);
        if (groups.transform) _open.add(transformPath(id));
        if (groups.effects.isNotEmpty) {
          final drivers = {
            for (final d in layer.getGraphDrivers()) d.id().toString()
          };
          for (final fx in groups.effects) {
            if (drivers.contains(fx)) {
              _open
                ..add(driversPath(id))
                ..add(driverPath(id, fx));
            } else {
              _open
                ..add(effectsPath(id))
                ..add(effectPath(id, fx));
            }
          }
        }
        if (groups.audio) _open.add(audioPath(id));
        if (groups.animators.isNotEmpty) {
          _open.add(animatorsPath(id));
          for (final i in groups.animators) {
            _open.add(animatorPath(id, i));
          }
        }
        // Retime needs no path of its own: the row sits above Transform on
        // any open layer that has one, and `groups.any` already counts it, so
        // a layer whose only animation is its Retime opens for `U` here.
      }
    });
    return true;
  }

  /// **Animation ▸ Reveal properties with keyframes / with animation / all
  /// modified properties**: the same filtered opening a single `U`
  /// does, over the same layers, under a wider rule each.
  ///
  /// The menu is *not* the cycle. A menu row is chosen deliberately and names
  /// what it does, so it says it once: no tap counting, and no third press that
  /// shuts what the first two opened. Which layers is the `U` answer — the
  /// selection, or the whole comp when nothing is selected.
  ///
  /// **The rows decide whether a layer opens**, not a separate question to the
  /// engine: the reveal is built here, so asking the engine "does anything
  /// qualify" could disagree with what the filter then keeps, and a layer
  /// opened onto no rows is an empty fold-out.
  void _revealFiltered(LumitUiState ui, RevealFilter filter) {
    final picked = filter == RevealFilter.picked;
    if (picked) {
      if (_selectedProperties.isEmpty) return;
      _revealPicked = {..._selectedProperties};
    }
    final selected = ui.selectedLayers.value;
    final ids = picked
        ? {
            for (final path in _revealPicked)
              if (layerIdOfPath(path) case final id?) id,
          }
        : {for (final layer in selected) layer.internallayerId.toString()};
    final entries = ids.isEmpty
        ? ui.model.layers
        : [
            for (final entry in ui.model.layers)
              if (ids.contains(entry.layer.internallayerId.toString())) entry
          ];
    if (entries.isEmpty) return;
    if (_cutRows.hasPickedClips &&
        (!picked || _revealPicked.any((p) => p.startsWith('c:')))) {
      setState(() => _cutRows.revealPickedClips(filter));
      return;
    }
    // Where an unmoved layer sits, for the one filter that asks. Read here
    // rather than in the build that follows, which may ask the engine nothing.
    if (filter == RevealFilter.modified) {
      final settings = ui.selectedComp?.getSettings();
      _revealCompWidth = settings?.width.toDouble() ?? 0;
      _revealCompHeight = settings?.height.toDouble() ?? 0;
    }
    setState(() {
      for (final entry in entries) {
        final id = entry.layer.internallayerId.toString();
        // Every reveal starts from the layers closed, so it shows exactly what
        // it says rather than adding to whatever was already open. The picked
        // rows stay picked.
        _shutLayerDeep(id);
        if (!picked) _dropSelectionUnder(id);
      }
      // Built the way the panel is about to build them, so "does this layer
      // show anything" is answered by the rows themselves. Heights are not
      // read from this pass, only which rows survived the filter.
      if (widget.cutLanes != null) _cutRows.captureReveal(entries);
      final rows = layerRows(
        layers: entries,
        selectedClip: ui.cutClip.value,
        cutClips: _cutRows.openedClips,
        cutLayout: widget.cutLanes != null,
        revealedClips: _cutRows.revealedClips,
        open: _open,
        rowHeight: 1,
        hasAudio: _hasAudio,
        hasPicture: _hasPicture,
        sequenceExtra: _sequenceExtra,
        captionLayers: _captions.ids,
        flowParams: _flowParams,
        volumeDb: _volumeDb,
        driven: _driven,
        reveal: {
          for (final entry in entries)
            entry.layer.internallayerId.toString(): filter
        },
        revealPicked: _revealPicked,
        compWidth: _revealCompWidth,
        compHeight: _revealCompHeight,
      );
      for (final row in rows) {
        // Nothing qualifies: leave the layer shut rather than opening it onto
        // a list of headings the reveal just said were empty.
        if (row.foldRows.isEmpty) continue;
        // In this order: `_setOpen` drops whatever reveal the layer was under,
        // which is exactly what a hand on the twirl should do and exactly what
        // this must not do to the reveal it is in the middle of setting.
        _setOpen(row.id, true);
        _revealed[row.id] = filter;
      }
    });
  }

  void _onRevealFilterRequested() {
    if (!mounted) return;
    _revealFiltered(_ui!, _ui!.revealFilter);
  }

  DateTime? _lastAudioReveal;
  int _audioRevealTaps = 0;

  /// One press of `L` on the selected layers: **L** opens their Audio group,
  /// **LL** opens the waveform lane inside it, **LLL** shuts them again
  /// (docs/07 §4.3).
  ///
  /// A layer with no sound is left alone rather than opened onto an Audio
  /// group it does not have — the same answer `M` gives a layer with no masks.
  /// Whether a layer carries sound is the cached probe the outline already
  /// uses, so this costs no bridge call.
  bool _revealAudioTap(LumitUiState ui) {
    final selected = ui.selectedLayerIds;
    if (selected.isEmpty) return false;
    final now = clock.now();
    final last = _lastAudioReveal;
    _audioRevealTaps = (last != null && now.difference(last) <= _revealWindow)
        ? _audioRevealTaps + 1
        : 1;
    _lastAudioReveal = now;

    setState(() {
      for (final entry in ui.model.layers) {
        if (!selected.contains(entry.layer.internallayerId)) continue;
        final id = entry.layer.internallayerId.toString();
        // Every tap starts from the layer closed, so the cycle shows exactly
        // what it says rather than adding to whatever was already open.
        _shutLayerDeep(id);
        _dropSelectionUnder(id);
        if (_audioRevealTaps >= 3) continue;
        if (!(_hasAudio[id] ?? false)) continue;
        _setOpen(id, true);
        _open.add(audioPath(id));
        if (_audioRevealTaps >= 2 && hasLayerWaveform(entry.info)) {
          _open.add(waveformPath(id));
        }
      }
      if (_audioRevealTaps >= 3) {
        _audioRevealTaps = 0;
        _lastAudioReveal = null;
      }
    });
    return true;
  }

  void _followScroll(ScrollController from, ScrollController to) {
    if (_syncingScroll || !from.hasClients || !to.hasClients) return;
    if ((to.offset - from.offset).abs() < 0.5) return;
    _syncingScroll = true;
    to.jumpTo(from.offset.clamp(0.0, to.position.maxScrollExtent));
    _syncingScroll = false;
  }

  @override
  void dispose() {
    _sourceWaves.dispose();
    _waveReads.clear();
    if (renameLayerInView == _renameInView) renameLayerInView = null;
    animatorsMovedNote.removeListener(_onAnimatorsMoved);
    _mixRetry?.cancel();
    _itemChanges?.cancel();
    _captions.removeListener(_onCaptions);
    _share.roster.removeListener(_onRoster);
    sayInHand(_keyStretch, const []);
    sayInHand(_barDrag, const []);
    _share.keys(const {});
    laneModes.removeListener(_onLaneMode);
    HardwareKeyboard.instance.removeHandler(_onKey);
    _ui?.workspace.presetApplied.removeListener(_onPresetApplied);
    _ui?.model.removeListener(_followRetime);
    _ui?.selectedLayers.removeListener(_followRetime);
    _ui?.cutClips.removeListener(_followRetime);
    _ui?.cutClip.removeListener(_followRetime);
    _ui?.selectedLayer.removeListener(_onPrimaryChanged);
    _ui?.selectedLayers.removeListener(_onLayerSelectionChanged);
    _ui?.renderTimings.removeListener(_onTimingsChanged);
    _ui?.revealPropertyRequest.removeListener(_onRevealRequested);
    _ui?.revealRowRequest.removeListener(_onRevealRowRequested);
    _ui?.revealFilterRequest.removeListener(_onRevealFilterRequested);
    _ui?.foldAllRequest.removeListener(_onFoldAllRequested);
    _ui?.selectPropertyRequest.removeListener(_onSelectPropertyRequested);
    _ui?.selectedProperties.removeListener(_followArtworkProperty);
    _ui?.cutClip.removeListener(_followArtworkClip);
    _ui?.cutCurveRequest.removeListener(_onSelectPropertyRequested);
    _ui?.cutClip.removeListener(_cutRows.followClip);
    if (_ui?.deleteClaim == _claimDelete) _ui!.deleteClaim = _priorDeleteClaim;
    if (_ui?.copyClaim == _claimCopy) _ui!.copyClaim = _priorCopyClaim;
    if (_ui?.pasteClaim == _claimPaste) _ui!.pasteClaim = _priorPasteClaim;
    if (_ui?.noteTimelineView == _rememberShownView) {
      _ui!.noteTimelineView = null;
    }
    // After the frame: the Easing panel listens to these, and it can't be asked
    // to rebuild while the tree is being taken down. A second Timeline may have
    // published its own by then, so only what's still this one's is cleared.
    final held = _ui;
    final span = held?.easingSpan.value;
    if (held != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (held.easingApply.value == _applyEasing) {
          held.easingApply.value = null;
        }
        if (held.easingKey.value?.apply == _applyKeyEase) {
          held.easingKey.value = null;
        }
        if (held.easingSpan.value == span) held.easingSpan.value = null;
      });
    }
    _ui?.selectedEffects.removeListener(_onEffectSelectionChanged);
    _ui?.playheadFrame.removeListener(_edgeFollow);
    _boundTools?.removeListener(_onToolChanged);
    _summaries.dispose();
    _zoomMotion.dispose();
    _barDrag.dispose();
    _layerDrag.dispose();
    _renameRequest.dispose();
    _liveResize.dispose();
    _rowSelection.dispose();
    _laneKeys.dispose();
    _laneMarquee.dispose();
    _markerPreview.dispose();
    _dropLanding.dispose();
    _vOutline.dispose();
    _vLane.dispose();
    _outlineSettled.dispose();
    _hLane.dispose();
    super.dispose();
  }

  /// A modified wheel over the lanes (docs/07 §4.6). Ctrl zooms time about the
  /// pointer — the frame under the cursor stays under it — and Shift scrolls
  /// sideways. A plain wheel is not touched here, so it still reaches the
  /// scrollable and moves the rows. Both modifiers are the user's to change.
  void _wheel(PointerScrollEvent event, double contentX, TimelineAxis axis) {
    final keymap = Provider.of<LumitUiState>(context, listen: false).keymap;
    if (keymap.wheelHeld(BridgeWheelAction.zoomTime)) {
      // What to hold still, in the numbers that are true *now*: which frame is
      // under the pointer, and where on screen the pointer is. The flight
      // re-applies these every tick, so the frame under the cursor stays under
      // it for the whole zoom rather than only at its ends.
      _zoomAnchorViewportX = contentX - (_hLane.hasClients ? _hLane.offset : 0);
      _zoomAnchorFrame = axis.frameAtExact(contentX);
      _zoomMotion.nudge(
        wheelDelta(event) < 0 ? 1.2 : 1 / 1.2,
        motion: _zoomFlight,
      );
      return;
    }
    if (keymap.wheelHeld(BridgeWheelAction.scrollSideways)) {
      _scrollBy(_hLane, wheelDelta(event));
    }
  }

  /// Whether the wheel is held on a modifier the lanes act on. Only then is
  /// the event claimed, so a plain wheel still scrolls the rows.
  bool _wheelClaimed() {
    final keymap = Provider.of<LumitUiState>(context, listen: false).keymap;
    return keymap.wheelHeld(BridgeWheelAction.zoomTime) ||
        keymap.wheelHeld(BridgeWheelAction.scrollSideways);
  }

  void _scrollBy(ScrollController c, double by) {
    if (!c.hasClients || by == 0) return;
    c.jumpTo((c.offset + by).clamp(0.0, c.position.maxScrollExtent));
  }

  void _panLanes(Offset delta) {
    _scrollBy(_hLane, -delta.dx);
    _scrollBy(_vLane, -delta.dy);
  }

  /// Zoom from somewhere other than the pointer — the bottom bar's slider —
  /// holding the **playhead** still (owner, 2026-08-06).
  ///
  /// A slider has no pointer to zoom about, so something has to be chosen, and
  /// the playhead is what the editor is working at: After Effects zooms its own
  /// timeline about the current-time indicator, and the middle of the scrollbar
  /// — which this held before — is a place nobody was looking at. In view, the
  /// playhead keeps *exactly* the screen position it has, so nothing under the
  /// eye moves; off view, it is brought to the middle, because a zoom that
  /// magnifies about something you cannot see leaves you nowhere.
  ///
  /// [fly] is false while the slider is being **dragged**: the drag is already
  /// the motion, and flying towards a target the finger moves every few
  /// milliseconds meant the lanes trailed the handle by a whole flight and the
  /// flight restarted before it ever arrived. A tap on the track, or the
  /// wheel, is a discrete jump and still flies.
  void _setZoom(double z, {bool fly = true}) {
    // While the slider is being dragged the anchor was chosen once, at the
    // start of the gesture, and holds to the end. Re-measuring it on
    // every drag update read the scroll offset before layout had corrected it
    // for the zoom just applied — a fresh zoom against a stale offset — and
    // each update re-anchored somewhere slightly wrong, which is what made
    // the lanes ping around under a dragged slider. The measured-once anchor
    // is exact: the flight (and the drag) re-applies the same fixed point
    // every tick, which is the invariant the whole mechanism is built on.
    if (!_zoomAnchorHeld) _anchorOnPlayhead();
    _zoomMotion.goTo(z, motion: fly ? _zoomFlight : MotionSpec.still);
  }

  /// The navigator asked for a window: `start` frames from the left, `span`
  /// frames across (T5).
  ///
  /// The strip draws the view and names what it wants; turning that into a
  /// magnification and an offset is this panel's job, because this panel owns
  /// both. The window's **left edge is the anchor** and is held for the length
  /// of the gesture ([_zoomAnchorHeld]), which is what makes dragging the
  /// window's right-hand end zoom about its left-hand one: the frame the eye is
  /// on stays exactly where it is while the span changes around it. The strip
  /// swaps the two ends over for the other handle by naming a different start.
  ///
  /// A pan only scrolls, so it can't change the zoom however many pointer
  /// moves it is made of. A zoom that is not changing does not notify, so
  /// there is no tick to carry the anchor into layout, and the offset is
  /// jumped straight to the frame instead.
  void _navigateTo(double start, double span, {required bool pan}) {
    if (_laneFrames <= 0 || span <= 0) return;
    if (pan) {
      _scrollFrameToLeftEdge(start);
      return;
    }
    _zoomAnchorFrame = start;
    _zoomAnchorViewportX = 0;
    _zoomAnchorHeld = true;
    final want = navigatorZoom(
      span: span,
      frames: _laneFrames,
      viewport: positionOf(_hLane)?.viewportDimension ?? _laneViewport,
      pad: _axisPad,
    ).clamp(1.0, _maxZoom);
    if ((want - _zoomMotion.target).abs() > 1e-9) {
      _setZoom(want, fly: false);
    } else {
      _scrollFrameToLeftEdge(start);
    }
  }

  bool _fitKeys(LumitUiState ui) {
    final ids = ui.selectedLayerIds;
    double? first, last;
    for (final entry in ui.model.layers) {
      if (ids.isNotEmpty && !ids.contains(entry.layer.internallayerId)) {
        continue;
      }
      for (final key in layerKeys(
        entry: entry,
        flowParams: entry.info.flow ? entry.layer.getFlowParams() : null,
        volumeDb: entry.info.volumeDb,
      )) {
        final frame = keyFrame(key, ui.model.fps);
        first = min(first ?? frame, frame);
        last = max(last ?? frame, frame);
      }
    }
    if (first == null || last == null) return false;
    final pad = max(2.0, (last - first) * 0.05);
    _zoomBeforeFit = null;
    _navigateTo(max(0.0, first - pad), last - first + pad * 2, pan: false);
    _zoomAnchorHeld = false;
    return true;
  }

  List<FoldItem> _graphViewButtons(BuildContext bar) {
    final t = ThemeScope.of(bar).theme;
    FoldItem button(String key, String glyph, String label,
            {required String tip,
            String? action,
            required bool on,
            double gap = 2,
            required VoidCallback onPressed}) =>
        FoldItem(
          label: label,
          icon: glyph_set.LumitIcon(glyph,
              size: iconSize, colour: on ? t.textPrimary : t.textSecondary),
          selected: on,
          onPressed: onPressed,
          child: Padding(
            padding: EdgeInsets.only(left: gap),
            child: LumitTooltip(
              message: tip,
              action: action,
              child: HouseButton(
                key: ValueKey<String>(key),
                small: true,
                frameless: true,
                padding: const EdgeInsets.symmetric(horizontal: 4),
                onPressed: onPressed,
                child: glyph_set.LumitIcon(glyph,
                    size: iconSize,
                    colour: on ? t.accent : t.textMuted,
                    semanticLabel: label),
              ),
            ),
          ),
        );
    final scopeTip = switch (_graphScope) {
      GraphScope.selected => l10n.tipGraphScopeSelected,
      GraphScope.layer => l10n.tipGraphScopeLayer,
      GraphScope.comp => l10n.tipGraphScopeComp,
    };
    return [
      ...graphKeyCommands(
        bar,
        t,
        lens: _graphLens,
        breakHandles: _graphBreakHandles,
        onToggleBreakHandles: () =>
            setState(() => _graphBreakHandles = !_graphBreakHandles),
        onInterp: _applyInterp,
        onTangentMode: _applyTangentMode,
        onOpenEasing: _openEasing,
      ),
      button(
          'graph-scope',
          switch (_graphScope) {
            GraphScope.selected => LumitIcons.selectedKey,
            GraphScope.layer => LumitIcons.layers,
            GraphScope.comp => LumitIcons.composition,
          },
          scopeTip,
          tip: scopeTip,
          gap: 12,
          on: _graphScope != GraphScope.selected,
          onPressed: () => setState(() => _graphScope = GraphScope
              .values[(_graphScope.index + 1) % GraphScope.values.length])),
      button('graph-autofit', LumitIcons.fit, l10n.graphAutoFit,
          tip: _graphAutoFit ? l10n.tipAutoFitOn : l10n.tipAutoFitOff,
          on: _graphAutoFit,
          onPressed: () => setState(() => _graphAutoFit = !_graphAutoFit)),
      button('graph-fit-selection', LumitIcons.frameAll, l10n.graphFitSelection,
          tip: l10n.tipFitSelection,
          action: 'graph.fit',
          on: false,
          onPressed: _fitGraph),
    ];
  }

  List<GraphChannel> _shownChannels(
      LumitUiState ui, List<GraphChannel> picked) {
    // With nothing picked, a selected layer's animated curves rather than an
    // empty plot; while retiming, the empty plot offers Retime instead.
    final scope = _graphScope == GraphScope.selected &&
            picked.isEmpty &&
            !_retiming &&
            ui.selectedLayerIds.isNotEmpty
        ? GraphScope.layer
        : _graphScope;
    _graphLayerFallback = scope != _graphScope;
    if (scope == GraphScope.selected) return picked;
    final layers = {
      ...ui.selectedLayerIds.map((id) => '$id'),
      for (final path in _selectedProperties)
        if (layerIdOfPath(path) case final id?) id,
    };
    final paths = {..._selectedProperties};
    for (final entry in ui.model.layers) {
      final id = entry.layer.internallayerId.toString();
      if (scope == GraphScope.layer && !layers.contains(id)) continue;
      final clipPick = ui.cutClip.value;
      final clips = [
        for (final clip in entry.cutInfo?.clips ?? entry.info.clips)
          if (scope == GraphScope.comp || clipPick?.clip == clip.id) clip,
      ];
      final rows = [
        ...layerFoldRows(entry: entry, open: everyFoldPath, hasAudio: true,
            volumeDb: entry.info.volumeDb),
        for (final clip in clips)
          if (clip.retimed || clip.effects.isNotEmpty)
            ...clipFoldRows(clip: clip, open: everyFoldPath, programmeLayer: entry),
      ];
      for (final row in rows) {
        if (laneKeysOf(row).isNotEmpty ||
            foldRowScalar(row) is BridgeScalar_Expression) {
          paths.add(foldRowPath(id, row));
        }
      }
    }
    return _channelsFor(ui, paths.toList());
  }

  void _pickGraphProperty(String path) {
    setState(() {
      if (!isModifiedClick) _selectedProperties.clear();
      if (!_selectedProperties.contains(path)) _selectedProperties.add(path);
    });
  }

  void _pickKeyRows(List<GraphChannel> shown) {
    if (_graphLayerFallback) return;
    for (final id in _graphKeySelection) {
      final hash = id.lastIndexOf('#');
      if (hash <= 0) continue;
      for (final channel in shown) {
        if (channel.id == id.substring(0, hash) &&
            !_selectedProperties.contains(channel.path)) {
          _selectedProperties.add(channel.path);
        }
      }
    }
  }

  void _fitGraph({bool everything = false}) {
    final pane = _graphPane.currentState;
    final span = pane?.fitSelection(everything: everything);
    final fps = _ui?.model.fps ?? 0;
    final viewport = positionOf(_hLane)?.viewportDimension ?? _laneViewport;
    if (span == null || fps <= 0 || viewport <= graphGutterWidth) {
      pane?.fitNow();
      return;
    }
    final frames = (span.$2 - span.$1) * fps;
    final margin = frames * 0.06;
    _navigateTo(
      max(0.0, span.$1 * fps - margin),
      (frames + margin * 2) * viewport / (viewport - graphGutterWidth),
      pan: false,
    );
    _zoomDragEnd();
  }

  void _scrollFrameToLeftEdge(double frame) {
    final position = positionOf(_hLane);
    if (position == null || _laneFrames <= 0) return;
    final span = position.viewportDimension +
        position.maxScrollExtent -
        _axisPad * 2;
    if (span <= 0) return;
    _hLane.jumpTo((_axisPad + frame * span / _laneFrames)
        .clamp(0.0, position.maxScrollExtent));
  }

  bool _zoomAnchorHeld = false;

  void _zoomDragStart() {
    _anchorOnPlayhead();
    _zoomAnchorHeld = true;
  }

  void _zoomDragEnd() {
    _zoomAnchorHeld = false;
  }

  /// The graph's `Ctrl`+middle-button drag: the time axis zoomed by [factor],
  /// at once, about the frame under the drag's start, which [anchorX] names in
  /// content pixels on the drag's first call.
  void _zoomGraphTime(double factor, double? anchorX, TimelineAxis axis) {
    if (anchorX != null) {
      _zoomAnchorViewportX = anchorX - (_hLane.hasClients ? _hLane.offset : 0);
      _zoomAnchorFrame = axis.frameAtExact(anchorX);
      _zoomAnchorHeld = true;
    }
    _zoomMotion.goTo((_zoomMotion.target * factor).clamp(1.0, _maxZoom),
        motion: MotionSpec.still);
  }

  /// Point the flight's anchor at the playhead — held where it is if it is on
  /// screen, brought to the middle if it is not.
  ///
  /// The per-frame width is derived from the scroll position's own content
  /// extent when it has one — the same numbers `zoomAnchorOffset` applies the
  /// anchor with — so the point measured here is exactly the point the layout
  /// puts back. A width from anywhere else (the build-time viewport cache)
  /// disagrees by a little at every zoom, and the disagreement is a
  /// systematic drift that grows with magnification.
  void _anchorOnPlayhead() {
    final viewport =
        _hLane.hasClients ? _hLane.position.viewportDimension : _laneViewport;
    final offset = _hLane.hasClients ? _hLane.offset : 0.0;
    final perFrame = _hLane.hasClients && _laneFrames > 0
        ? max(
                0.0,
                _hLane.position.viewportDimension +
                    _hLane.position.maxScrollExtent -
                    _axisPad * 2) /
            _laneFrames
        : _perFrameNow;
    final playhead = (_ui?.playheadFrame.value ?? 0).toDouble();
    _zoomAnchorFrame = playhead;
    final x = _axisPad + playhead * perFrame - offset;
    _zoomAnchorViewportX =
        perFrame > 0 && x >= 0 && x <= viewport ? x : viewport / 2;
  }

  /// Whether a pull-back to the ceiling is already booked, so a run of builds
  /// books one rather than one each.
  bool _pullingBackZoom = false;

  /// Bring a zoom that is past the composition's ceiling back to it, once this
  /// frame has been painted. Called from build, which is why it defers: see the
  /// note at the call site.
  void _pullZoomBackToCeiling() {
    if (_pullingBackZoom || _zoomMotion.target <= _maxZoom) return;
    _pullingBackZoom = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _pullingBackZoom = false;
      if (mounted && _zoomMotion.target > _maxZoom) _setZoom(_maxZoom);
    });
  }

  /// Hand the anchor to the scroll, for the layout that follows this tick.
  ///
  /// Every tick, because the lanes are growing the whole way through the flight
  /// — hold the offset still instead and the anchor slides out from under the
  /// cursor. The scroll applies it while it is being laid out, so the offset and
  /// the width it belongs to are never out of step (see
  /// `widgets/zoom_anchored_scroll.dart`); this used to jump the controller from
  /// here, which is what made the scrollbar's thumb twitch through a zoom.
  ///
  /// **No `setState`.** The lane side listens to [_zoomMotion] itself, so a
  /// tick rebuilds the lanes and nothing else; calling `setState` here rebuilt
  /// the outline's every row, and the bridge reads that come with it, once per
  /// animation frame.
  void _onZoomTick() {
    if (_laneFrames <= 0) return;
    _hLane.hold(ZoomAnchor(
      frame: _zoomAnchorFrame,
      viewportX: _zoomAnchorViewportX,
      frames: _laneFrames,
      pad: _axisPad,
    ));
  }

  UuidValue? _shownComp;

  void _rememberView(UuidValue? comp) {
    final position = positionOf(_hLane);
    if (comp == null || position == null) return;
    final extent = position.maxScrollExtent;
    _ui?.rememberCompView(
      comp.toString(),
      zoom: _zoomMotion.target,
      // A fraction of the scrollable range rather than a pixel offset: the
      // panel may be a different width when the user comes back, and it is
      // the stretch of time they were looking at that they want back.
      scroll: extent > 0 ? (position.pixels / extent).clamp(0.0, 1.0) : 0.0,
      scrollY: positionOf(_vOutline)?.pixels,
    );
  }

  void _rememberShownView() => _rememberView(_shownComp);

  /// The panel is on its way out, and its scroll positions are still attached
  /// here, which they are not by `dispose`.
  @override
  void deactivate() {
    _rememberShownView();
    super.deactivate();
  }

  /// This panel's half of "a composition remembers where you were":
  /// the magnification and how far the lanes are scrolled. The shell holds the
  /// other half, the playhead, because that is not the Timeline's alone.
  ///
  /// Called from `build`, which is the one moment both comps are known and
  /// nothing has moved yet: the controllers still hold the outgoing comp's
  /// view, so it is written down exactly as it was left. Putting the incoming
  /// one back has to wait for layout — twice. The zoom's ceiling and the
  /// lanes' scrollable range are both worked out from the new comp's length,
  /// which is not known until it has been laid out once; and the zoom itself
  /// changes that range again, so the offset can only be trusted after the
  /// layout the zoom causes.
  void _noticeFrontedComp(LumitUiState ui, CompositionReference? comp) {
    final now = comp?.internalid;
    if (now == _shownComp) return;
    final was = _shownComp;
    _shownComp = now;
    if (_share.active) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _publishRowSelection();
      });
    }
    _rememberView(was);
    if (now == null) return;
    final view = ui.compViews[now.toString()];
    if (view == null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _shownComp != now) return;
      final rows = positionOf(_vOutline);
      rows?.jumpTo(view.scrollY.clamp(0.0, rows.maxScrollExtent));
      // Not "the zoom before a fit": that belonged to the comp just left.
      _zoomBeforeFit = null;
      _setZoom(view.zoom.clamp(1.0, _maxZoom), fly: false);
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted || _shownComp != now) return;
        final position = positionOf(_hLane);
        if (position == null) return;
        // The zoom's own anchor has been spent by the layout just done; let
        // go of any that is somehow still pending rather than have it pull
        // the offset back off the restored one.
        _hLane.release();
        _hLane.jumpTo(view.scroll * position.maxScrollExtent);
      });
    });
  }

  /// Which layer index a Project-panel drop landed on. The stack starts below
  /// the pinned toolbar and column header and scrolls under them, so the drop
  /// is measured in stack space; the slot is then read back as an index into
  /// the whole comp, because the rows on screen may be a filtered subset.
  ///
  /// [density] is handed in rather than read from a context: this is geometry,
  /// called from a drop callback, and the panel already has the theme in hand
  /// where the gesture is wired up.
  int _dropIndex(LumitUiState ui, List<BridgeLayerEntry> layers,
      List<double> heights, Offset global, DensityTokens density) {
    final box = _dropArea.currentContext?.findRenderObject();
    if (box is! RenderBox) return 0;
    // Everything above the stack: the navigator strip and its hairline (T5),
    // then the two chrome rows — the same pair the lane side spends on its
    // ruler, which is exactly what `density.ruler` is. Both are taken off, or
    // a drop lands a row above where it was let go.
    final y = box.globalToLocal(global).dy -
        density.navigatorBand -
        density.ruler +
        (_vLane.hasClients ? _vLane.offset : 0);
    final slot = layerDropSlot(heights, y);
    if (slot >= layers.length) return ui.model.layers.length;
    final id = layers[slot].layer.internallayerId;
    final at = ui.model.layers.indexWhere((e) => e.layer.internallayerId == id);
    return at < 0 ? 0 : at;
  }

  String? _replacing;

  _DropLanding? _dropLandingOf(LumitUiState ui, Object? data, Offset global,
      List<double> heights, List<SnapTarget> Function() snap,
      DensityTokens density) {
    final box = _laneContent.currentContext?.findRenderObject();
    if (box is! RenderBox || !box.hasSize) return null;
    final fps = ui.model.fps;
    final frames = max(1, _laneFrames);
    final still = (5 * fps).round();
    final run = !HardwareKeyboard.instance.isShiftPressed &&
        data is FootageDragData &&
        data.footage.length > 1;
    int footageFrames(FootageReference f) {
      final facts = ui.itemFacts(f);
      if (facts == null || LumitUiState.framesOf(facts) <= 1) {
        return run ? still : frames;
      }
      final seconds = facts.duration.num / max(1, facts.duration.den);
      return max(1, (seconds * fps).round());
    }

    final (length, label) = switch (data) {
      FootageDragData(:final footage, :final label) => (
          run
              ? footage.fold<int>(0, (n, f) => n + footageFrames(f))
              : footage.fold<int>(0, (n, f) => max(n, footageFrames(f))),
          label,
        ),
      CompDragData(:final comp, :final label) => (
          _dropCompFrames ??= comp.durationFrames().toInt(),
          label,
        ),
      SolidDragData(:final label) => (frames, label),
      TemplateDragData(:final label, :final seconds) => (
          seconds > 0 ? (seconds * fps).round() : still,
          label,
        ),
      _ => (-1, ''),
    };
    if (length < 0) return null;
    final local = box.globalToLocal(global);
    final scrolled = _vLane.hasClients ? _vLane.offset : 0.0;
    final slot = layerDropSlot(heights, local.dy - density.ruler + scrolled);
    final top = heights.take(slot).fold<double>(0, (a, h) => a + h) - scrolled;
    final axis = TimelineAxis(
        frames: _laneFrames, width: _laneViewport * _zoom, inset: _axisPad);
    final overLanes = local.dx - (_hLane.hasClients ? _hLane.offset : 0) >= 0;
    final snapped = overLanes
        ? snappedDelta(
            rawFrames: axis.frameAtExact(local.dx),
            perFrame: axis.perFrame,
            sources: [0, length.toDouble()],
            targets: snap(),
            magnet: _magnet &&
                !snapSuspended(
                    controlPressed: HardwareKeyboard.instance.isControlPressed),
          )
        : (delta: ui.playheadFrame.value, caught: null);
    return (
      frame: snapped.delta.clamp(0, frames - 1),
      length: length,
      top: top,
      label: label,
      caught: snapped.caught,
    );
  }

  Widget _dropGhost(LumitTheme t, _DropLanding landing) {
    final axis = TimelineAxis(
        frames: _laneFrames, width: _laneViewport * _zoom, inset: _axisPad);
    final length = min(landing.length, _laneFrames - landing.frame);
    final caught = landing.caught;
    return Stack(
      children: [
        Positioned(
          key: const ValueKey<String>('tl-drop-landing'),
          left: axis.xOf(landing.frame.toDouble()),
          top: landing.top + 1,
          width: max(2.0, length * axis.perFrame),
          height: max(2.0, t.density.laneRow - 2),
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 6),
            alignment: Alignment.centerLeft,
            decoration: BoxDecoration(
              color: t.accent.withValues(alpha: 0.16),
              border: Border.all(color: t.accent, width: 1.5),
              borderRadius: BorderRadius.circular(clipRadius(t)),
            ),
            child: Text(landing.label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: t.small.copyWith(color: t.textPrimary)),
          ),
        ),
        if (caught != null)
          Positioned(
            left: axis.xOf(caught.frame) - 0.5,
            top: 0,
            bottom: 0,
            width: 1,
            child: ColoredBox(color: t.accent),
          ),
      ],
    );
  }

  LayerReference? _addAt(CompositionReference comp, int frame,
      LayerReference Function() make) {
    LayerReference? placed;
    try {
      asOneUndoStep(context.read<LumitState>().project, () {
        final layer = make();
        startLayersAt(comp, [layer], frame);
        placed = layer;
      });
    } catch (_) {}
    return placed;
  }

  BridgeLayerEntry? _layerUnder(List<BridgeLayerEntry> layers,
      List<double> heights, Offset global, DensityTokens density) {
    final box = _dropArea.currentContext?.findRenderObject();
    if (box is! RenderBox) return null;
    final y = box.globalToLocal(global).dy -
        density.navigatorBand -
        density.ruler +
        (_vLane.hasClients ? _vLane.offset : 0);
    if (y < 0) return null;
    var bottom = 0.0;
    for (var i = 0; i < layers.length && i < heights.length; i++) {
      bottom += heights[i];
      if (y < bottom) return layers[i];
    }
    return null;
  }

  /// The gutter down the right of a scrollable half: a block level with that
  /// half's header (After Effects keeps the same reserved corner), then the
  /// scrollbar itself. Reserved whether or not a thumb shows, so the columns
  /// do not shift when the view changes.
  Widget _scrollGutter(
    LumitTheme t, {
    required ScrollController controller,
    required List<Widget> header,
    required bool showThumb,
  }) =>
      SizedBox(
        width: scrollGutterWidth,
        child: Column(
          children: [
            ...header,
            Expanded(
              child: showThumb
                  ? GutterScrollbar(controller: controller)
                  : const SizedBox.expand(),
            ),
          ],
        ),
      );

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context);
    _bindTools(ui);
    // Read once, into a field, so the toggles that consume it do not each
    // look it up as the pointer moves over the bar.
    _chromeLabels = ui.workspace.interface.chromeLabels;
    final comp = ui.selectedComp;
    _noticeFrontedComp(ui, comp);
    if (comp == null) {
      // Footage dropped with nothing open offers to make the composition it
      // would go in — the same gesture the Project panel's New composition
      // button takes, so "drag a clip in and start" works from either side
      // rather than dead-ending on a placeholder.
      return EmptyTimelineDrop(state: Provider.of<LumitState>(context));
    }
    // Everything this panel draws comes from the read model: zero
    // bridge calls per rebuild. The ListenableBuilder repaints the panel when
    // the model refreshes — which happens once per committed change.
    return ListenableBuilder(
      listenable: Listenable.merge([ui.model, ui.cutClip, if (widget.cutLanes != null) ui.focusedTimelineLayers]),
      builder: (context, _) => _body(context, ui, comp),
    );
  }

  /// The work area, in frames, read once for the whole panel, and
  /// once per document *revision*, not per rebuild: `workAreaFrames` is two
  /// to four bridge calls, and only an edit can change its answer.
  ({int start, int end, bool whole}) _workOf(
      LumitUiState ui, CompositionReference comp) {
    final revision = ui.model.revision;
    if (_workArea == null || revision != _workRevision || comp != _workComp) {
      _workRevision = revision;
      _workComp = comp;
      _workArea = workAreaFrames(comp);
    }
    return _workPreview.value ?? _workArea!;
  }

  Widget _body(
      BuildContext context, LumitUiState ui, CompositionReference comp) {
    if (widget.cutLanes case final buildCut? when !_graph) {
      _lastLayers = ui.model.heldLayers;
      return buildCut(_cutRows);
    }
    // A node graph has no layers (docs/impl/node-graph-comp.md §4.4), so the
    // Timeline draws its canvas instead, under the comp tabs and the ruler.
    // The tabs are the way back out. The fact is the read model's, so this
    // costs no call.
    if (ui.model.isNodeGraph) {
      final t = ThemeScope.of(context).theme;
      final frames = ui.model.durationFrames;
      final work = _workOf(ui, comp);
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          CompTabsFrb(
            state: Provider.of<LumitState>(context, listen: false),
            uiState: ui,
            onExport: () => exportFrb(context),
          ),
          LayoutBuilder(builder: (context, box) {
            final axis = TimelineAxis(frames: frames, width: box.maxWidth);
            return Stack(
              children: [
                Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    SizedBox(
                      height: t.density.ruler,
                      child: TimelineRuler(
                        comp: comp,
                        axis: axis,
                        fps: ui.model.fps,
                        height: t.density.ruler,
                        work: work,
                        onSeek: (f) => ui
                            .scrubTo(f.clamp(0, frames == 0 ? 0 : frames - 1)),
                        onWorkArea: (span) {
                          comp.setWorkArea(span: span);
                          setState(() {});
                        },
                        onWorkPreview: (span) => _workPreview.value = span,
                        onMarkersChanged: () => setState(() {}),
                        cache: TimelineCacheBar(
                            comp: comp,
                            axis: axis,
                            revision: _cacheRevision!),
                      ),
                    ),
                    GraphBoxLanes(
                        comp: comp, frames: frames, width: box.maxWidth),
                  ],
                ),
                PlayheadOverlay(playhead: ui.playheadFrame, xOf: axis.xOf),
              ],
            );
          }),
          if (!panelVisible(ui.split, Panel.graph))
            Expanded(child: CompGraphPanel(comp: comp, host: Panel.timeline)),
        ],
      );
    }
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    _zoomFlight = scope.motion.zoom;
    _axisPad = TimelineAxis.padFor(t);
    // The columns actually drawn. The render-time column is only there while
    // something is being measured: switched off it takes no width, no
    // header and no cells — a column of blanks is not a column, and the outline
    // is short of room as it is. Everything downstream — the header, the rows,
    // the fold-out's value and render-time cells, the outline's own width —
    // works from these rather than from the stored order, so the geometry
    // follows in one place.
    final measuring = ui.renderTimings.measuring;
    bool drawn(TimelineGroup group) =>
        (measuring || group != TimelineGroup.timings) &&
        !_hiddenGroups.contains(group);
    final groupOrder = [
      for (final group in _groupOrder)
        if (drawn(group)) group
    ];
    final frames = ui.model.durationFrames;
    final (fpsNum, fpsDen) = ui.model.fpsExact;
    final needle = _search.trim().toLowerCase();
    // Every layer, not the filtered list: a bar hidden by the search box still
    // has ends, and they must be known the moment it comes back. Ahead of the
    // view below, because the mix mark this reads is what decides the Sound
    // mix row and what the fold takes.
    _refreshBounds(ui.model, fpsNum, fpsDen);
    // Where the comp's groups land on its rows: the header each
    // carrier layer draws, and the members a shut fold takes off the list —
    // both from one walk, so the two halves cannot disagree about how many
    // rows there are.
    final folds = groupFolds(
        groups: ui.model.groups, folded: _foldedGroups, fxOpen: _openGroupFx);
    final mixRow = !_graph && _soundMix;
    _mixRowShown = mixRow;
    // The Audio layers fold under the Sound mix row unless its twirl is open
    // (docs/09 §1); the Audio timeline panel is where they are worked on. The
    // fold follows the row: where no row stands there is no twirl to bring
    // them back, so graph view keeps them in the stack.
    final view = timelineViewLayers(
        layers: ui.model.layers,
        audioTimeline: false,
        mixOpen: !mixRow || _mixPeek,
        hasAudio: _hasAudio,
        hasPicture: _hasPicture);
    final layers = [
      for (final e in view.shown)
        if ((needle.isEmpty || e.info.name.toLowerCase().contains(needle)) &&
            !(_hideShy && e.info.switches.shy) &&
            !folds.hidden.contains(e.layer.internallayerId.toString()))
          e,
    ];
    // Whether the matte column is carrying its two mode toggles' room: it does
    // while some visible row has a matte set, and not otherwise — a
    // comp with no mattes would else read as a 28px hole between every matte
    // face and the blend column beside it. Read off the list already in hand,
    // once for the panel, and handed to the header and the rows alike so the
    // two cannot disagree.
    final anyMatte = layers.any((e) => e.info.matte != null);
    final groupWidths = {
      for (final entry in _groupWidths.entries)
        if (drawn(entry.key))
          entry.key: entry.value +
              (entry.key == TimelineGroup.compose && anyMatte
                  ? matteToggleWidth
                  : 0),
    };
    // Every layer, not the list: which view a layer is in is decided by
    // the probes, so an unprobed layer would never reach the view that
    // wants it.
    _refreshAudio(ui.model.layers);
    _lastLayers = layers;
    if (widget.cutLanes == null) {
      laneModes.stackDefault = _waveformStyle.needsBands;
      _queueWaveRefresh();
    }
    // What each layer is, decided **once for the whole panel** and read by
    // everything below — the outline, the lanes, the drag maths and the row
    // seams alike. It used to be worked out four times over from the same
    // three inputs, once per reader.
    //
    // **One answer for both views**: the graph's own filtered outline is gone
    // and its outline is the Layers outline, identical — so there is no second
    // row model to keep in step with this one.
    _cutRows.refreshArtworkReveals();
    _clipBindings.removeWhere((pick, _) {
      final prefix = clipFoldPrefix(pick.clip);
      return pick.layer.internalcompId != comp.internalid ||
          (!_open.contains(prefix) && !_cutRows.hasReveal(prefix));
    });
    final rows = layerRows(
        layers: layers,
        selectedClip: ui.cutClip.value,
        cutClips: _cutRows.openedClips,
        clipArtwork: widget.cutLanes == null ? _clipBindingFor : null,
        cutClipReveal: _cutRows.clipReveal,
        cutLayout: widget.cutLanes != null,
        revealedClips: _cutRows.revealedClips,
        open: _open,
        defaultClipTransform: _cutRows.defaultTransform,
        rowHeight: t.density.laneRow,
        hasAudio: _hasAudio,
        hasPicture: _hasPicture,
        sequenceExtra: _sequenceExtra,
        captionLayers: _captions.ids,
        flowParams: _flowParams,
        volumeDb: _volumeDb,
        driven: _driven,
        busNames: {
          for (final l in ui.model.layers)
            if (l.info.kind == BridgeLayerKind.bus)
              l.layer.internallayerId.toString(): l.info.name,
        },
        reveal: _animatedOnly ? everyLayerKeyframed : _revealed,
        revealShut: _revealShut,
        revealPicked: _revealPicked,
        groupHeaders: folds.headers,
        compWidth: _revealCompWidth,
        compHeight: _revealCompHeight);
    if (_foldToShow case final path?) {
      _foldToShow = null;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _scrollToFold(rows, path);
      });
    }
    _shownRows = rows;
    if (_layerToShow case final id?) {
      _layerToShow = null;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _scrollToLayer(id);
      });
    }

    // The property rows on screen, in display order — what a Shift+click
    // range runs along — and the graph channels the selection resolves to,
    // each with its stroke colour for the outline's labels to match.
    //
    // Headings are in the list too: an effect's heading is a row that can be
    // picked (and copied), so a Shift+click has to be able to run over one.
    // Waveforms are not a row anything selects.
    _visiblePropertyPaths = [
      for (final layer in rows)
        for (final row in layer.drawnRows)
          if (row is! FoldWaveformRow) layer.pathOf(row),
    ];
    // How many diamonds each of those rows draws, so a click on a property's
    // *name* can take its keys with it without walking the model again from a
    // callback that has no rows to hand. Read off the same rows the lanes draw
    // from, so the two cannot disagree about how many keys a row has.
    _visibleKeyCounts = {
      for (final layer in rows)
        for (final row in layer.drawnRows)
          if (row is! FoldWaveformRow)
            layer.pathOf(row): layer.keysOf(row).length,
    };
    final channels = _channelsFor(ui, _selectedProperties);
    _publishKeyEase(ui, channels);
    final work = _workOf(ui, comp);
    // The block heights, as a plain list. Still needed even though the rows
    // now carry their own height: a drag measures its travel against the
    // *stack* ([layerDragTarget]), a drop reads a slot out of it
    // ([layerDropSlot]) and [LayerDragSlide] slides one block by the ones it
    // passes — all three want every height, not this row's.
    final blockHeights = [for (final row in rows) row.height];
    final graphColours = _colourOfChannels(channels);
    // The rows read the selection off the notifier, so it has to be current
    // before they build. Marking a descendant dirty from here is legal — it is
    // inside this build's own scope — and harmless, since the subtree is about
    // to be built anyway.
    _publishRowSelection(graphColours);
    // And the same for the lanes, so every rule that still edits the key set
    // inside a `setState` reaches them without saying so itself.
    _publishLaneKeys();

    List<SnapTarget> dropSnap() => _dropSnap ??= timelineSnapTargets(
          rows: rows,
          comp: comp,
          playhead: ui.playheadFrame,
          work: work,
          fps: ui.model.fps,
        );

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CompTabsFrb(
          state: Provider.of<LumitState>(context, listen: false),
          uiState: ui,
          // The File menu's own command, not a second route to the dialog:
          // one function decides what "export" means (a reason that applies
          // to commands as much as to strings).
          onExport: () => exportFrb(context),
          mode: _mode,
          onMode: _setMode,
          title: widget.cutLanes == null ? null : l10n.panelNleTimeline,
        ),
        Expanded(
          // Dropping footage from the Project panel adds it as a layer, and
          // dropping a composition nests it as a Precomp layer. The target
          // wraps the whole body — outline and layer area both — because
          // "onto the Timeline" is what the gesture means; asking the user to
          // hit one half of it would be a rule with no reason behind it.
          // `Object` with a filter, because a DragTarget accepts exactly one
          // payload type and this drop honestly takes two.
          child: DragTarget<Object>(
            onWillAcceptWithDetails: (details) =>
                details.data is FootageDragData ||
                details.data is CompDragData ||
                details.data is SolidDragData ||
                details.data is TemplateDragData,
            onMove: (details) {
              final over = HardwareKeyboard.instance.isAltPressed
                  ? _layerUnder(layers, blockHeights, details.offset, t.density)
                  : null;
              final id = over?.layer.internallayerId.toString();
              if (id != _replacing) {
                setState(() => _highlighted = _replacing = id);
              }
              _dropLanding.value = id != null
                  ? null
                  : _dropLandingOf(ui, details.data, details.offset,
                      blockHeights, dropSnap, t.density);
            },
            onLeave: (_) {
              _dropLanding.value = null;
              _dropSnap = null;
              _dropCompFrames = null;
              if (_replacing != null) {
                setState(() => _highlighted = _replacing = null);
              }
            },
            onAcceptWithDetails: (details) {
              _replacing = null;
              final frame = _dropLandingOf(ui, details.data, details.offset,
                          blockHeights, dropSnap, t.density)
                      ?.frame ??
                  ui.playheadFrame.value;
              _dropLanding.value = null;
              _dropSnap = null;
              _dropCompFrames = null;
              if (HardwareKeyboard.instance.isAltPressed) {
                final over = _layerUnder(
                    layers, blockHeights, details.offset, t.density);
                final item = switch (details.data) {
                  FootageDragData(:final footage) =>
                    ItemReference.footage(footage.first),
                  CompDragData(comp: final dropped) =>
                    ItemReference.composition(dropped),
                  SolidDragData(:final solid) => ItemReference.solid(solid),
                  _ => null,
                };
                if (over != null && item != null) {
                  final picked = ui.selectedLayerIds
                      .contains(over.layer.internallayerId);
                  final state = Provider.of<LumitState>(context, listen: false);
                  replaceLayerSources(
                      state,
                      (picked ? selectedEntries(ui) : [over])
                          .where(canReplaceSource)
                          .toList(),
                      item);
                  return;
                }
              }
              // Where the pointer let go, not the top of the stack: dropping
              // between two layers means "here", and a stack that ignores it
              // has to be re-sorted by hand after every drop.
              final at = _dropIndex(
                  ui, layers, blockHeights, details.offset, t.density);
              final inserted = <LayerReference>[];
              switch (details.data) {
                case FootageDragData(:final footage):
                  final placed = comp.addFootageLayers(
                      footage: footage,
                      asSequence: _videoAsSequence(context),
                      row: at,
                      arrival: ui.streamsArrival,
                      endToEnd: !HardwareKeyboard.instance.isShiftPressed,
                      lightNames: modelLightNames(),
                      startFrame: frame);
                  inserted.addAll(placed);
                  showDroppedModelSettingsFrb(context, placed);
                case CompDragData(comp: final dropped):
                  final layer = comp.addPrecompLayer(comp: dropped, row: at, startFrame: frame);
                  if (layer != null) inserted.add(layer);
                case SolidDragData(:final solid):
                  final layer = _addAt(comp, frame, () => comp.addSolidItemLayer(solid: solid, row: at));
                  if (layer != null) inserted.add(layer);
                case TemplateDragData(:final path):
                  placeTemplateInTimeline(
                      Provider.of<LumitState>(context, listen: false),
                      ui,
                      comp,
                      path,
                      row: at,
                      atFrame: frame);
              }
              ui.model.refresh();
              ui.selectPlacedLayers(inserted);
            },
            builder: (context, candidate, _) => Container(
              key: _dropArea,
              // A live outline while something is over it, so the drop is
              // visibly going to land rather than being taken on faith. Always
              // a decoration, only its border coming and going: a decoration
              // that appears adds a box above the lanes, which rebuilds them
              // and throws the scroll back to the start of the comp.
              foregroundDecoration: BoxDecoration(
                border: candidate.isEmpty
                    ? null
                    : Border.all(
                        color: ThemeScope.of(context).theme.accent, width: 2),
              ),
              child: LayoutBuilder(
                builder: (context, constraints) {
                  // A panel narrower than the outline's columns shows a
                  // horizontally-scrolling slice of them rather than the
                  // overflow stripe — the same answer the Timeline toolbar
                  // gives — keeping the lanes at least a working sliver.
                  // The outline is as wide as its groups make it, and counts
                  // its own scroll gutter so the columns keep their places
                  // when the view changes.
                  final columnsWidth = outlineWidthOf(groupWidths);
                  final outlineViewport = (constraints.maxWidth - 120)
                      .clamp(120.0, columnsWidth + scrollGutterWidth);
                  final outlineWidth = columnsWidth;
                  // The axis spans the lane viewport times the zoom: at 1 the
                  // whole comp fits the panel (the Viewer's fit-to-panel
                  // habit); zoomed in, the lanes scroll under the bottom
                  // bar's scrollbar.
                  final laneViewport = (constraints.maxWidth -
                          outlineViewport -
                          scrollGutterWidth)
                      .clamp(1.0, 1e6);
                  _laneFrames = frames;
                  // A different comp is a different ceiling; a zoom already
                  // past the new one is pulled back to it rather than left
                  // showing fewer frames than the slider's end promises.
                  //
                  // **After this frame, not during it.** The pull-back is a
                  // zoom like any other, and a zoom notifies its listeners —
                  // which with motion turned off in Settings happens the
                  // instant it is asked for, i.e. inside this build, which is
                  // `setState` during build and an outright crash.
                  _zoomMotion.max = _maxZoom;
                  _pullZoomBackToCeiling();
                  // How wide the lanes are is how many buckets a waveform wants.
                  // Measured here because this is where it is known; acted
                  // on after the frame, since a build must not start one.
                  //
                  // The axis and the work area's pixels are *not* worked out
                  // here any more: they belong to the zoom, and the zoom only
                  // rebuilds the lane side, so they are worked out
                  // inside that half's builder below.
                  if (_laneViewport != laneViewport) {
                    _laneViewport = laneViewport;
                    WidgetsBinding.instance.addPostFrameCallback((_) {
                      if (mounted) _refreshPeaks(_lastLayers);
                    });
                  }

                  // **Not** wrapped in a playhead listener. Every layer row and
                  // every bar used to rebuild each time the playhead moved —
                  // sixty times a second during playback, growing with the layer
                  // count, and asking the engine for each layer's name and span
                  // again every time. Only two things actually care where the
                  // playhead is: the line itself, and the razor (which reads it
                  // when clicked). Both listen for themselves now.
                  //
                  // **The trackpad is the exception, and it has to be**: a
                  // two-finger scroll on a Mac arrives as a pan *gesture*, not
                  // as the wheel's pointer signal, so an empty `dragDevices`
                  // set — which is what this was — left the panel unscrollable
                  // by trackpad while the wheel worked perfectly. Nobody with a
                  // mouse could see it. Allowing exactly `trackpad` here scrolls
                  // on two fingers and still leaves a click-drag to the marquee
                  // (a click-drag is a pointer drag, not a pan-zoom); the
                  // editing recognisers over these surfaces exclude the
                  // trackpad in turn, so they cannot take it back
                  // (`dragDevices` in widgets/controls.dart).
                  return ScrollConfiguration(
                    behavior: ScrollConfiguration.of(context).copyWith(
                        dragDevices: const {PointerDeviceKind.trackpad},
                        // macOS bounces past the ends by default, and the
                        // other half stops there, so the rows come apart.
                        physics: const ClampingScrollPhysics(),
                        scrollbars: false),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        // **The outline redraws under a seam drag** (T4): while
                        // a seam is in hand this half is built at the live
                        // width, so the Layers column's names widen with the
                        // gesture and a switch column's cells go away as the
                        // seam passes them. Only this half listens — nothing
                        // right of the seam depends on a column width, and
                        // rebuilding the lanes and bars per pointer move is
                        // what made this drag lag when it was tried before.
                        ValueListenableBuilder<
                            MapEntry<TimelineGroup, double>?>(
                          valueListenable: _liveResize,
                          builder: (context, live, _) {
                            final widths =
                                _liveWidths(groupWidths, live, anyMatte);
                            return _outlineHalf(context, ui, comp,
                                rows: rows,
                                layers: layers,
                                mixRow: mixRow,
                                folded: view.folded.length,
                                blockHeights: blockHeights,
                                groupOrder: groupOrder,
                                groupWidths: widths,
                                matteToggles: anyMatte,
                                graphColours: graphColours,
                                outlineViewport: outlineViewport,
                                channels: channels,
                                outlineWidth: live == null
                                    ? outlineWidth
                                    : outlineWidthOf(widths));
                          },
                        ),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              // The time navigator (T5): the
                              // whole comp as a strip, with the slice
                              // the lanes are showing drawn on it.
                              //
                              // **Over the lane area alone** (the
                              // owner's ruling): it spanned the whole
                              // panel and stood blank over the outline,
                              // which read as a sliver of dead ground
                              // above the timecode row. That row is now
                              // taller by exactly this band, so the two
                              // halves still spend the same height above
                              // their first layer row. Outside the
                              // zoom's ListenableBuilder below — the
                              // strip listens to the zoom, the scroll
                              // and the playhead for itself.
                              TimelineNavigator(
                                trailing: scrollGutterWidth,
                                pad: _axisPad,
                                frames: frames,
                                zoom: _zoomMotion,
                                hScroll: _hLane,
                                playhead: ui.playheadFrame,
                                onWindow: _navigateTo,
                                onWindowEnd: _zoomDragEnd,
                              ),
                              Expanded(
                                // **Only this half rebuilds when the zoom moves**.
                                // The zoom is a `Listenable`, and the lane
                                // side listens to it here rather than the panel
                                // calling `setState`: nothing left of the seam — the
                                // toolbar, the column header, every outline row, and
                                // the work-area and fold reads that come with them —
                                // depends on the zoom, and rebuilding all of it once
                                // per animation frame is what made a dragged zoom
                                // slider crawl.
                                child: ListenableBuilder(
                                  listenable: _zoomMotion,
                                  builder: (context, _) {
                                    // The axis spans the lane viewport times the
                                    // zoom: at 1 the whole comp fits the panel (the
                                    // Viewer's fit-to-panel habit); zoomed in, the
                                    // lanes scroll under the bottom bar's scrollbar.
                                    final axis = TimelineAxis(
                                        frames: frames,
                                        width: laneViewport * _zoom,
                                        inset: _axisPad);
                                    final half = _graph
                                        ? _graphHalf(context, ui, comp,
                                            axis: axis,
                                            channels: channels,
                                            rows: rows,
                                            work: work,
                                            frames: frames,
                                            fpsNum: fpsNum,
                                            fpsDen: fpsDen)
                                        : _laneHalf(context, ui, comp,
                                            axis: axis,
                                            rows: rows,
                                            mixRow: mixRow,
                                            layers: layers,
                                            blockHeights: blockHeights,
                                            work: work,
                                            frames: frames,
                                            fpsNum: fpsNum,
                                            fpsDen: fpsDen);
                                    final t = ThemeScope.of(context).theme;
                                    return Stack(
                                      fit: StackFit.expand,
                                      children: [
                                        half,
                                        if (ui.model.layers.isEmpty)
                                          Positioned(
                                            top: t.density.ruler,
                                            left: 12,
                                            right: scrollGutterWidth + 12,
                                            bottom: t.density.secondaryRow,
                                            child: IgnorePointer(
                                              child: Center(
                                                child: Text(
                                                  l10n.timelineNoLayers,
                                                  key: const ValueKey(
                                                      'tl-no-layers'),
                                                  style: t.small,
                                                  textAlign: TextAlign.center,
                                                ),
                                              ),
                                            ),
                                          ),
                                      ],
                                    );
                                  },
                                ),
                              ),
                            ],
                          ),
                        ),
                      ],
                    ),
                  );
                },
              ),
            ),
          ),
        ),
      ],
    );
  }

  /// The outline half of the table: the toolbar, the column header, the rows
  /// and their gutter — everything left of the seam, which the zoom never
  /// rebuilds.
  Widget _outlineHalf(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp, {
    required List<LayerRow> rows,
    required List<BridgeLayerEntry> layers,
    required List<double> blockHeights,
    required List<TimelineGroup> groupOrder,
    required Map<TimelineGroup, double> groupWidths,

    required bool mixRow,
    required int folded,

    /// Whether the compose group's width is carrying the matte mode toggles'
    /// room — the header and every row split the column by the same
    /// answer, so they line up either way.
    required bool matteToggles,
    required Map<String, List<Color>> graphColours,

    required List<GraphChannel> channels,
    required double outlineViewport,
    required double outlineWidth,
  }) {
    final t = ThemeScope.of(context).theme;
    void groundMenu(Offset at) => showTimelineMoreMenu(
          context,
          comp: comp,
          playhead: ui.playheadFrame,
          position: at,
          onChanged: ui.model.refresh,
          fold: _foldRows(),
        );
    return SizedBox(
      width: outlineViewport,
      // A column, to match the lane side's: rows, then a
      // block the height of the lane bottom bar, so both
      // halves give their rows the same viewport and scroll
      // the same distance.
      //
      // **That reservation is not decoration**: the two
      // halves are one table, and a viewport shorter on one
      // side can be scrolled further than the other. The
      // lanes could run past the outline's last row by
      // exactly the bottom bar's height, and the halves came
      // apart at the bottom of a long stack — reported as
      // "the lane area can scroll up more than the layer
      // area". Reserving it keeps both viewports the same
      // height, which is what keeps `maxScrollExtent` the
      // same on both.
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
              child: Stack(
            children: [
              Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(
                    child: SingleChildScrollView(
                      scrollDirection: Axis.horizontal,
                      child: SizedBox(
                        width: outlineWidth,
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            // The toolbar and the column header live in
                            // the outline, not across the panel: the lane
                            // side gives their height to a taller, easier
                            // to grab time ruler (docs/07 §4.1).
                            GestureDetector(
                              onSecondaryTapUp: (d) =>
                                  groundMenu(d.globalPosition),
                              child: Toolbar(
                                model: ui.model,
                                playhead: ui.playheadFrame,
                                onSeek: ui.scrubTo,
                                mode: _mode,
                                onMode: _setMode,
                                onSearch: (v) => setState(() => _search = v),
                              ),
                            ),
                            ColumnHeader(
                              key: const ValueKey('tl-column-header'),
                              order: groupOrder,
                              widths: groupWidths,
                              matteToggles: matteToggles,
                              onResize: _resizeGroup,
                              onResizeLive: _liveResizeGroup,
                              onMenu: _showColumnMenu,
                              onReorder: (dragged, target) => setState(() {
                                _groupOrder = reorderedGroups(
                                    _groupOrder, dragged, target);
                                _saveColumns();
                              }),
                            ),
                            Expanded(
                              // A click that misses every row
                              // deselects. Translucent
                              // and outermost, so a name, a
                              // switch or a property still
                              // wins its own tap in the arena
                              // and only the empty ground
                              // below the last layer reaches
                              // here.
                              child: GestureDetector(
                                key: const ValueKey('tl-outline-ground'),
                                behavior: HitTestBehavior.translucent,
                                onTap: () => _deselectAll(ui),
                                // A right-click on the ground opens the same
                                // menu as the lane ground. A fold row with
                                // no menu of its own lets the click through
                                // to here, so anything above the foot of the
                                // last row is ignored.
                                onSecondaryTapUp: (d) {
                                  final foot = blockHeights.fold<double>(
                                          0, (sum, height) => sum + height) -
                                      (_vOutline.hasClients
                                          ? _vOutline.offset
                                          : 0);
                                  if (d.localPosition.dy < foot) return;
                                  groundMenu(d.globalPosition);
                                },
                                child: EdgeFade(
                                    axis: Axis.vertical,
                                    reach: 16,
                                    child: LayoutBuilder(
                                    builder: (context, box) =>
                                        NotificationListener<
                                            ScrollMetricsNotification>(
                                      onNotification: (n) {
                                        if (n.depth == 0) {
                                          _outlineSettled.value++;
                                          _followScroll(_vOutline, _vLane);
                                        }
                                        return false;
                                      },
                                      child: SingleChildScrollView(
                                          controller: _vOutline,
                                          // **One outline, in both views**:
                                          // Graph mode's colour-ticked filtered list
                                          // is gone and the graph shows exactly this,
                                          // so a property is picked the same way
                                          // wherever the panel is looked at.
                                          child: Outline(
                                            comp: comp,
                                            rows: rows,
                                            stack: ui.model.heldLayers,
                                            vScroll: _vOutline,
                                            viewport: box.maxHeight,
                                            liftWhole: _graph,
                                            onOpenSequence: _openLayerView,
                                            layerDrag: _layerDrag,
                                            renameRequest: _renameRequest,
                                            blockHeights: blockHeights,
                                            groupOrder: groupOrder,
                                            widths: groupWidths,
                                            matteToggles: matteToggles,
                                            groupActions:
                                                _groupActions(ui, comp),
                                            selection: _rowSelection,
                                            onSelectProperty: _selectProperty,
                                            onEditProperty: _selectOnEdit,
                                            keysPickedOn: _keysPickedOn,
                                            onToggle: _toggleTimelinePath,
                                            onFoldPaths: _foldPaths,
                                            playheadFrame:
                                                ui.playheadFrame.value,
                                            onSeek: ui.scrubTo,
                                            onSelect: (l) => _selectLayer(ui, l,
                                                among: layers),
                                            onHighlight: (id) {
                                              _highlighted = id;
                                              _publishRowSelection();
                                            },
                                            onChanged: ui.model.refresh,
                                          ),
                                        )))),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                  // The outline's own gutter: a fixed block level
                  // with the toolbar and column header. Its thumb is
                  // drawn further up the stack, over the row seams.
                  _scrollGutter(
                    t,
                    controller: _vOutline,
                    showThumb: false,
                    header: [
                      // The toolbar's block carries the navigator band the
                      // toolbar itself does, or the gutter's thumb
                      // would start a band above the rows it scrolls.
                      Container(
                          height: t.density.timelineChromeRow +
                              t.density.navigatorBand,
                          color: t.surface1),
                      Container(
                          height: t.density.timelineHeaderRow,
                          color: t.surface1),
                    ],
                  ),
                ],
              ),
              // The row seams, over the columns *and* the
              // gutter so they meet the lane area's;
              // phased by the scroll so they travel with the
              // rows they separate.
              Positioned(
                top: t.density.navigatorBand + t.density.ruler,
                left: 0,
                right: 0,
                bottom: 0,
                child: IgnorePointer(
                  child: AnimatedBuilder(
                    // And the layer drag's band, which the seams stand clear
                    // of so a layer in hand is drawn over them.
                    animation: Listenable.merge([
                      _vOutline,
                      _outlineSettled,
                      _layerDrag.band,
                      _layerDrag.seams,
                      _layerDrag.mark,
                    ]),
                    builder: (context, _) => CustomPaint(
                      foregroundPainter: switch (_layerDrag.mark.value) {
                        final y? => DropMarkPainter(
                            y: y - (positionOf(_vOutline)?.pixels ?? 0),
                            colour: t.accent),
                        null => null,
                      },
                      painter: RowDividerPainter(
                        step: rows.isEmpty ? 0 : t.density.laneRow,
                        colour: rowSeamColour(t),
                        phase: -((positionOf(_vOutline)?.pixels ?? 0) %
                            t.density.laneRow),
                        // The grid here repeats from the
                        // panel's edge, so the blanks are
                        // carried up by however far the rows
                        // have scrolled.
                        blanks: [
                          for (final b in _sequenceBlanks(rows))
                            (
                              b.$1 - (positionOf(_vOutline)?.pixels ?? 0),
                              b.$2 - (positionOf(_vOutline)?.pixels ?? 0),
                            ),
                        ],
                        moves: [
                          for (final m in _layerDrag.seamMoves(blockHeights))
                            (
                              m.$1 - (positionOf(_vOutline)?.pixels ?? 0),
                              m.$2 - (positionOf(_vOutline)?.pixels ?? 0),
                              m.$3,
                            ),
                        ],
                        lifted: switch (_layerDrag.band.value) {
                          final band? => (
                              band.top - (positionOf(_vOutline)?.pixels ?? 0),
                              band.bottom -
                                  (positionOf(_vOutline)?.pixels ?? 0),
                            ),
                          null => null,
                        },
                      ),
                    ),
                  ),
                ),
              ),
              // The gutter's thumb, which only shows in graph view, where the
              // two halves scroll apart. Over the seams, which cross the
              // gutter and would otherwise rule lines through it.
              if (_graph)
                Positioned(
                  top: t.density.timelineChromeRow +
                      t.density.navigatorBand +
                      t.density.timelineHeaderRow,
                  right: 0,
                  width: scrollGutterWidth,
                  bottom: 0,
                  child: GutterScrollbar(controller: _vOutline),
                ),
              // The stretch of a lifted layer's card that crosses the gutter.
              // The outline's block draws the card's left end and the lanes'
              // block its right; without this the gutter showed between them
              // and a layer in hand read as two cards. Not in graph view,
              // where the gutter holds the scrollbar and there are no lanes
              // to run on into: the card ends with the outline.
              if (!_graph)
                Positioned(
                  top: t.density.navigatorBand + t.density.ruler,
                  right: 0,
                  // A pixel over the columns' edge: the two stretches meet on
                  // a fractional pixel at any interface scale but 1, and
                  // butted there they showed a hairline of the ground between.
                  width: scrollGutterWidth + 1,
                  bottom: 0,
                  child: IgnorePointer(
                    child: AnimatedBuilder(
                      animation: Listenable.merge([_vOutline, _layerDrag.band]),
                      builder: (context, _) {
                        final band = _layerDrag.band.value;
                        if (band == null) return const SizedBox.expand();
                        final scrolled = positionOf(_vOutline)?.pixels ?? 0;
                        return CustomPaint(
                          key: const ValueKey('tl-lift-bridge'),
                          painter: LiftBridgePainter(
                            top: band.top - scrolled,
                            bottom: band.bottom - scrolled,
                            amount: band.amount,
                            ground: liftGround(t),
                            shadow: liftShadow(t),
                          ),
                        );
                      },
                    ),
                  ),
                ),
            ],
          )),
          if (_graph)
            KeyReadoutRow(
              channels: channels,
              selectedKeys: _graphKeySelection,
              fps: ui.model.fps,
              onChanged: ui.model.refresh,
            ),
          // The Sound mix row (docs/09 §1), pinned under the rows on both
          // halves so the stack's arithmetic never learns it exists.
          if (mixRow)
            SoundMixOutlineRow(
              comp: comp,
              folded: folded,
              open: _mixPeek,
              onToggleOpen: () => setState(() => _mixPeek = !_mixPeek),
              masterDb: _masterDrag ?? _masterDb,
              onMasterDb: (db) {
                comp.setMasterVolumeDb(db: db);
                ui.model.refresh();
                // Heard on the next callback, as the Mixer's fader is.
                comp.audioPrepare();
                setState(() {
                  _masterDb = db;
                  _masterDrag = null;
                });
              },
              onMasterDbLive: (db) => setState(() => _masterDrag = db),
              onMasterDbCancel: () => setState(() => _masterDrag = null),
              onOpen: () => _openAudioWorkspace(ui),
              onMenu: (at) => _soundMixMenu(ui, comp, at),
            ),
          // The outline's own end of the bottom bar: in Layers the key
          // commands at their own width, then the column-group toggles, which
          // keep the rest and scroll when squeezed. Graph view carries its key
          // commands on the graph's bar instead.
          GestureDetector(
            behavior: HitTestBehavior.opaque,
            onSecondaryTapUp: (d) => _showColumnMenu(d.globalPosition),
            child: Row(children: [
            if (!_graph)
              KeyCommandStrip(
                onInterp: (side) => _applyInterp(side),
                onEaseBlock: (buttonContext) {
                  final box = buttonContext.findRenderObject();
                  if (box is! RenderBox) return;
                  _openEasePopover(box.localToGlobal(Offset.zero));
                },
              ),
            Expanded(
                child: ColumnToggles(
              key: const ValueKey('tl-column-toggles'),
              groups: _toggleableGroups,
              labels: _chromeLabels,
              hidden: _hiddenGroups,
              onToggle: _toggleGroup,
              animatedOnly: _animatedOnly,
              onToggleAnimated: () => setState(() {
                _animatedOnly = !_animatedOnly;
                if (_animatedOnly && widget.cutLanes != null) _cutRows.captureReveal(layers);
              }),
              comp: comp,
              model: ui.model,
              playhead: ui.playheadFrame,
              razor: _razorArmed(ui),
              onToggleRazor: () => _toggleRazor(ui),
              hideShy: _hideShy,
              onToggleHideShy: () => setState(() => _hideShy = !_hideShy),
              onChanged: ui.model.refresh,
            )),
          ])),
        ],
      ),
    );
  }

  Widget _graphHalf(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp, {
    required TimelineAxis axis,
    required List<GraphChannel> channels,
    required List<LayerRow> rows,
    required ({int start, int end, bool whole}) work,
    required int frames,
    required int fpsNum,
    required int fpsDen,
  }) {
    final t = ThemeScope.of(context).theme;
    final shown = [
      for (final c in _shownChannels(ui, channels))
        if (!c.isSeed && !c.isWords) c,
    ];
    // The one shared target list (docs/07 §4.5), for the ruler's edges and
    // markers and for the pane's own key drags. Built from the read model, so
    // it costs no bridge calls.
    final snap = timelineSnapTargets(
      rows: rows,
      comp: comp,
      playhead: ui.playheadFrame,
      work: widget.cutLanes == null ? work : null,
      fps: ui.model.fps,
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(
          child: CustomPaint(
            child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: Stack(
                fit: StackFit.passthrough,
                children: [
                ClipRRect(
                  // The same clip as the layer view's, so switching views
                  // updates one scroll view in place rather than mounting a
                  // second one on the same controller.
                  clipBehavior: t.tokens.roomed ? Clip.antiAlias : Clip.none,
                  borderRadius: BorderRadius.circular(
                      t.tokens.roomed ? t.tokens.sectionRadius : 0),
                  child: SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  controller: _hLane,
                  child: SizedBox(
                    width: axis.width,
                    child: Stack(
                      children: [
                        Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            TimelineRuler(
                              comp: comp,
                              axis: axis,
                              fps: ui.model.fps,
                              height: t.density.ruler,
                              work: widget.cutLanes == null ? work : null,
                              latchPlayhead: widget.cutLanes != null,
                              onWorkArea: (span) {
                                comp.setWorkArea(span: span);
                                setState(() {});
                              },
                              // No `setState`: the grounds listen for
                              // themselves, so an edge drag repaints the band
                              // and rebuilds nothing.
                              onWorkPreview: (span) =>
                                  _workPreview.value = span,
                              onMarkersChanged: () => setState(() {}),
                              onMarkerPreview: (staged) =>
                                  _markerPreview.value = staged,
                              snapTargets: snap,
                              magnet: _magnet,
                              onSeek: (f) => ui.scrubTo(
                                  f.clamp(0, frames == 0 ? 0 : frames - 1)),
                              cache: TimelineCacheBar(
                                comp: comp,
                                axis: axis,
                                revision: _cacheRevision!,
                              ),
                            ),
                            Expanded(
                              child: Stack(
                                children: [
                                  if (widget.cutLanes != null)
                                    Positioned.fill(child: ColoredBox(color: t.surface1))
                                  else WorkAreaGround(
                                    key: const ValueKey<String>(
                                        'tl-graph-ground'),
                                    preview: _workPreview,
                                    committed: work,
                                    axis: axis,
                                    inside: Color.alphaBlend(
                                        t.animated.withValues(
                                            alpha: workAreaLaneFillAlpha),
                                        t.surface1),
                                    outside: t.timelineOutOfRange,
                                    edge: workAreaEdgeColour(t),
                                  ),
                                  MarkerRegionsGround(
                                    key: const ValueKey<String>(
                                        'tl-graph-regions'),
                                    comp: comp,
                                    axis: axis,
                                    preview: _markerPreview,
                                  ),
                                  GraphEditorFrb(
                                    key: _graphPane,
                                    comp: comp,
                                    hScroll: _hLane,
                                    channels: shown,
                                    picked: _graphScope == GraphScope.selected
                                        ? null
                                        : Set.of(_selectedProperties),
                                    onPick: _pickGraphProperty,
                                    axis: axis,
                                    frames: frames,
                                    fps: ui.model.fps,
                                    fpsNum: fpsNum,
                                    fpsDen: fpsDen,
                                    magnet: _magnet,
                                    snapTargets: snap,
                                    lens: _graphLens,
                                    playhead: ui.playheadFrame,
                                    autoFit: _graphAutoFit,
                                    onAutoFitOff: () =>
                                        setState(() => _graphAutoFit = false),
                                    vegas: _vegas(context),
                                    penArmed:
                                        ui.tools.tool.group == ToolGroup.pen,
                                    breakHandles: _graphBreakHandles,
                                    selectedKeys: _graphKeySelection,
                                    otherKeys: _otherGraphKeys(shown),
                                    onSelectionChanged: () {
                                      _pickKeyRows(shown);
                                      _shareKeys();
                                      setState(() {});
                                    },
                                    onChanged: ui.model.refresh,
                                    onWheelTime: (e, x) => _wheel(e, x, axis),
                                    onPanTime: (dx) => _scrollBy(_hLane, dx),
                                    onZoomTime: (f, x) =>
                                        _zoomGraphTime(f, x, axis),
                                    onZoomTimeEnd: _zoomDragEnd,
                                    scope: _graphScope,
                                    onLens: (lens) => setState(() {
                                      _graphLens = lens;
                                      _publishEasingClaim();
                                    }),
                                    onScope: (scope) =>
                                        setState(() => _graphScope = scope),
                                    onToggleAutoFit: () => setState(
                                        () => _graphAutoFit = !_graphAutoFit),
                                    onToggleMagnet: () =>
                                        setState(() => _magnet = !_magnet),
                                    onToggleBreakHandles: () => setState(() =>
                                        _graphBreakHandles =
                                            !_graphBreakHandles),
                                    onFrame: _fitGraph,
                                    onFrameAll: () =>
                                        _fitGraph(everything: true),
                                    onCopyKeys: _copySelectedKeys,
                                    onPasteKeys: _pasteKeysIntoSelection,
                                    onOpenEase: _openEasePopover,
                                    onEnableRetime: shown.isEmpty && _retiming &&
                                            (retimeClips(ui).isNotEmpty || retimeTargets(ui).isNotEmpty)
                                        ? () {
                                            final clips = retimeClips(ui);
                                            if (clips.isNotEmpty) {
                                              enableClipRetime(context, clips);
                                            } else {
                                              setRetime(context, retimeTargets(ui), true);
                                            }
                                          }
                                        : null,
                                    emptyHint: !_retiming
                                        ? null
                                        : ui.selectedLayerIds.isEmpty
                                            ? l10n.retimePickLayer
                                            : '',
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                        MarkerLinesGround(
                            comp: comp, axis: axis, hScroll: _hLane),
                        // The playhead, over the
                        // ruler and curves alike —
                        // on its own layer, so the
                        // curves are not redrawn
                        // for it.
                        PlayheadOverlay(
                          playhead: ui.playheadFrame,
                          xOf: axis.xOf,
                        ),
                      ],
                    ),
                  ),
                ),
                ),
                // The Hand tool pans the curves, in the same place as the
                // lanes' so the scroll view below stays the one it was. The
                // ruler stays out from under it, so it still scrubs.
                handPanLayer(ui.tools, t,
                    (d) => _graphPane.currentState?.panBy(d),
                    top: t.density.ruler),
                // Which graph is drawn: Value, Speed or Acceleration, in the
                // graph's top right corner — under the Layers / Graph switch
                // and beside the value gutter, over the view and not the
                // scrolling canvas.
                // Under about 560 px of plot the pill would cover the keys,
                // so it folds to one word.
                Positioned.fill(
                  top: t.density.ruler + 4,
                  right: graphGutterWidth + 6,
                  child: LayoutBuilder(
                    builder: (context, box) => Align(
                      alignment: Alignment.topRight,
                      child: GraphLensSwitch(
                        compact: box.maxWidth < 560,
                        lens: _graphLens,
                        onLens: (lens) => setState(() {
                          _graphLens = lens;
                          _publishEasingClaim();
                        }),
                      ),
                    ),
                  ),
                ),
                ],
                ),
              ),
              // The pane frames itself vertically
              // (or the wheel does); the gutter
              // block keeps the columns level
              // with the lane view's.
              _scrollGutter(
                t,
                controller: _vLane,
                showThumb: false,
                header: [
                  Container(
                    height: t.density.ruler,
                    color: t.timelineOutOfRange,
                  ),
                ],
              ),
            ],
          ),
          ),
        ),
        Builder(
          builder: (bar) => LaneBottomBar(
            zoom: _zoomMotion.target,
            hScroll: _hLane,
            magnet: _magnet,
            onToggleMagnet: () => setState(() => _magnet = !_magnet),
            onZoom: _setZoom,
            onZoomLive: (z) => _setZoom(z, fly: false),
            onZoomDragStart: _zoomDragStart,
            onZoomDragEnd: _zoomDragEnd,
            maxZoom: _maxZoom,
            perFrame: axis.perFrame,
            fps: ui.model.fps,
            viewButtons: _graphViewButtons(bar),
          ),
        ),
      ],
    );
  }

  Widget _laneHalf(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp, {
    required TimelineAxis axis,
    required List<LayerRow> rows,
    required List<BridgeLayerEntry> layers,
    required List<double> blockHeights,
    required bool mixRow,
    required ({int start, int end, bool whole}) work,
    required int frames,
    required int fpsNum,
    required int fpsDen,
  }) {
    final t = ThemeScope.of(context).theme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(
          // Behind the lane card, the lifted layer's card where the lane
          // card's own rounded corner would otherwise cut it
          // ([_LiftCornerPainter]). The graph half wears the same wrapper
          // with nothing to paint, so the two halves keep one shape of tree.
          child: CustomPaint(
            painter: t.tokens.roomed
                ? _LiftCornerPainter(
                    drag: _layerDrag,
                    scroll: _vLane,
                    top: t.density.ruler,
                    width: t.tokens.sectionRadius,
                    ground: liftGround(t),
                    shadow: liftShadow(t),
                  )
                : null,
            child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: Stack(
                fit: StackFit.passthrough,
                children: [
                ClipRRect(
                  // Lantern's lane area is a sub-card with the section's
                  // corners; the other shapes clip nothing at all, so what a
                  // graph draws past its box still shows.
                  clipBehavior: t.tokens.roomed ? Clip.antiAlias : Clip.none,
                  borderRadius: BorderRadius.circular(
                      t.tokens.roomed ? t.tokens.sectionRadius : 0),
                  child: SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  controller: _hLane,
                  child: SizedBox(
                    key: _laneContent,
                    width: axis.width,
                    child: Stack(
                    fit: StackFit.passthrough,
                    children: [
                    LayerArea(
                      comp: comp,
                      rows: rows,
                      barNames: _barNames,
                      quantiseSound: _quantiseSound,
                      staggerOrdered: <T>(stack, layerOf) => inStaggerOrder(
                          stack, ui.workspace.staggerOrder,
                          clicked: ui.selectionInClickOrder,
                          layerOf: layerOf),
                      selection: _rowSelection,
                      layerDrag: _layerDrag,
                      blockHeights: blockHeights,
                      groupActions: _groupActions(ui, comp),
                      onOpenSequence: _openLayerView,
                      clipPropertiesOpen: _cutRows.clipOpen,
                      onClipProperties: _cutRows.toggleClip,
                      captions: _captions,
                      onGraphHeight: (entry, h) => setState(() =>
                          _sequenceGraph[
                              entry.layer.internallayerId.toString()] = h),
                      sequenceBlanks: _sequenceBlanks(rows),
                      hScroll: _hLane,
                      onClipPreview: (entry, clip, keys) =>
                          comp.renderFrameWithClipRetime(
                        frame: ui.playheadFrame.value,
                        scale: 1.0,
                        layer: entry.layer,
                        clip: clip.id,
                        retime: BridgeScalar.keyframed(keys),
                      ),
                      summaries: _summaries,
                      sourceWaves: _sourceWaves,
                      mediaRevision: context.read<LumitState>().itemsRevision,
                      waveformStyle: _waveformStyle,
                      fps: ui.model.fps,
                      fpsNum: fpsNum,
                      fpsDen: fpsDen,
                      magnet: _magnet,
                      axis: axis,
                      playhead: ui.playheadFrame,
                      razor: _razorArmed(ui),
                      onRazor: (entry, frame) =>
                          _razorCutAt(ui, entry, frame, ui.model.refresh),
                      vScroll: _vLane,
                      selectedKeys: _laneKeys,
                      marquee: _laneMarquee,
                      sharing: _sharing,
                      stretch: _keyStretch,
                      project: Provider.of<LumitState>(context, listen: false)
                          .project,
                      onEase: _openEasePopover,
                      onDeselectAll: () => _deselectAll(ui),
                      work: work,
                      onWorkPreview: (span) => _workPreview.value = span,
                      workPreview: _workPreview,
                      markerPreview: _markerPreview,
                      onKeysSelected: _onLaneKeysSelected,
                      onKeyMenu: _laneKeyMenu,
                      onWheel: (e, x) => _wheel(e, x, axis),
                      wheelClaimed: _wheelClaimed,
                      onPan: _panLanes,
                      onSeek: (f) =>
                          ui.scrubTo(f.clamp(0, frames == 0 ? 0 : frames - 1)),
                      onSelect: (l) => _selectLayer(ui, l, among: layers),
                      onChanged: ui.model.refresh,
                      foldRows: _foldRows,
                      cacheRevision: _cacheRevision!,
                      dragPreview: _barDrag,
                      bounds: _barBounds,
                      selectionMove: () => _selectionMove(ui),
                    ),
                    Positioned.fill(
                      top: t.density.ruler,
                      child: IgnorePointer(
                        child: ClipRect(
                          child: ValueListenableBuilder<_DropLanding?>(
                            valueListenable: _dropLanding,
                            builder: (context, landing, _) => landing == null
                                ? const SizedBox.shrink()
                                : _dropGhost(t, landing),
                          ),
                        ),
                      ),
                    ),
                    ],
                    ),
                  ),
                ),
                ),
                // The Hand tool pans the lanes, over everything in them but
                // the ruler, which still scrubs.
                handPanLayer(ui.tools, t, _panLanes, top: t.density.ruler),
                ],
                ),
              ),
              // The lanes' thumb, pinned to the
              // viewport's right edge rather than
              // riding the scrolled content.
              _scrollGutter(
                t,
                controller: _vLane,
                showThumb: true,
                header: [
                  // The corner level with the ruler holds the comp marker
                  // bin, as After Effects' does: a click marks the
                  // playhead's frame.
                  Container(
                    height: t.density.ruler,
                    color: t.timelineOutOfRange,
                    child: CompMarkerBin(
                      comp: comp,
                      playhead: ui.playheadFrame,
                      onAdded: ui.model.refresh,
                    ),
                  ),
                ],
              ),
            ],
          ),
          ),
        ),
        if (mixRow)
          SoundMixLane(
            peaks: _mixPeaks,
            hScroll: _hLane,
            secondsPerPixel:
                axis.width <= 0 ? 0 : frames / ui.model.fps / axis.width,
            style: _waveformStyle,
            onOpen: () => _openAudioWorkspace(ui),
            onMenu: (at) => _soundMixMenu(ui, comp, at),
          ),
        if (ui.workspace.interface.timelineMinimap ??
            t.shape == ThemeShape.lantern)
          TimelineNavigator(
            trailing: scrollGutterWidth,
            pad: _axisPad,
            frames: frames,
            zoom: _zoomMotion,
            hScroll: _hLane,
            playhead: ui.playheadFrame,
            onWindow: _navigateTo,
            onWindowEnd: _zoomDragEnd,
            height: 10,
            bars: [
              for (final row in rows)
                (
                  row.entry.info.inFrame.toInt(),
                  row.entry.info.outFrame.toInt()
                ),
            ],
          ),
        LaneBottomBar(
          zoom: _zoomMotion.target,
          hScroll: _hLane,
          magnet: _magnet,
          onToggleMagnet: () => setState(() => _magnet = !_magnet),
          onZoom: _setZoom,
          onZoomLive: (z) => _setZoom(z, fly: false),
          onZoomDragStart: _zoomDragStart,
          onZoomDragEnd: _zoomDragEnd,
          maxZoom: _maxZoom,
          perFrame: axis.perFrame,
          fps: ui.model.fps,
        ),
      ],
    );
  }
}

/// The lifted layer's card, where the lane card's rounded corner would cut it.
///
/// Lantern stands the lanes in a card with the section's corners, and that
/// card cuts everything in it to those corners, a layer in hand included. A
/// card carried across the bottom corner lost a wedge there: the gutter's
/// stretch ran up to the lane card's edge and the lanes' stretch began past
/// the curve, with the panel's ground showing between them (owner, desk
/// test). This paints the card behind the lane card, in a strip as wide as
/// the corner, so what the curve cuts away from the lanes is the same card
/// underneath.
///
/// It repaints from the drag and the scroll themselves, so it costs no build.
class _LiftCornerPainter extends CustomPainter {
  final LayerDragState drag;
  final ScrollController scroll;

  final double top;

  final double width;
  final Color ground;
  final Color shadow;

  _LiftCornerPainter({
    required this.drag,
    required this.scroll,
    required this.top,
    required this.width,
    required this.ground,
    required this.shadow,
  }) : super(repaint: Listenable.merge([drag.band, scroll]));

  @override
  void paint(Canvas canvas, Size size) {
    final band = drag.band.value;
    if (band == null || size.height <= top) return;
    final scrolled = positionOf(scroll)?.pixels ?? 0;
    canvas.save();
    canvas.translate(0, top);
    LiftBridgePainter(
      top: band.top - scrolled,
      bottom: band.bottom - scrolled,
      amount: band.amount,
      ground: ground,
      shadow: shadow,
    ).paint(canvas, Size(width, size.height - top));
    canvas.restore();
  }

  @override
  bool shouldRepaint(_LiftCornerPainter old) =>
      old.drag != drag ||
      old.scroll != scroll ||
      old.top != top ||
      old.width != width ||
      old.ground != ground ||
      old.shadow != shadow;

  /// Never a pointer's: it stands behind the lanes and must not answer for
  /// them.
  @override
  bool? hitTest(Offset position) => false;
}

typedef _DropLanding = ({
  int frame,
  int length,
  double top,
  String label,
  SnapTarget? caught,
});
