part of 'timeline_panel_frb.dart';

class _ClipReveal {
  final RevealFilter filter;
  final String? action;
  final Set<String> selected;
  Set<String> placementPaths = const {};
  List<LayerFoldRow>? artwork;

  _ClipReveal(this.filter, {this.action, this.selected = const {}});

  ClipRevealRows get rows => (filter: filter, action: action,
      picked: action == null ? selected : placementPaths,
      artwork: artwork);
}

class TimelineProperties {
  TimelineProperties._(this._panel);

  final TimelineEditorState<StatefulWidget> _panel;
  final _rows = <String, LayerRow>{};
  final _propertyTops = <String, List<double>>{};
  AutomationPassFeed? _sendPass;

  void dispose() {
    _panel._ui?.model.showControls(this, const {});
    _sendPass?.dispose();
  }

  double rowHeight(String id, LayerFoldRow row) =>
      _rows[id]!.rowHeight * (row is FoldSendRow ? automationLaneMinRows : 1);

  void showSends(String id) {
    holdHeader?.call(id, null);
    _panel._foldPaths([id, audioPath(id), sendsPath(id)], true);
  }
  bool _onProperty = false;
  bool get editingProperties => _panel._graph ||
      (expanded && (_onProperty || _panel._laneKeySelection.isNotEmpty));
  bool get expanded => _rows.isNotEmpty;
  bool get magnet => _panel._magnet;
  set magnet(bool value) => _panel._magnet = value;
  LumitUiState get _ui => _panel._ui!;

  void leaveProperties() {
    _onProperty = false;
    if (_panel._laneKeySelection.isNotEmpty) {
      _panel._laneKeySelection.clear();
      _panel._publishLaneKeys();
    }
  }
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
  int cutFrames = 1;
  void Function(double, double)? showCutWindow;
  ValueChanged<UuidValue>? showCutLayer;

  ({double start, double end})? _window() {
    final scroll = inGraph ? _panel._hLane : cutScroll;
    if (scroll == null) return null;
    final position = positionOf(scroll);
    if (position == null || !position.hasContentDimensions || position.viewportDimension <= 0) {
      return null;
    }
    return navigatorWindow(
        offset: position.pixels,
        viewport: position.viewportDimension,
        content: position.viewportDimension + position.maxScrollExtent,
        frames: inGraph ? _panel._laneFrames : cutFrames,
        pad: inGraph ? _panel._axisPad : TimelineAxis.pad);
  }

  void rememberWindow(UuidValue? id) {
    final window = _window();
    if (id != null && window != null) {
      _ui.cutWindows[id] = (window.start, window.end - window.start);
    }
  }

  void transferWindow(TimelineMode next) {
    final graph = next == TimelineMode.graph;
    final window = _window();
    if (window == null) return;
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
    final ids = _ui.timelineClipIds.value;
    bool stale(String path) =>
        path.startsWith('c:') && !ids.contains(path.split('/').first.substring(2));
    if (_panel._selectedProperties.any(stale)) {
      _panel._selectedProperties.removeWhere(stale);
      _panel._publishPropertySelection();
    }
    _panel._laneKeySelection.removeWhere(stale);
    _panel._graphKeySelection.removeWhere(stale);
    _panel._publishLaneKeys();
    if (_disclosed.isEmpty) return;
    final selected = _byLayer(ids.map((id) => 'c:$id'));
    var changed = false;
    for (final entry in _byLayer(_disclosed).entries) {
      final previous = entry.value;
      final next = selected[entry.key] ?? const <String>{};
      if (next.isEmpty && ids.isEmpty && previous.length == 1) continue;
      final reveal = _clipReveals[previous.first];
      final manual = previous.any(_panel._open.contains);
      if (setEquals(previous, next)) continue;
      if (!changed) holdHeader?.call(entry.key, null);
      changed = true;
      for (final path in previous.difference(next)) {
        _forgetRoot(path);
      }
      for (final path in next.difference(previous)) {
        if (manual) _panel._open.add(path);
        if (reveal != null && (reveal.filter != RevealFilter.picked || reveal.action != null)) {
          _clipReveals[path] = _ClipReveal(reveal.filter, action: reveal.action);
        }
      }
    }
    if (changed) {
      _artworkRevealRevision = null;
      _panel._foldExtrasReady();
    }
  }

