part of 'timeline_panel_frb.dart';

typedef _ArtworkLane = ({
  String path,
  LayerFoldRow row,
  List<BridgeKeyframe> keys,
  double offset,
  ArtworkEditTarget target,
});

class _ClipReveal {
  final RevealFilter filter;
  final String? action;
  final Set<String> selected;
  Set<String> placementPaths = const {};
  List<LayerFoldRow>? artwork;

  _ClipReveal(this.filter, {this.action, this.selected = const {}});

  ClipRevealRows get rows => (filter: filter,
      picked: action == null ? selected : placementPaths,
      artwork: artwork);
}

class TimelineCutRows {
  TimelineCutRows._(this._panel);

  final _TimelinePanelFrbState _panel;
  final _rows = <String, LayerRow>{};
  final _artworkAfter = <String, BridgeClip>{};
  final _artworkHeights = <UuidValue, double>{};
  final _artworkLanes = <String, ({
    ArtworkEditTarget? target,
    List<LayerFoldRow> rows,
    double rowHeight,
    List<_ArtworkLane> lanes,
  })>{};
  final _propertyTops = <String, List<double>>{};
  AutomationPassFeed? _sendPass;

  void dispose() => _sendPass?.dispose();

  double rowHeight(String id, LayerFoldRow row) =>
      _rows[id]!.rowHeight * (row is FoldSendRow ? automationLaneMinRows : 1);

  void showSends(String id) {
    holdHeader?.call(id, null);
    _panel._foldPaths([id, audioPath(id), sendsPath(id)], true);
  }
  bool _onProperty = false;
  bool get ownsKeys => _panel._graph || _onProperty;
  bool get expanded => _rows.isNotEmpty;
  bool get magnet => _panel._magnet;
  set magnet(bool value) => _panel._magnet = value;
  LumitUiState get _ui => _panel._ui!;

  void leaveProperties() => _onProperty = false;
  bool get inGraph => _panel._graph;
  void setMode(TimelineMode mode) => _panel._setMode(mode);
  void copy() => _panel._copySelectedKeys();
  void paste() => _panel._pasteKeysIntoSelection();
  void delete() {
    if (_panel._graph) {
      _panel._deleteGraphKeys();
    } else {
      _panel._deleteSelectedKeys();
    }
  }

  void cut() {
    if (_panel._copySelectedKeys()) delete();
  }

  ScrollController? cutScroll;
  void Function(double, double)? showCutWindow;
  ValueChanged<UuidValue>? showCutLayer;

