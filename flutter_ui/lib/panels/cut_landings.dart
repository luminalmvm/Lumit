part of 'cut_timeline_panel_frb.dart';

typedef _FootagePlan = BridgeSelectionEdit Function(List<FootageReference>);

typedef _DropRequest = ({
  CompositionReference comp, int revision, BridgeSelectionEdit_Place action, String label,
  PendingMedia? pending,
});

class _FootagePreview {
  _DropRequest? _pending;
  bool _busy = false;

  void clear() => _pending = null;

  Future<void> show(_DropRequest request,
      void Function(_DropRequest, List<BridgeClipLanding>) publish) async {
    if (_pending == request) return;
    _pending = request;
    if (_busy) return;
    _busy = true;
    try {
      while (_pending != null) {
        final next = _pending!;
        List<BridgeClipLanding> rows;
        try {
          rows = await next.comp.footageLandings(
              action: next.action, revision: next.revision, pending: next.pending);
        } on BridgeError {
          rows = const [];
        }
        final latest = _pending;
        if (latest == null) break;
        if (latest == next) {
          publish(next, rows);
          break;
        }
        if (latest.comp == next.comp && latest.revision == next.revision &&
            latest.label == next.label && latest.pending == next.pending &&
            latest.action == next.action.copyWith(atFrame: latest.action.atFrame)) {
          publish(next, rows);
        }
      }
    } finally {
      _busy = false;
    }
  }
}

extension _CutLandings on _CutTimelinePanelFrbState {
  int _itemFrames(LumitUiState ui, ItemReference item, [BridgeSourceDrag? sourceDrag]) {
    final still = (5 * ui.model.fps).round();
    return switch (item) {
      ItemReference_Footage(:final field0) =>
        ui.footageFramesHere(field0, sourceDrag: sourceDrag) ?? still,
      ItemReference_Composition(:final field0) => ui.framesHere(field0),
      ItemReference_Solid() => still,
      _ => 0,
    };
  }

