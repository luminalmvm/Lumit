part of 'timeline_panel_frb.dart';

class TimelineCutRows {
  TimelineCutRows._(this._panel);

  final _TimelinePanelFrbState _panel;
  final _rows = <String, LayerRow>{};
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
    if (pick != null && _panel._isOpen('${pick.layer.internallayerId}')) {
      _panel._setOpen(prefix!, true);
    }
  }

  final _flow = <String, BridgeFlowParams>{};
  final _driven = <String, Map<String, DrivenParam>>{};
  final _loaded = <String>{};
  (CompositionReference?, int?)? _revision;

  void update(Iterable<BridgeLayerEntry> entries, double height,
      Map<String, bool> audio) {
    final openedIds = {
      for (final e in entries)
        if (_panel._isOpen('${e.layer.internallayerId}') ||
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
      _revision = revision;
      _flow.clear();
      _driven.clear();
      _loaded.clear();
    }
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
    _panel._visibleKeyCounts = {
      for (final r in rows)
        for (final prop in r.drawnRows)
          foldRowPath(r.id, prop): laneKeysOf(prop).length
    };
    _panel._visiblePropertyPaths = _panel._visibleKeyCounts.keys.toList();
    _panel
        ._publishRowSelection(_panel._colourOfChannels(_panel._channelsNow()));
    _panel._publishLaneKeys();
  }

  List<SnapTarget> keyTargets(List<SnapTarget> timeline) {
    if (!expanded) return timeline;
    final frames = {
      for (final r in _rows.values)
        for (final row in r.drawnRows)
          for (final k in laneKeysOf(row)) laneKeyFrame(k, _ui.model.heldFps)
    };
    return withKeyTargets(timeline, frames, _ui.playheadFrame);
  }

  List<LayerFoldRow> properties(String id) => _rows[id]?.drawnRows ?? const [];
  bool isOpen(String id) => _rows.containsKey(id);

  void toggleLayer(String id) {
    final pick = _ui.cutClip.value;
    if (!_panel._isOpen(id) &&
        pick != null &&
        '${pick.layer.internallayerId}' == id) {
      _panel._setOpen(clipFoldPrefix(pick.clip), true);
    }
    if (_panel._isOpen(id) &&
        pick != null &&
        '${pick.layer.internallayerId}' == id) {
      _panel._dropSelectionUnder(clipFoldPrefix(pick.clip));
      leaveProperties();
    }
    _panel._toggle(id);
  }

  Widget outline(String id, LayerFoldRow row) {
    final entry = _rows[id]!.entry;
    final path = foldRowPath(id, row);
    return Listener(
        onPointerDown: (_) => _onProperty = true,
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
                onToggle: _panel._toggle,
                onFoldPaths: _panel._foldPaths,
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
    for (final (index, row) in layer.drawnRows.indexed) {
      final top = index * layer.rowHeight;
      if (box != null &&
          (top > box.bottom || top + layer.rowHeight < box.top)) {
        continue;
      }
      final path = foldRowPath(layer.id, row);
      for (final (i, key) in laneKeysOf(row).indexed) {
        if (selected != null && !selected.contains('$path#$i')) continue;
        final frame = laneKeyFrame(key, _ui.model.fps);
        if (box != null &&
            (axis!.xOf(frame) < box.left || axis.xOf(frame) > box.right)) {
          continue;
        }
        yield SelectedKey(
            entry: layer.entry,
            row: row,
            rowId: path,
            index: i,
            frame: frame,
            top: top,
            height: layer.rowHeight);
      }
    }
  }

  Widget lanes(
      String id, TimelineAxis axis, bool magnet, List<SnapTarget> targets) {
    final layer = _rows[id]!;
    final rows = layer.drawnRows;
    final (n, d) = _ui.model.fpsExact;
    return SizedBox(
        height: rows.length * layer.rowHeight,
        width: axis.width,
        child: Listener(
            onPointerDown: (_) => _onProperty = true,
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
                            final row = rows[(at.dy / layer.rowHeight)
                                .floor()
                                .clamp(0, rows.length - 1)];
                            if (laneKeysOf(row).isEmpty) return;
                            final channels = graphChannels(
                                layers: [layer.entry],
                                selected: [foldRowPath(id, row)]);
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
                              for (final row in rows)
                                SizedBox(
                                    height: layer.rowHeight,
                                    width: axis.width,
                                    child: _lane(layer, row, axis, magnet,
                                        targets, selected))
                            ]),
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
      List<SnapTarget> targets, Set<String> selected) {
    final path = foldRowPath(layer.id, row);
    final (n, d) = _ui.model.fpsExact;
    return KeyLane(
        key: ValueKey('tl-keys-$path'),
        entry: layer.entry,
        row: row,
        rowId: path,
        keys: laneKeysOf(row),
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