  void transferWindow(TimelineMode next) {
    final graph = next == TimelineMode.graph;
    final scroll = graph ? cutScroll : _panel._hLane;
    if (scroll == null) return;
    final position = positionOf(scroll);
    if (position == null || !position.hasContentDimensions) return;
    final window = navigatorWindow(
        offset: position.pixels,
        viewport: position.viewportDimension,
        content: position.viewportDimension + position.maxScrollExtent,
        frames: _ui.model.durationFrames,
        pad: graph ? TimelineAxis.pad : _panel._axisPad);
    final comp = _ui.selectedComp;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!_panel.mounted || _panel._mode != next || _ui.selectedComp != comp) {
        return;
      }
      final span = window.end - window.start;
      if (graph) {
        _panel._navigateTo(window.start, span, pan: false);
        _panel._zoomDragEnd();
      } else {
        showCutWindow?.call(window.start, span);
      }
    });
  }

  void followClip() {
    final pick = _ui.cutClip.value;
    final prefix = pick == null ? null : clipFoldPrefix(pick.clip);
    bool stale(String path) =>
        path.startsWith('c:') &&
        (prefix == null || !path.startsWith('$prefix/'));
    if (_panel._selectedProperties.any(stale)) {
      _panel._selectedProperties.removeWhere(stale);
      _panel._publishPropertySelection();
    }
    _panel._laneKeySelection.removeWhere(stale);
    _panel._graphKeySelection.removeWhere(stale);
  }

  void Function(String layer, String? path)? holdHeader;
  List<BridgeLayerEntry>? _clipLayers;
  Set<String> _clipPaths = {};
  Map<String, List<BridgeClip>> _openedClips = {};
  final _clipReveals = <String, _ClipReveal>{};

  Map<String, ClipRevealRows> get clipReveal => {
        for (final item in _clipReveals.entries) item.key: item.value.rows,
      };

  bool hasReveal(String path) => _clipReveals.containsKey(path);

  Set<String> get _pickedClipIds => {
    for (final entry in _ui.model.heldLayers)
      if (hasTimelineClips(entry))
        for (final clip in entry.info.clips)
          if (_ui.timelineClipIds.value.contains(clip.id.toString())) clip.id.toString(),
  };

  bool get hasPickedClips => _pickedClipIds.isNotEmpty;

  bool get pickedClipsRevealed => _pickedClipIds.every((id) =>
      switch (_clipReveals['c:$id']?.filter) {
        RevealFilter.keyframed || RevealFilter.modified => true,
        _ => false,
      });

  void revealNamedClips(String action) {
    final closing = _pickedClipIds.every((id) =>
        _clipReveals['c:$id']?.action == action);
    revealPickedClips(closing ? null : RevealFilter.picked, action: action);
  }

  void revealPickedClips(RevealFilter? filter, {String? action}) {
    final ids = _pickedClipIds;
    final comp = _ui.selectedComp;
    if (filter != null && _panel.widget.cutLanes == null) {
      _panel._sequenceOpen.addAll([
        for (final entry in _ui.model.heldLayers)
          if (entry.info.clips.any((clip) => ids.contains(clip.id.toString())))
            entry.layer.internallayerId.toString(),
      ]);
    }
    if (filter == RevealFilter.modified && comp != null) {
      final size = comp.getSize();
      _panel._revealCompWidth = size.width.toDouble();
      _panel._revealCompHeight = size.height.toDouble();
    }
    for (final id in ids) {
      final path = 'c:$id';
      _clipReveals.remove(path);
      _artworkLanes.remove(id);
      _panel._revealShut.removeWhere((p) => p == path || isUnderPath(path, p));
      _panel._open.remove(path);
      if (filter != RevealFilter.picked || action != null) {
        _panel._dropSelectionUnder(path);
      }
      if (filter == null) continue;
      _clipReveals[path] = _ClipReveal(filter, action: action,
          selected: filter == RevealFilter.picked && action == null
              ? _panel._revealPicked.where((p) => isUnderPath(path, p)).toSet()
              : const {});
    }
    if (filter != null && comp != null) _readArtworkReveals(comp);
  }

  void _readArtworkReveals(CompositionReference comp) {
    final opened = openedClips;
    final layers = _panel.widget.cutLanes == null
        ? _ui.model.heldLayers : _ui.model.heldCutLayers;
    for (final layer in layers) {
      for (final clip in opened['${layer.layer.internallayerId}'] ?? const <BridgeClip>[]) {
        final path = clipFoldPrefix(clip.id);
        final reveal = _clipReveals[path];
        if (reveal == null) continue;
        final action = reveal.action;
        reveal.artwork = null;
        try {
          final artwork = clipHasAuthoredLayer(clip) ? _ui.artworkTargets.read(comp,
              _ui.model, (layer: layer.layer, clip: clip.id)) : null;
          if (action != null) {
            reveal.placementPaths = _namedPlacementPaths(clip, action,
                native: artwork != null);
          }
          if (artwork == null) continue;
          final source = artwork.layer.internallayerId.toString();
          final picked = action == null
              ? artwork.toLayerPaths(reveal.selected.toList()).toSet()
              : _panel._revealPaths(source, artwork.entry, action,
                    layerEffects: false).toSet();
          final rows = artworkTimelineRows(artwork, open: const {},
              reveal: reveal.filter, picked: picked);
          if (rows.isNotEmpty) reveal.artwork = rows;
        } catch (_) {}
      }
    }
  }

  (CompositionReference?, int?)? _artworkRevealRevision;

  void refreshArtworkReveals() {
    if (_clipReveals.isEmpty) return;
    final revision = (_ui.selectedComp, _ui.model.heldRevision);
    final comp = revision.$1;
    if (comp == null || revision == _artworkRevealRevision) return;
    _artworkRevealRevision = revision;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!_panel.mounted ||
          revision != (_ui.selectedComp, _ui.model.heldRevision) ||
          _clipReveals.isEmpty) return;
      _readArtworkReveals(comp);
      _panel._foldExtrasReady();
    });
  }

  Set<String> _namedPlacementPaths(BridgeClip clip, String action,
      {required bool native}) {
    final path = clipFoldPrefix(clip.id);
    if (action == 'reveal.effects') {
      return {
        for (final effect in clip.effects)
          if (effect.id != clip.transformEffect) effectPath(path, '${effect.id}'),
      };
    }
    if (native) return const {};
    final axis = revealTransformAxis(action);
    final effect = effectPath(path, '${clip.transformEffect ?? clip.id}');
    return switch (axis) {
      'position' || 'scale' || 'anchor' => {'$effect/${axis}_x', '$effect/${axis}_y'},
      'rotation' || 'opacity' => {'$effect/$axis'},
      _ => const {},
    };
  }

  Map<String, List<BridgeClip>> get openedClips {
    final layers = _ui.model.heldLayers;
    if (!identical(layers, _clipLayers) && _clipReveals.isNotEmpty) {
      final live = {
        for (final entry in layers)
          for (final clip in entry.cutInfo?.clips ?? entry.info.clips)
            clipFoldPrefix(clip.id),
      };
      _clipReveals.removeWhere((path, _) => !live.contains(path));
    }
    final paths = {
      ..._panel._open.where((p) => p.startsWith('c:') && !p.contains('/')),
      ..._clipReveals.keys,
    };
    if (identical(layers, _clipLayers) && setEquals(paths, _clipPaths)) return _openedClips;
    _clipLayers = layers;
    _clipPaths = paths;
    final found = <String, List<BridgeClip>>{};
    if (paths.isNotEmpty) {
      for (final entry in layers) {
        for (final clip in entry.cutInfo?.clips ?? entry.info.clips) {
          if (paths.contains(clipFoldPrefix(clip.id))) {
            (found[entry.layer.internallayerId.toString()] ??= []).add(clip);
          }
        }
      }
    }
    return _openedClips = found;
  }

  String? ownerOf(String path) {
    if (!path.startsWith('c:')) return null;
    final id = path.split('/').first;
    for (final entry in revealedClips.entries) {
      if (clipFoldPrefix(entry.value) == id) return entry.key;
    }
    for (final entry in _openedClips.entries) {
      if (entry.value.any((c) => clipFoldPrefix(c.id) == id)) return entry.key;
    }
    return null;
  }

  final revealedClips = <String, UuidValue>{};
  Set<String> _shownClips = const {};
  Set<String> get openClipPaths => _shownClips;
  bool clipOpen(UuidValue id) => _shownClips.contains(clipFoldPrefix(id)) ||
      _panel.widget.cutLanes == null &&
          (_panel._isOpen(clipFoldPrefix(id)) || hasReveal(clipFoldPrefix(id)));

  void captureReveal(Iterable<BridgeLayerEntry> layers) {
    final pick = _ui.cutClip.value;
    for (final entry in layers) {
      final id = entry.layer.internallayerId.toString();
      if (entry.layer == pick?.layer) {
        revealedClips[id] = pick!.clip;
      } else {
        revealedClips.remove(id);
      }
    }
  }

  double? propertyTop(String id, String path) {
    final index = properties(id).indexWhere((row) => foldRowPath(id, row) == path);
    return index < 0 ? null : _propertyTops[id]![index];
  }

  double propertyHeight(String id) => _propertyTops[id]?.last ?? 0;

  void toggleClip(String layer, UuidValue id) {
    final entry = _ui.model.byId(UuidValue.fromString(layer));
    if (entry != null && canRetime(entry)) {
      toggleLayer(layer);
      return;
    }
    final path = clipFoldPrefix(id);
    holdHeader?.call(layer, null);
    final opening = !clipOpen(id);
    _clipReveals.remove(path);
    _panel._revealShut.removeWhere((p) => p == path || isUnderPath(path, p));
    _panel._setCutClipOpen(layer, path, opening);
  }

  final _defaultTransforms = <UuidValue, BridgeEffectInstanceInfo?>{};
  (CompositionReference?, int?)? _defaultTransformRevision;

  BridgeEffectInstanceInfo? defaultTransform(BridgeLayerEntry entry, BridgeClip clip) {
    final revision = (_ui.selectedComp, _ui.model.heldRevision);
    if (_defaultTransformRevision != revision) {
      _defaultTransformRevision = revision;
      _defaultTransforms.clear();
    }
    if (!_defaultTransforms.containsKey(clip.id)) {
      _defaultTransforms[clip.id] = null;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!_panel.mounted || revision != _defaultTransformRevision) return;
        try {
          final effect = entry.layer.getClipEffects(
              clip: clip.id, onCompClock: false, includeTransform: true)
              .map((effect) => effect.getInfo())
              .where((effect) => effect.id == clip.id).firstOrNull;
          if (effect == null) return;
          _defaultTransforms[clip.id] = effect;
          _panel._foldExtrasReady();
        } catch (_) {}
      });
    }
    return _defaultTransforms[clip.id];
  }

  final _flow = <String, BridgeFlowParams>{};
  final _driven = <String, Map<String, DrivenParam>>{};
  final _loaded = <String>{};
  final _summaries = <String, ({List<BridgeKeyframe> keys, List<double> frames})>{};
  final _pendingSummaries = <String, BridgeLayerEntry>{};
  final _projectedInputs = <String, BridgeEffectInstanceInfo>{};
  (CompositionReference?, int?)? _revision;

  ({List<BridgeKeyframe> keys, List<double> frames}) summary(BridgeLayerEntry entry) {
    final id = entry.layer.internallayerId.toString();
    if (_summaries[id] case final cached?) return cached;
    if (_pendingSummaries.isEmpty) {
      final revision = _revision;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!_panel.mounted || revision != _revision) return;
        var changed = false;
        for (final item in _pendingSummaries.entries) {
          final layer = item.value;
          if (layer.info.flow && !_flow.containsKey(item.key)) {
            _panel._readFoldExtras(layer, _flow, _driven);
          }
          final keys = [
            ...layerKeys(entry: layer, flowParams: _flow[item.key],
                volumeDb: layer.info.volumeDb),
            if (_projectedInputs[item.key] case final inputs?)
              for (final param in inputs.values) ...effectValueKeys(param.value),
          ];
          _summaries[item.key] = (keys: keys, frames: summaryFrames(keys, _ui.model.heldFps));
          changed |= keys.isNotEmpty;
        }
        _pendingSummaries.clear();
        if (changed) _panel._foldExtrasReady();
      });
    }
    _pendingSummaries[id] = entry;
    return (keys: const [], frames: const []);
  }

  void update(Iterable<BridgeLayerEntry> entries, double height,
      Map<String, bool> audio) {
    final clips = openedClips;
    final openedIds = {
      for (final e in entries)
        if (clips.containsKey(e.layer.internallayerId.toString()) || _panel._isOpen('${e.layer.internallayerId}') ||
            _panel._revealed.containsKey('${e.layer.internallayerId}') ||
            _panel._animatedOnly)
          e.layer.internallayerId
    };
    final opened = [
      if (openedIds.isNotEmpty)
        for (final e in _ui.model.heldLayers)
          if (openedIds.contains(e.layer.internallayerId)) e
    ];
    final revision = (_ui.selectedComp, _ui.model.heldRevision);
    if (_revision != revision) {
      if (_revision?.$1 != revision.$1) {
        _artworkHeights.clear();
        _artworkLanes.clear();
      }
      _revision = revision;
      _flow.clear();
      _driven.clear();
      _loaded.clear();
      _summaries.clear();
      _pendingSummaries.clear();
      _projectedInputs
        ..clear()
        ..addEntries([
          for (final layer in _ui.model.heldLayers)
            if (layer.cutInfo != null)
              if (layer.info.graphInputs case final inputs?)
                MapEntry(layer.layer.internallayerId.toString(), inputs),
        ]);
    }
    refreshArtworkReveals();
    final missing = [
      for (final e in opened)
        if ((e.info.flow || e.info.wired && e.info.effects.isNotEmpty) &&
            _loaded.add(e.layer.internallayerId.toString()))
          e
    ];
    if (missing.isNotEmpty) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!_panel.mounted || _revision != revision) return;
        for (final e in missing) {
          _panel._readFoldExtras(e, _flow, _driven);
        }
        _panel._foldExtrasReady();
      });
    }
    final rows = layerRows(
        layers: opened,
        open: _panel._open,
        rowHeight: height,
        hasAudio: audio,
        volumeDb: {
          for (final e in opened)
            e.layer.internallayerId.toString(): e.info.volumeDb
        },
        selectedClip: _ui.cutClip.value,
        cutClips: clips,
        cutClipReveal: clipReveal,
        cutLayout: true,
        defaultClipTransform: defaultTransform,
        revealedClips: revealedClips,
        flowParams: _flow,
        driven: _driven,
        reveal: _panel._animatedOnly ? everyLayerKeyframed : _panel._revealed,
        revealShut: _panel._revealShut,
        revealPicked: _panel._revealPicked,
        compWidth: _panel._revealCompWidth,
        compHeight: _panel._revealCompHeight,
        busNames: {
          if (opened.isNotEmpty)
            for (final e in _ui.model.heldLayers)
              if (e.info.kind == BridgeLayerKind.bus)
                e.layer.internallayerId.toString(): e.info.name
        });
    _rows
      ..clear()
      ..addEntries(rows.where((r) => r.open).map((r) => MapEntry(r.id, r)));
    _layoutProperties(clips);
    final shown = {
      for (final layer in _rows.values)
        if (layer.layerPropertiesOpen && canRetime(layer.entry))
          for (final clip in layer.entry.cutInfo?.clips ?? const <BridgeClip>[])
            clipFoldPrefix(clip.id),
      for (final layer in _rows.values)
        for (final row in layer.drawnRows)
        if (row is FoldGroupRow && row.open && row.effectTarget?.clip != null) row.path,
    };
    if (!setEquals(shown, _shownClips)) _shownClips = shown;
    _panel._visibleKeyCounts = {
      for (final r in rows)
        for (final prop in r.drawnRows) ...{
          foldRowPath(r.id, prop): laneKeysOf(prop).length,
          for (final lane in _artworkLanesAfter(foldRowPath(r.id, prop)))
            lane.path: lane.keys.length,
        },
    };
    _panel._visiblePropertyPaths = _panel._visibleKeyCounts.keys.toList();
    _panel
        ._publishRowSelection(_panel._colourOfChannels(_panel._channelsNow()));
    _panel._publishLaneKeys();
  }

  void _layoutProperties(Map<String, List<BridgeClip>> opened) {
    _artworkAfter.clear();
    _propertyTops.clear();
    _artworkHeights.removeWhere((id, _) =>
        !_clipPaths.contains(clipFoldPrefix(id)));
    _artworkLanes.removeWhere((id, _) => !_clipPaths.contains('c:$id'));
    for (final layer in _rows.values) {

      final byPrefix = {
        for (final clip in opened[layer.id] ?? const <BridgeClip>[])
          if ((clip.sourceIsSolid || clip.artworkLabel != null) &&
              (!hasReveal(clipFoldPrefix(clip.id)) ||
                  _clipReveals[clipFoldPrefix(clip.id)]?.artwork != null))
            clipFoldPrefix(clip.id): clip,
      };
      final tops = <double>[0];
      for (final row in layer.drawnRows) {
        final path = foldRowPath(layer.id, row);
        var height = rowHeight(layer.id, row);
        if (byPrefix[path] case final clip?) {
          _artworkAfter[path] = clip;
          height += _artworkHeights[clip.id] ?? 0;
        }
        tops.add(tops.last + height);
      }
      _propertyTops[layer.id] = tops;
    }
  }

  List<_ArtworkLane> _artworkLanesAfter(String path) =>
      _artworkLanes[_artworkAfter[path]?.id.toString()]?.lanes ?? const [];

  ArtworkEditTarget? revealedArtwork(String clip) {
    final target = _artworkLanes[clip]?.target;
    return target == null ? null : _ui.artworkTargets.held(
        _ui.selectedComp, _ui.model, target.selection);
  }

  void _artworkLayout(String id, BridgeClip clip, double height,
      ArtworkEditTarget? target, List<LayerFoldRow> rows) {
    final clipId = clip.id.toString();
    final previous = _artworkLanes[clipId];
    final rowHeight = _rows[id]!.rowHeight;
    final heightChanged = (_artworkHeights[clip.id] ?? 0) != height;
    final lanesChanged = rows.isEmpty
        ? previous != null
        : previous?.target != target || previous?.rows != rows ||
            previous?.rowHeight != rowHeight;
    if (!heightChanged && !lanesChanged) return;
    if (heightChanged) holdHeader?.call(id, clipFoldPrefix(clip.id));
    _artworkHeights[clip.id] = height;
    if (lanesChanged) {
      if (rows.isEmpty) {
        _artworkLanes.remove(clipId);
      } else {
        _artworkLanes[clipId] = (target: target, rows: rows,
            rowHeight: rowHeight, lanes: _projectLanes(target, rows, rowHeight));
      }
    }
    _panel._foldExtrasReady();
  }

  List<_ArtworkLane> _projectLanes(ArtworkEditTarget? target,
      List<LayerFoldRow> rows, double rowHeight) {
    if (target == null || target.programmeOffset == null) return const [];
    final sourceId = target.layer.internallayerId.toString();
    return [
      for (final (index, row) in rows.indexed)
        if (laneKeysOf(row) case final keys when keys.isNotEmpty)
          (
            path: target.propertyPath(foldRowPath(sourceId, row)),
            row: row,
            keys: (target.onProgrammeClock(BridgeScalar.keyframed(keys))
                    as BridgeScalar_Keyframed).field0,
            offset: (index + 1) * rowHeight,
            target: target,
          ),
    ];
  }

  Widget? artworkBelow(String id, LayerFoldRow row) {
    final path = foldRowPath(id, row);
    final clip = _artworkAfter[path];
    final comp = _ui.selectedComp;
    if (clip == null || comp == null) return null;
    return ClipArtworkControls(
      key: ValueKey(('cut-artwork', clip.id)),
      comp: comp,
      row: _rows[id]!.entry,
      clip: clip,
      revealed: _clipReveals[clipFoldPrefix(clip.id)]?.artwork,
      onChanged: () {
        _panel.context.read<LumitState>().notifyDocumentChanged();
        _ui.model.refresh();
      },
      onLayout: (height, target, rows) {
        if (!_panel.mounted || _ui.selectedComp != comp ||
            _artworkAfter[path]?.id != clip.id) {
          return;
        }
        _artworkLayout(id, clip, height, target, rows);
      },
    );
  }

  List<SnapTarget>? _keyBase;
  Set<SnapTarget> _lastKeys = {};
  Set<SnapTarget> _closedKeys = {};
  (List<SnapTarget>, (CompositionReference?, int?)?, int)? _closedInputs;
  List<SnapTarget> _combinedTargets = const [];

  List<SnapTarget> keyTargets(List<SnapTarget> timeline, List<CutTrack> tracks,
      {Iterable<double> masterFrames = const []}) {
    final fps = _ui.model.heldFps;
    final inputs = (timeline, _revision, _summaries.length);
    if (_closedInputs != inputs) {
      _closedInputs = inputs;
      _closedKeys = {
        for (final track in tracks) ...[
          for (final frame in summary(track.entry).frames)
            SnapTarget(frame, SnapKind.keyframe, layerId: track.id),
          if (track.mayHaveClipKeys)
            for (final clip in track.clips)
              for (final local in track.clipKeyFrames(clip, fps))
                if (local >= 0 && local <= clip.endFrame - clip.startFrame)
                  SnapTarget(
                    local + (track.sound ? clip.startFrame : clip.startExact),
                    SnapKind.keyframe, layerId: track.id, clipId: clip.id.toString(),
                  ),
        ],
      };
    }
    final keys = {
      ..._closedKeys,
      for (final frame in masterFrames) SnapTarget(frame, SnapKind.keyframe),
      for (final r in _rows.values)
        for (final row in r.drawnRows)
          for (final k in laneKeysOf(row))
            SnapTarget(laneKeyFrame(k, fps), SnapKind.keyframe,
                layerId: r.entry.layer.internallayerId.toString()),
      for (final snapshot in _artworkLanes.values)
        for (final lane in snapshot.lanes)
          for (final k in lane.keys)
            SnapTarget(laneKeyFrame(k, fps), SnapKind.keyframe,
                layerId: lane.target.owner.layer.internallayerId.toString(),
                clipId: lane.target.clip.id.toString()),
    };
    if (!identical(_keyBase, timeline) || !setEquals(_lastKeys, keys)) {
      _keyBase = timeline;
      _lastKeys = keys;
      _combinedTargets = withKeyTargets(timeline, keys, _ui.playheadFrame);
    }
    return _combinedTargets;
  }

  List<LayerFoldRow> properties(String id) => _rows[id]?.drawnRows ?? const [];
  bool isOpen(String id) => _panel._isOpen(id) || _panel._animatedOnly && _rows.containsKey(id);

  void toggleLayer(String id) {
    holdHeader?.call(id, null);
    leaveProperties();
    _panel._toggle(id);
  }

  Widget outline(String id, LayerFoldRow row) {
    final entry = _rows[id]!.entry;
    final path = foldRowPath(id, row);
    return Listener(
        onPointerDown: _touchProperty,
        child: ValueListenableBuilder<TimelineSelection>(
            valueListenable: _panel._rowSelection,
            builder: (_, selection, __) => FoldRow(
                key: ValueKey('tl-keys-prop-$path'),
                comp: _ui.selectedComp!,
                layer: entry.layer,
                row: row,
                path: path,
                valueColumn: const ValueColumn(renderGroupWidth, 2),
                timingsColumn: const ValueColumn(0, 0),
                baseIndent: 6,
                selectedProperties: selection.properties,
                graphColours: selection.colours,
                onSelectProperty: _panel._selectProperty,
                onEditProperty: _panel._selectOnEdit,
                keysPickedOn: _panel._keysPickedOn,
                playheadFrame: _ui.playheadFrame.value,
                onSeek: _ui.scrubTo,
                onToggle: (toggled) {
                  final clip = row is FoldGroupRow ? row.effectTarget?.clip : null;
                  if (clip != null) {
                    toggleClip(id, clip);
                  } else {
                    holdHeader?.call(id, path);
                    _panel._toggle(toggled);
                  }
                },
                onFoldPaths: (paths, open) {
                  holdHeader?.call(id, path);
                  _panel._foldPaths(paths, open);
                },
                onChanged: _ui.model.refresh,
                locked: entry.info.switches.locked)));
  }

  void _pickKey(String id, bool additive) {
    final selected = additive ? {..._panel._laneKeySelection} : <String>{};
    if (!selected.remove(id)) selected.add(id);
    _panel._onLaneKeysSelected(selected);
  }

  Iterable<SelectedKey> _places(LayerRow layer,
      {Set<String>? selected, Rect? box, TimelineAxis? axis}) sync* {
    if (layer.entry.info.switches.locked) return;
    final lanes = <(LayerFoldRow, String, double, List<BridgeKeyframe>, ArtworkEditTarget?)>[];
    for (final (index, row) in layer.drawnRows.indexed) {
      final path = foldRowPath(layer.id, row);
      final top = _propertyTops[layer.id]![index];
      lanes.add((row, path, top, laneKeysOf(row), null));
      for (final lane in _artworkLanesAfter(path)) {
        if (!lane.target.info.switches.locked) {
          lanes.add((lane.row, lane.path, top + lane.offset, lane.keys, lane.target));
        }
      }
    }
    for (final (row, path, top, keys, artwork) in lanes) {
      final height = artwork == null ? rowHeight(layer.id, row) : layer.rowHeight;
      if (box != null &&
          (top > box.bottom || top + height < box.top)) {
        continue;
      }
      for (final (i, key) in keys.indexed) {
        if (selected != null && !selected.contains('$path#$i')) continue;
        final frame = laneKeyFrame(key, _ui.model.fps);
        if (box != null &&
            (axis!.xOf(frame) < box.left || axis.xOf(frame) > box.right)) {
          continue;
        }
        yield SelectedKey(
            entry: layer.entry,
            artwork: artwork,
            row: row,
            rowId: path,
            index: i,
            frame: frame,
            top: top,
            height: height);
      }
    }
  }

  void _touchProperty(PointerDownEvent event) {
    if (event.buttons != kMiddleMouseButton) _onProperty = true;
  }

  Widget lanes(
      String id, TimelineAxis axis, bool magnet, List<SnapTarget> targets) {
    final layer = _rows[id]!;
    final rows = layer.drawnRows;
    final tops = _propertyTops[id]!;
    final (n, d) = _ui.model.fpsExact;
    return SizedBox(
        height: tops.last,
        width: axis.width,
        child: Listener(
            onPointerDown: _touchProperty,
            behavior: HitTestBehavior.opaque,
            child: IgnorePointer(
                ignoring: layer.entry.info.switches.locked,
                child: ValueListenableBuilder<Set<String>>(
                    valueListenable: _panel._laneKeys,
                    builder: (_, selected, __) {
                      final places = selected.length < 2
                          ? const <SelectedKey>[]
                          : _places(layer, selected: selected).toList();
                      return Stack(children: [
                        Positioned.fill(
                            child: MarqueeSelect(
                          onClear: () => _panel._onLaneKeysSelected({}),
                          onTapAt: (at) {
                            if (!isModifiedClick) {
                              _panel._onLaneKeysSelected({});
                              return;
                            }
                            final keyboard = HardwareKeyboard.instance;
                            if (!keyboard.isControlPressed &&
                                !keyboard.isMetaPressed) {
                              return;
                            }
                            final index = tops.indexWhere((top) => top > at.dy) - 1;
                            if (index < 0) return;
                            final row = rows[index];
                            final path = foldRowPath(id, row);
                            final relative = at.dy - tops[index];
                            final height = rowHeight(id, row);
                            final artwork = relative < height
                                ? null
                                : _artworkLanesAfter(path).where((lane) =>
                                    relative >= lane.offset &&
                                    relative < lane.offset + layer.rowHeight).firstOrNull;
                            if (relative < height
                                ? laneKeysOf(row).isEmpty
                                : artwork == null) return;
                            final channels = graphChannels(
                                layers: [layer.entry],
                                selected: [artwork?.path ?? path],
                                artworkOf: (_) => artwork?.target);
                            if (plantKeyOnChannels(
                                channels: channels,
                                frame: magnet
                                    ? axis.frameAt(at.dx).toDouble()
                                    : axis.frameAtExact(at.dx),
                                fps: _ui.model.fps,
                                fpsNum: n,
                                fpsDen: d)) {
                              _ui.model.refresh();
                            }
                          },
                          onSelect: (rect, additive) =>
                              _panel._onLaneKeysSelected({
                            if (additive) ...selected,
                            for (final k
                                in _places(layer, box: rect, axis: axis))
                              '${k.rowId}#${k.index}',
                          }),
                        )),
                        if (places.length > 1)
                          Positioned.fill(
                              child: KeyBlockMoveGrab(
                                  places: places,
                                  axis: axis,
                                  stretch: _panel._keyStretch,
                                  magnet: magnet,
                                  onMove: (move) => _moveKeys(move, magnet))),
                        Column(
                            key: const ValueKey('tl-property-lanes'),
                            children: [
                              for (final (i, row) in rows.indexed)
                                SizedBox(
                                  height: tops[i + 1] - tops[i],
                                  width: axis.width,
                                  child: Align(
                                    alignment: Alignment.topLeft,
                                    child: SizedBox(
                                      width: axis.width,
                                      height: rowHeight(id, row),
                                      child: _lane(layer, row, axis, magnet,
                                          targets, selected),
                                    ),
                                  ),
                                ),
                            ]),
                        for (final (i, row) in rows.indexed)
                          for (final lane in _artworkLanesAfter(foldRowPath(id, row)))
                            Positioned(
                              top: tops[i] + lane.offset,
                              height: layer.rowHeight,
                              width: axis.width,
                              child: IgnorePointer(
                                ignoring: lane.target.info.switches.locked,
                                child: _lane(layer, lane.row, axis, magnet,
                                    targets, selected, artwork: lane),
                              ),
                            ),
                        if (places.length > 1)
                          Positioned.fill(
                              child: KeyBlockOverlay(
                                  places: places,
                                  axis: axis,
                                  stretch: _panel._keyStretch,
                                  magnet: magnet,
                                  snapTargets: targets,
                                  fpsNum: n,
                                  fpsDen: d,
                                  project: _panel._project,
                                  comp: _ui.selectedComp,
                                  onEase: _panel._openEasePopover,
                                  onChanged: _ui.model.refresh,
                                  onSelectKey: _pickKey,
                                  onKeyMenu: _panel._laneKeyMenu)),
                      ]);
                    }))));
  }

  Widget _lane(LayerRow layer, LayerFoldRow row, TimelineAxis axis, bool magnet,
      List<SnapTarget> targets, Set<String> selected, {_ArtworkLane? artwork}) {
    final path = artwork?.path ?? foldRowPath(layer.id, row);
    final (n, d) = _ui.model.fpsExact;
    if (row is FoldSendRow && artwork == null) {
      final comp = _ui.selectedComp;
      final lane = AutomationLane(
        kind: LaneKind.send,
        scalar: row.send.level,
        id: path,
        rows: automationLaneMinRows,
        rowHeight: layer.rowHeight,
        send: row.send,
        bus: row.bus,
      );
      return AutomationLaneArea(
        key: ValueKey('ctl-send-lane-$path'),
        snapTargets: targets,
        magnet: magnet,
        lane: lane,
        target: lane.target(layer.entry, comp: comp, playing: _ui.playing),
        axis: axis,
        fps: _ui.model.fps,
        fpsNum: n,
        fpsDen: d,
        height: lane.height,
        peaks: null,
        originSeconds: 0,
        secondsPerPixel: 0,
        left: axis.xOf(max(0, layer.entry.info.inFrame.toInt())),
        right: axis.xOf(layer.entry.info.outFrame.toInt()),
        style: _panel._waveformStyle,
        selected: {
          for (final key in selected)
            if (key.startsWith('$path#'))
              if (int.tryParse(key.substring(path.length + 1)) case final index?) index,
        },
        onSelectKey: (index, additive) => _pickKey('$path#$index', additive),
        onChanged: () {
          _ui.model.refresh();
          comp?.audioPrepare();
        },
        pass: _sendPass ??= AutomationPassFeed(_ui.playing, _ui.playheadFrame),
        comp: comp,
      );
    }
    return KeyLane(
        key: ValueKey('tl-keys-$path'),
        entry: artwork?.target.entry ?? layer.entry,
        row: row,
        rowId: path,
        keys: artwork?.keys ?? laneKeysOf(row),
        axis: axis,
        fps: _ui.model.fps,
        fpsNum: n,
        fpsDen: d,
        magnet: magnet,
        barShift: 0,
        snapTargets: targets,
        selectedKeys: selected,
        stretch: _panel._keyStretch,
        onSelectKey: (i, add) => _pickKey('$path#$i', add),
        onKeyMenu: (i, at) => _panel._laneKeyMenu('$path#$i', at),
        onMoveKeys: (move) => _moveKeys(move, magnet),
        onChanged: _ui.model.refresh);
  }

  void _moveKeys(KeyStretch moved, bool magnet) {
    final (n, d) = _ui.model.fpsExact;
    final places = [
      for (final layer in _rows.values) ..._places(layer, selected: moved.keys)
    ];
    if (commitKeyGesture(
        places: places,
        moved: moved,
        whole: magnet &&
            !snapSuspended(
                controlPressed: HardwareKeyboard.instance.isControlPressed),
        fpsNum: n,
        fpsDen: d,
        project: _panel._project,
        comp: _ui.selectedComp!)) {
      _ui.model.refresh();
    }
  }
}