  Future<void> _dropItems(
      CompositionReference comp, List<ItemReference> items, Offset global,
      CutLanding landing, {_FootagePlan? place}) async {
    final ui = _ui;
    if (ui == null) return;
    final footage = [
      for (final item in items)
        if (item case ItemReference_Footage(:final field0)) field0,
    ];
    if (widget.audio || !items.any((item) =>
        item is ItemReference_Composition || item is ItemReference_Solid)) {
      if (footage.isNotEmpty) {
        await _dropFootage(
            comp, footage, place ?? _planFootage(ui, landing, global));
      }
      return;
    }
    final revision = comp.documentRevision();
    var onto = landing.track == null ? null : _tracks[landing.track!].entry.layer;
    var frame = landing.frame;
    final facts = <FootageReference, BridgeMediaInfo>{};
    for (final f in footage.toSet()) {
      try {
        final read = ui.itemFacts(f) ?? await f.mediaInfo();
        if (read != null) facts[f] = read;
      } catch (_) {}
    }
    if (!mounted || ui.selectedComp != comp) return;
    if (revision != comp.documentRevision()) {
      ui.reportCut(BridgeCutResult.stale);
      return;
    }
    if (!footage.every(facts.containsKey)) {
      ui.reportCut(BridgeCutResult.missingStreams);
      return;
    }
    var result = BridgeCutResult.nothing;
    var placed = false;
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      for (final item in items) {
        final CutPlaced done;
        switch (item) {
          case ItemReference_Footage(:final field0):
            final read = facts[field0];
            if (read == null) continue;
            done = cutPlaceFootage(ui, comp, [(field0, read)],
                target: onto, frame: frame);
          case ItemReference_Composition() || ItemReference_Solid():
            final landed = _cut(() => item is ItemReference_Composition
                ? comp.cutPlaceComp(
                    target: onto, comp: item.field0, atFrame: frame)
                : comp.cutPlaceSolid(
                    target: onto,
                    solid: (item as ItemReference_Solid).field0,
                    atFrame: frame));
            final went = landed == BridgeCutResult.done;
            done = (
              result: landed,
              placed: went,
              onto: onto ?? (went ? comp.getLayers().firstOrNull : null),
              frame: frame + _itemFrames(ui, item),
            );
          default:
            continue;
        }
        result = done.result;
        placed |= done.placed;
        if (result != BridgeCutResult.done) break;
        (onto, frame) = (done.onto, done.frame);
      }
    });
    _afterCut(result);
    if (placed && result != BridgeCutResult.done) {
      _afterCut(BridgeCutResult.done);
    }
  }

  _FootagePlan _planFootage(LumitUiState ui, CutLanding landing, Offset global, [Object? data]) {
    final track = landing.track == null ? null : _tracks[landing.track!];
    final at = _pointOnLanes(global);
    if (sourceDragOf(data) == null && track != null && at != null && HardwareKeyboard.instance.isAltPressed) {
      final (on, x) = cutAxisAt(track, _laneAxis, at.dx);
      final clip = cutClipGrabAt(track, on, x)?.clip;
      if (clip != null) return (footage) => BridgeSelectionEdit.takes(clip: clip.id, footage: footage);
    }
    final target = track?.entry.layer;
    final across = HardwareKeyboard.instance.isShiftPressed;
    final soundOnly = widget.audio;
    final linked = _linked;
    final arrival = ui.streamsArrival;
    return (footage) => BridgeSelectionEdit.place(
      footage: footage,
      target: target,
      atFrame: landing.frame,
      across: across,
      insert: false,
      soundOnly: soundOnly,
      sourceDrags: timelineSources(data),
      linked: linked,
      arrival: arrival,
    );
  }

  UuidValue? _unpackTrack(CutLanding landing) => landing.track == null
      ? null : _tracks[landing.track!].entry.layer.internallayerId;

  void _previewDrop(CompositionReference comp, Object data, Offset global) {
    final landing = _landingOf(data, global);
    _caught.value = landing?.caught;
    if (landing != null && unpackDrop(data)) {
      _footagePreview.clear();
      _landing.value = const [];
      _unpackAnchor = (y: global.dy, track: landing.track);
      _unpackPreview.show(comp, data, landing.frame, _unpackTrack(landing), (rows) {
        final space = <int, double>{};
        if (rows.any((r) => r.insertAt != null)) {
          final order = {for (final (i, entry) in _ui!.model.layers.indexed)
            entry.layer.internallayerId: i};
          final split = _pictureCount > 0 && _pictureCount < _tracks.length;
          for (final pane in _panes(_laneHeight)) {
            final indices = [for (var i = pane.first; i < pane.end; i++)
              if (_tracks[i].kind != CutTrackKind.layerSound) i];
            final slots = unpackSlots(rows, [for (final i in indices)
                _tracks[i].entry.layer.internallayerId], order,
                audio: split ? pane.audio : null);
            for (final slot in slots.entries) {
              if (indices.isEmpty || slot.key == 0 && pane.fromBottom) continue;
              final after = slot.key == 0 ? -1 : indices[slot.key - 1];
              space[after] = _trackHeight * slot.value.length;
            }
          }
        }
        if (!mapEquals(space, _unpackSpace.value)) _unpackSpace.value = space;
      });
      return;
    }
    _unpackPreview.clear();
    final ui = _ui;
    final revision = _tracksRevision;
    final pending = data is TimelineFiles ? data.media?.pending : null;
    final project = data is FootageDragData &&
        data.items.every((item) => item is ItemReference_Footage) ? data : null;
    if (project == null || data is TimelineFiles && pending == null || ui == null || revision == null || landing == null) {
      _footagePreview.clear();
      _landing.value = [if (landing != null) landing];
      return;
    }
    final action = _planFootage(ui, landing, global, project)(project.footage);
    if (action is! BridgeSelectionEdit_Place) {
      _footagePreview.clear();
      _landing.value = [landing];
      return;
    }
    final next = (comp: comp, revision: revision, action: action, label: landing.label, pending: pending);
    _footagePreview.show(next, (request, rows) {
      if (!mounted || request.revision != _tracksRevision || request.comp != _ui?.selectedComp) return;
      final boxes = <CutLanding>[];
      for (final row in rows) {
        final index = _trackOfClip.layer(row.layer);
        if (row.fresh == null && index == null) continue;
        boxes.add((
          track: index,
          sound: row.audioOnly,
          fresh: row.fresh ?? 0,
          frame: index == null ? row.startFrame
              : cutShownAt(_tracks[index], row.startFrame, near: landing.frame).floorNear,
          length: max(1, row.endFrame - row.startFrame),
          label: request.label,
          caught: null,
        ));
      }
      _landing.value = boxes;
    });
  }

  List<CutLanding> _newLayerClips(CutDrag drag) {
    final target = drag.destination;
    if (target == null || target.track != null) return const [];
    final track = _tracks[target.from];
    return [
      for (final id in drag.clips)
        if (track.clip(id) case final clip?)
          (
            track: null, sound: track.sound, fresh: 0,
            frame: cutShownAt(track, clip.startFrame + drag.shift).floorNear, length: clip.endFrame - clip.startFrame,
            label: shownClipStripName(clip), caught: null,
          )
    ];
  }

  Widget _landingBoxes(LumitTheme t, TimelineAxis axis, CutTrackPane pane, List<CutLanding> boxes) {
    if (boxes.length == 1 && boxes.first.length == 0) {
      return Stack(children: [
        Positioned(left: axis.xOf(boxes.first.frame) - 1, top: 0, bottom: 0, width: 2,
            child: ColoredBox(color: t.m.drop)),
      ]);
    }
    final split = _pictureCount > 0 && _pictureCount < _tracks.length;
    final controller = pane.audio ? _audioLane : _vLane;
    final scroll = pane.contentTop(positionOf(controller)?.pixels ?? 0) + pane.shift;
    final newVideo = boxes.where((b) => b.track == null && !b.sound)
        .fold<int>(0, (n, b) => max(n, b.fresh + 1));
    final newAudio = boxes.where((b) => b.track == null && b.sound)
        .fold<int>(0, (n, b) => max(n, b.fresh + 1));
    final emptyDivider = min(newVideo * _trackHeight,
        pane.viewport * newVideo / max(1, newVideo + newAudio));
    final videoEdge = _tracks.isEmpty ? emptyDivider : max(scroll, pane.shift);
    final audioEdge = _tracks.isEmpty ? emptyDivider : min(scroll + pane.viewport, _tops.last + pane.shift);
    final videoRoom = (videoEdge - scroll).clamp(0.0, pane.viewport);
    final audioRoom = (scroll + pane.viewport - audioEdge).clamp(0.0, pane.viewport);
    final children = <Widget>[];
    for (final (i, box) in boxes.indexed) {
      final row = box.track;
      final double top, height;
      if (row != null) {
        if (row < pane.first || row >= pane.end) continue;
        top = _tops[row] + pane.shift;
        height = _heightOf(_tracks[row]);
      } else {
        if (split && pane.audio != box.sound) continue;
        final room = box.sound ? audioRoom : videoRoom;
        final count = box.sound ? newAudio : newVideo;
        height = min(_trackHeight, room / max(1, count));
        top = box.sound
            ? max(scroll, audioEdge) + (count - box.fresh - 1) * height
            : min(scroll + pane.viewport, videoEdge) - (box.fresh + 1) * height;
      }
      final x = axis.xOf(box.frame);
      final (on, along) = cutAxisAt(row == null ? null : _tracks[row], axis, x);
      final width = max(2.0, on is! ClockedAxis ? box.length * axis.perFrame
          : on.xOf(on.frameAtExact(along) + box.length) - along);
      final colour = box.sound ? timelineAudioTint(t, row == null ? 0 : _tracks[row].entry.info.label) : t.m.drop;
      final label = row != null ? box.label
          : box.sound ? l10n.cutNewAudioDestination : l10n.cutNewVideoDestination;
      final spec = _motion?.hoverIn ?? MotionSpec.still;
      final line = height < (t.small.fontSize ?? 12) * (t.small.height ?? 1.3) + 4;
      children.add(Positioned(
        key: ValueKey(i == 0 ? 'ctl-landing' : 'ctl-landing-$i'),
        left: on is ClockedAxis && on.mirrored ? x - width : x,
        top: line ? top.clamp(scroll, max(scroll, scroll + pane.viewport - 2)) : top + 1,
        height: line ? 2 : height - 2,
        width: width,
        child: TweenAnimationBuilder<double>(
          tween: Tween(begin: row != null || spec.isStill ? 1.0 : 0.0, end: 1.0),
          duration: spec.duration,
          curve: spec.curve,
          builder: (_, progress, child) => EdgeReveal(progress: progress,
              edge: box.sound ? Alignment.topCenter : Alignment.bottomCenter, child: child!),
        child: line ? ColoredBox(color: colour) : Container(
          padding: const EdgeInsets.symmetric(horizontal: 6),
          alignment: Alignment.centerLeft,
          decoration: BoxDecoration(
            color: Color.alphaBlend(colour.withValues(alpha: 0.22), t.m.raised.withValues(alpha: 0.78)),
            border: Border.all(color: colour, width: 1.5),
            borderRadius: BorderRadius.circular(t.m.timeline.barRadius),
          ),
          child: Text(label, maxLines: 1, overflow: TextOverflow.ellipsis,
              style: t.small.copyWith(color: t.textPrimary)),
        )),
      ));
    }
    return Stack(children: children);
  }
}