  Map<String, Set<String>> _byLayer(Iterable<String> paths) {
    final result = <String, Set<String>>{};
    for (final path in paths) {
      final match = _ui.model.placement(path.substring(2));
      if (match != null) {
        (result[match.entry.layer.internallayerId.toString()] ??= {}).add(path);
      }
    }
    return result;
  }

  void _forgetRoot(String path) {
    _panel._open.remove(path);
    _clipReveals.remove(path);
    _panel._revealFolds.removeWhere((p, _) => p == path || isUnderPath(path, p));
    _panel._dropSelectionUnder(path);
  }

  void Function(String layer, String? path, {bool reveal})? holdHeader;
  List<BridgeLayerEntry>? _clipLayers;
  Set<String> _clipPaths = {};
  Map<String, List<BridgeClip>> _openedClips = {};
  late final _clipReveals = {
    for (final path in _ui.keyedClips)
      path: _ClipReveal(RevealFilter.keyframed),
  };

  void rememberKeys() {
    _ui.keyedClips
      ..clear()
      ..addAll(_clipReveals.keys.where(
          (path) => _clipReveals[path]?.filter == RevealFilter.keyframed));
  }

  Map<String, ClipRevealRows> get clipReveal => {
        for (final item in _clipReveals.entries) item.key: item.value.rows,
      };

  bool hasReveal(String path) => _clipReveals.containsKey(path);

  Set<String> get _pickedClipIds => {
    for (final id in _ui.timelineClipIds.value)
      if (_ui.model.placement(id) case final match? when hasTimelineClips(match.entry)) id,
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
    final primary = _ui.cutClip.value;
    if (primary != null) holdHeader?.call('${primary.layer.internallayerId}', null, reveal: true);
    if (filter == RevealFilter.modified && comp != null) {
      final size = comp.getSize();
      _panel._revealCompWidth = size.width.toDouble();
      _panel._revealCompHeight = size.height.toDouble();
    }
    final targets = _byLayer(ids.map((id) => 'c:$id'));
    for (final entry in _byLayer(_disclosed).entries) {
      if (!targets.containsKey(entry.key)) continue;
      for (final path in entry.value) {
        if (!ids.contains(path.substring(2))) _forgetRoot(path);
      }
    }
    for (final id in ids) {
      final path = 'c:$id';
      _clipReveals.remove(path);
      _panel._revealFolds.removeWhere((p, _) => p == path || isUnderPath(path, p));
      if (filter != RevealFilter.picked || action != null) {
        _panel._dropSelectionUnder(path);
      }
      if (filter == null) continue;
      _clipReveals[path] = _ClipReveal(filter, action: action,
          selected: filter == RevealFilter.picked && action == null
              ? _panel._revealPicked.where((p) => isUnderPath(path, p)).toSet()
              : const {});
    }
    if (filter != null && comp != null) {
      _readArtworkReveals(comp);
      if (action == 'reveal.effects') {
        for (final id in ids) {
          for (final path in _clipReveals['c:$id']!.placementPaths) {
            _panel._revealFolds[path] = false;
          }
        }
      }
    }
  }

  void _readArtworkReveals(CompositionReference comp) {
    final opened = openedClips;
    final layers = !_panel._editorial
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
              : _panel._revealPaths(source, artwork.entry, action).toSet();
          final rows = artworkTimelineRows(artwork, open: const {},
              reveal: reveal.filter, picked: picked);
          if (rows.isNotEmpty) reveal.artwork = rows;
        } catch (_) {}
      }
    }
  }

  (CompositionReference?, int?)? _artworkRevealRevision;

  void refreshArtworkReveals({bool immediate = false}) {
    if (_clipReveals.isEmpty) {
        return;
      }
    final revision = (_ui.selectedComp, _ui.model.heldRevision);
    final comp = revision.$1;
    if (comp == null || revision == _artworkRevealRevision) return;
    _artworkRevealRevision = revision;
    if (immediate) {
      _readArtworkReveals(comp);
      return;
    }
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!_panel.mounted ||
          revision != (_ui.selectedComp, _ui.model.heldRevision) ||
          _clipReveals.isEmpty) {
        return;
      }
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
    if (action == 'reveal.masks' && (clip.placementTransform?.masks.isNotEmpty ?? false)) {
      return {masksPath(path)};
    }
    final axis = revealTransformAxis(action);
    final effect = effectPath(path, '${clip.transformEffect ?? clip.id}');
    return switch (axis) {
      'position' || 'scale' || 'anchor' => {'$effect/${axis}_x', '$effect/${axis}_y'},
      'rotation' || 'opacity' => {'$effect/$axis'},
      _ => const {},
    };
  }

  Set<String> get _disclosed => {
    ..._panel._open.where((p) => p.startsWith('c:') && !p.contains('/')),
    ..._clipReveals.keys,
  };

  void _inspect(Set<String> paths) {
    _ui.model.showControls(this, {
      for (final path in paths)
        if (_ui.model.placement(path.substring(2)) case final match?)
          match.clip.id,
    });
  }

  Map<String, List<BridgeClip>> get openedClips {
    final layers = _ui.model.heldLayers;
    if (!identical(layers, _clipLayers)) {
      _clipReveals.removeWhere((path, _) =>
          _ui.model.placement(path.substring(2)) == null);
    }
    final paths = _disclosed;
    if (identical(layers, _clipLayers) && setEquals(paths, _clipPaths)) return _openedClips;
    _inspect(paths);
    _clipLayers = _ui.model.heldLayers;
    _clipPaths = paths;
    final found = <String, List<BridgeClip>>{};
    for (final path in paths) {
      final match = _ui.model.placement(path.substring(2));
      if (match == null) continue;
      final row = match.entry.layer.internallayerId.toString();
      (found[row] ??= []).add(match.clip);
    }
    for (final clips in found.values) {
      if (clips.length > 1) {
        clips.sort((a, b) => a.startFrame.compareTo(b.startFrame));
      }
    }
    WidgetsBinding.instance.addPostFrameCallback((_) => _readClipDriven(found));
    return _openedClips = found;
  }

  Map<String, DrivenParam> clipDriven = const {};

  void _readClipDriven(Map<String, List<BridgeClip>> opened) {
    if (!_panel.mounted || !identical(opened, _openedClips)) return;
    final read = {
      for (final clip in opened.values.expand((clips) => clips))
        if (clip.hasAppliedEffects)
          if (_ui.model.placement('${clip.id}') case final match?)
            ...drivenParamsOf(match.entry.layer.forGraph(clip.id)),
    };
    if (mapEquals(read, clipDriven)) return;
    clipDriven = read;
    _panel._foldExtrasReady();
  }

  String? ownerOf(String path) {
    if (!path.startsWith('c:')) return null;
    final id = path.split('/').first;
    for (final entry in _openedClips.entries) {
      if (entry.value.any((c) => clipFoldPrefix(c.id) == id)) return entry.key;
    }
    return null;
  }

  Set<String> get revealedSequences => {
    if (_clipReveals.isNotEmpty)
      for (final entry in openedClips.entries)
        if (entry.value.any((c) => hasReveal(clipFoldPrefix(c.id)))) entry.key,
  };

  void dismissSequence(String id) {
    for (final clip in _openedClips[id] ?? const <BridgeClip>[]) {
      _clipReveals.remove(clipFoldPrefix(clip.id));
    }
  }

  Set<String> _shownClips = const {};
  Set<String> get openClipPaths => _shownClips;
  bool clipOpen(UuidValue id) => _shownClips.contains(clipFoldPrefix(id));

  String path(String id, LayerFoldRow row) => _rows[id]!.pathOf(row);

  double? propertyTop(String id, String path) {
    final index = properties(id).indexWhere((row) => _rows[id]!.pathOf(row) == path);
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
    if (opening && entry != null) {
      _ui.selectTimelineClip(entry.layer, id);
    }
    for (final old in _byLayer(_disclosed)[layer] ?? const <String>{}) {
      _forgetRoot(old);
    }
    final picked = _ui.timelineClipIds.value.contains(id.toString())
        ? _byLayer(_pickedClipIds.map((id) => 'c:$id'))[layer] : null;
    _panel._setClipsOpen(picked ?? {path}, opening);
    _inspect(_disclosed);
  }

  final _driven = <String, Map<String, DrivenParam>>{};
  final _loaded = <String>{};
  final _summaries = Map<BridgeLayerEntry, ({List<BridgeKeyframe> keys, SummaryMarks marks})>.identity();
  final _pendingSummaries = <String, BridgeLayerEntry>{};
  final _projectedInputs = <String, BridgeEffectInstanceInfo>{};
  (CompositionReference?, int?, int)? _revision;

  ({List<BridgeKeyframe> keys, SummaryMarks marks}) summary(BridgeLayerEntry entry) {
    final id = entry.layer.internallayerId.toString();
    if (_summaries[entry] case final cached?) return cached;
    if (_pendingSummaries.isEmpty) {
      final revision = _revision;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!_panel.mounted || revision != _revision) return;
        var changed = false;
        for (final item in _pendingSummaries.entries) {
          final layer = item.value;
          final keys = [
            ...layerKeys(entry: layer, hasAudio: _ui.model.media.hasAudio(layer)),
            if (_projectedInputs[item.key] case final inputs?)
              for (final param in inputs.values) ...effectValueKeys(param.value),
          ];
          _summaries[layer] = (keys: keys, marks: summaryMarks(keys, _ui.model.heldFps));
          changed |= keys.isNotEmpty;
        }
        _pendingSummaries.clear();
        if (changed) _panel._foldExtrasReady();
      });
    }
    _pendingSummaries[id] = entry;
    return (keys: const [], marks: noSummaryMarks);
  }

  void update(Iterable<BridgeLayerEntry> entries, double height) {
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
    final revision = (_ui.selectedComp, _ui.model.heldRevision, _ui.model.media.generation);
    if (_revision != revision) {
      if (_revision?.$3 == revision.$3 && _summaries.isNotEmpty) {
        final live = Set<BridgeLayerEntry>.identity()..addAll(entries);
        _summaries.removeWhere((entry, _) => !live.contains(entry));
      } else {
        _summaries.clear();
      }
      _revision = revision;
      _driven.clear();
      _loaded.clear();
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
        if (e.info.wired && e.info.effects.isNotEmpty &&
            _loaded.add(e.layer.internallayerId.toString()))
          e
    ];
    if (missing.isNotEmpty) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!_panel.mounted || _revision != revision) return;
        for (final e in missing) {
          _panel._readFoldExtras(e, _driven);
        }
        _panel._foldExtrasReady();
      });
    }
    final rows = layerRows(
        layers: opened,
        open: _panel._open,
        lanesShut: _panel._folds.lanesShut,
        rowHeight: height,
        hasAudio: _ui.model.media.audioLayers,
      audioOnly: _ui.model.media.audioOnly,
        cutClips: clips,
      clipArtwork: _panel._clipBindingFor,
        cutClipReveal: clipReveal,
        cutLayout: true,
        driven: _driven,
        clipDriven: clipDriven,
        reveal: _panel._animatedOnly ? everyLayerKeyframed : _panel._revealed,
        revealFolds: _panel._revealFolds,
        namedReveals: _panel._namedReveals,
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
    _propertyTops.clear();
    for (final layer in _rows.values) {
      final tops = <double>[0];
      for (final row in layer.drawnRows) {
        tops.add(tops.last + rowHeight(layer.id, row));
      }
      _propertyTops[layer.id] = tops;
    }
    final shown = {
      for (final layer in _rows.values)
        if (layer.layerPropertiesOpen && canRetime(layer.entry))
          for (final clip in layer.entry.cutInfo?.clips ?? const <BridgeClip>[])
            clipFoldPrefix(clip.id),
      for (final layer in _rows.values) ...layer.openClips,
    };
    if (!setEquals(shown, _shownClips)) _shownClips = shown;
    _panel._indexSharedLanes(rows);
    final channels = _panel._channelsNow();
    _panel._carryKeyPicks(rows, channels);
    _panel._publishRowSelection(_panel._colourOfChannels(channels));
    _panel._publishLaneKeys();
  }

  List<SnapTarget>? _keyBase;
  Set<SnapTarget> _lastKeys = {};
  Set<SnapTarget> _closedKeys = {};
  (List<SnapTarget>, (CompositionReference?, int?, int)?, int, int)? _closedInputs;
  List<SnapTarget> _combinedTargets = const [];

  CompositionReference? _clockOn(LayerReference layer) => switch (_ui.selectedComp) {
        final comp? when clockOf(layer) != null => onClock(comp, layer),
        _ => null,
      };

  Iterable<double> _shown(CutTrack track, Iterable<double> frames) =>
      switch (cutClock(track)) {
        null => frames,
        final clock => frames.expand(clock.showings).map((s) => s.from),
      };

  List<SnapTarget> keyTargets(List<SnapTarget> timeline, List<CutTrack> tracks,
      {Iterable<double> masterFrames = const []}) {
    final fps = _ui.model.heldFps;
    final inputs = (timeline, _revision, _summaries.length, _ui.model.stripRevision);
    if (_closedInputs != inputs) {
      _closedInputs = inputs;
      _closedKeys = {
        for (final track in tracks) ...[
          for (final frame in _shown(track, summary(track.entry).marks.frames))
            SnapTarget(frame, SnapKind.keyframe, layerId: track.id),
          for (final clip in track.keyedClips)
            for (final frame in _shown(track, clip.programmeKeys(fps, sound: track.sound)))
              SnapTarget(frame, SnapKind.keyframe, layerId: track.id, clipId: clip.id.toString()),
        ],
      };
    }
    final keys = {
      ..._closedKeys,
      for (final frame in masterFrames) SnapTarget(frame, SnapKind.keyframe),
      for (final r in _rows.values)
        if (_clockOn(r.entry.layer) case final on)
          for (final row in r.laneRows)
            for (final frame in laneKeyFrames(r.keysOf(row), fps, on))
              SnapTarget(frame, SnapKind.keyframe,
                  layerId: r.id, clipId: r.artwork[row]?.target.clip.toString()),
    };
    if (!identical(_keyBase, timeline) || !setEquals(_lastKeys, keys)) {
      _keyBase = timeline;
      _lastKeys = keys;
      _combinedTargets = withKeyTargets(timeline, keys, _ui.playheadFrame);
    }
    return _combinedTargets;
  }

  List<LayerFoldRow> properties(String id) => _rows[id]?.drawnRows ?? const [];
  bool isOpen(String id) => _rows[id]?.layerPropertiesOpen ?? false;

  void toggleLayer(String id) {
    holdHeader?.call(id, null);
    leaveProperties();
    _panel._toggle(id);
  }

  Widget outline(String id, LayerFoldRow row) {
    final owner = _rows[id]!;
    final path = owner.pathOf(row);
    return ValueListenableBuilder<TimelineSelection>(
      valueListenable: _panel._rowSelection,
      builder: (_, selection, __) => timelinePropertyRow(
        owner: owner, row: row, comp: _ui.selectedComp!,
        onPointerDown: _touchProperty,
        valueColumn: const ValueColumn(renderGroupWidth, 2),
        timingsColumn: const ValueColumn(0, 0), baseIndent: 6,
        others: selection.others[path] ?? const [],
        selected: selection.properties, colours: selection.colours,
        onSelectProperty: _panel._selectProperty,
        onEditProperty: _panel._selectOnEdit,
        keysPickedOn: _panel._keysPickedOn,
        playheadFrame: _ui.playheadFrame.value, onSeek: _ui.scrubTo,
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
          holdHeader?.call(id, path, reveal: open);
          _panel._foldPaths(paths, open);
        },
        onChanged: _ui.model.refresh,
      ),
    );
  }

  void _pickKey(String id, bool additive) {
    final selected = additive ? {..._panel._laneKeySelection} : <String>{};
    if (!selected.remove(id)) selected.add(id);
    _panel._onLaneKeysSelected(selected);
  }

  Iterable<SelectedKey> _places(LayerRow layer,
      {Set<String>? selected, Rect? box, TimelineAxis? axis}) sync* {
    if (layer.entry.info.switches.locked) return;
    final on = _clockOn(layer.entry.layer);
    for (final (index, lane) in layer.drawnRows.indexed) {
      final layout = axis == null ? null : layer.bands(lane, _ui.model.heldFps, axis.perFrame);
      for (final row in layer.members(lane)) {
        final artwork = layer.artwork[row]?.placement;
        if (artwork?.info.switches.locked == true) continue;
        final path = layer.pathOf(row);
        final keys = layer.keysOf(row);
        final band = layout?[row];
        final height = rowHeight(layer.id, row) / (band?.count ?? 1);
        final top = _propertyTops[layer.id]![index] + (band?.slot ?? 0) * height;
        if (box != null &&
            (top > box.bottom || top + height < box.top)) {
          continue;
        }
        for (final (i, key) in keys.indexed) {
          if (selected != null && !selected.contains('$path#$i')) continue;
          final frame = laneKeyFrame(key, _ui.model.fps, on);
          bool inside(double frame) =>
              axis!.xOf(frame) >= box!.left && axis.xOf(frame) <= box.right;
          if (box != null && !inside(frame) &&
              (on == null || !laneKeyFrames([key], _ui.model.fps, on).any(inside))) {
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
              height: height,
              on: on);
        }
      }
    }
  }

  void _touchProperty(PointerDownEvent event) {
    if (event.buttons != kMiddleMouseButton) _onProperty = true;
  }

  Widget lanes(
      String id, TimelineAxis axis, bool magnet, List<SnapTarget> targets,
      ClipPlacementMotion placement) {
    final motion = placement.clock;
    final layer = _rows[id]!;
    final clock = clockOf(layer.entry.layer);
    double shift(BridgeClip clip) {
      final by = placement.offset(clip);
      if (clock == null || by == 0) return by;
      final from = clip.startFrame.toDouble();
      return clock.compAt(from + by) - clock.compAt(from);
    }
    final rows = layer.drawnRows;
    final tops = _propertyTops[id]!;
    final (n, d) = _ui.model.fpsExact;
    Widget follow(ClipLane? band, Widget child) {
      if (band == null) return child;
      return AnimatedBuilder(
        animation: motion,
        child: child,
        builder: (_, lane) => Transform.translate(
          offset: Offset(shift(band.clip) * axis.perFrame, 0),
          child: lane,
        ),
      );
    }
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
                          : _places(layer, selected: selected, axis: axis).toList();
                      Widget block(Widget Function(List<SelectedKey>) build) {
                        if (layer.placements.isEmpty) return build(places);
                        return AnimatedBuilder(animation: motion, builder: (_, __) {
                          return build([
                            for (final key in places)
                              if (layer.clipOf(key.row) case final clip?)
                                key.shifted(shift(clip))
                              else key,
                          ]);
                        });
                      }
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
                            final under = axis.frameAtExact(at.dx);
                            final row = layer.atLane(
                              rows[index],
                              clock?.ownAt(under) ?? under,
                              (at.dy - tops[index]) / (tops[index + 1] - tops[index]),
                              _ui.model.heldFps,
                              axis.perFrame,
                            );
                            if (row == null) return;
                            final artwork = layer.artwork[row]?.placement;
                            if (artwork?.info.switches.locked == true) return;
                            final path = layer.pathOf(row);
                            final channels = graphChannels(
                                scope: _ui.propertyScope,
                                layers: [layer.entry],
                                selected: [path],
                                artworkOf: (_) => artwork);
                            if (plantKeyOnChannels(
                                channels: channels,
                                animateStatic: row is FoldAnimationRow,
                                frame: magnet
                                    ? axis.frameAt(at.dx).toDouble()
                                    : axis.frameAtExact(at.dx),
                                fps: _ui.model.fps,
                                fpsNum: n,
                                fpsDen: d)) {
                              _ui.requestSelectProperty(path);
                              _ui.model.refresh();
                            }
                          },
                          selected: () => _panel._laneKeys.value,
                          hits: (rect) => {
                            for (final k in _places(layer, box: rect, axis: axis))
                              '${k.rowId}#${k.index}',
                          },
                          onSelect: _panel._onLaneKeysSelected,
                        )),
                        if (places.length > 1)
                          Positioned.fill(
                              child: block((places) => KeyBlockMoveGrab(snapTargets:targets,
                                  places: places,
                                  axis: axis,
                                  stretch: _panel._keyStretch,
                                  magnet: magnet,
                                  onMove: (move) => _moveKeys(move, magnet)))),
                        Column(
                            key: const ValueKey('tl-property-lanes'),
                            children: [
                              for (final (i, row) in rows.indexed)
                                SizedBox(
                                  height: tops[i + 1] - tops[i],
                                  width: axis.width,
                                  child: layer.lane(row, _ui.model.heldFps, axis.perFrame, (part, band) => IgnorePointer(
                                    ignoring: layer.artwork[part]?.info.switches.locked == true,
                                    child: follow(band, _lane(layer, part, axis, magnet, targets, selected, band)),
                                  )),
                                ),
                              ]),
                        if (places.length > 1)
                          Positioned.fill(
                              child: block((places) => KeyBlockOverlay(
                                scope: _ui.propertyScope,
                                  places: places,
                                  axis: axis,
                                  stretch: _panel._keyStretch,
                                  magnet: magnet,
                                  snapTargets: targets,
                                  fpsNum: n,
                                  fpsDen: d,
                                  comp: _ui.selectedComp,
                                  onEase: _panel._openEasePopover,
                                  onMove: (move)=>_moveKeys(move, magnet),
                                  onStage: (move)=>_moveKeys(move,magnet),
                                  onSelectKey: _pickKey,
                                  onKeyMenu: _panel._laneKeyMenu))),
                      ]);
                    }))));
  }

  Widget _lane(LayerRow layer, LayerFoldRow row, TimelineAxis axis, bool magnet,
      List<SnapTarget> targets, Set<String> selected, ClipLane? band) {
    final path = layer.pathOf(row);
    final artwork = layer.artwork[row]?.placement;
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
      return ClockedRows(layer: layer.entry.layer, axis: axis, builder: (axis, _) => AutomationLaneArea(
        key: ValueKey('ctl-send-lane-$path'),
        snapTargets: onOwnClock(targets, axis),
        magnet: magnet,
        lane: lane,
        target: lane.target(layer.entry, comp: comp, playing: _ui.playing),
        axis: axis,
        fps: _ui.model.fps,
        fpsNum: n,
        fpsDen: d,
        height: lane.height,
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
      ));
    }
    return KeyLane(
        key: ValueKey('tl-keys-$path'),
        entry: artwork?.entry ?? layer.entry,
        row: row,
        rowId: path,
        band: band,
        keys: layer.keysOf(row),
        summaryKeys: layer.foldedKeysOf(row),
        axis: axis,
        fps: _ui.model.fps,
        fpsNum: n,
        fpsDen: d,
        magnet: magnet,
        barShift: 0,
        on: _clockOn(layer.entry.layer),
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
    final ids = <String, String>{};
    if (commitKeyGesture(
        ids: ids,
        scope: _ui.propertyScope,
        places: places,
        moved: moved,
        whole: magnet &&
            !snapSuspended(
                controlPressed: ctrlHeld()),
        fpsNum: n,
        fpsDen: d,
        comp: _ui.selectedComp!)) {
      if (ids.entries.any((e) => e.key != e.value)) {
        _panel._onLaneKeysSelected(
            {for (final id in _panel._laneKeySelection) ids[id] ?? id});
      }
      _ui.model.refresh();
    }
  }
}
