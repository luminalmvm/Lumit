part of 'cut_timeline_panel_frb.dart';

typedef _FootagePlan = BridgeSelectionEdit Function(List<FootageReference>);

typedef _DropRequest = ({
  CompositionReference comp, int revision, BridgeSelectionEdit_Place action, String label,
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
          rows = await next.comp.footageLandings(action: next.action, revision: next.revision);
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
            latest.label == next.label &&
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
  _FootagePlan _planFootage(LumitUiState ui, CutLanding landing, Offset global) {
    final track = landing.track == null ? null : _tracks[landing.track!];
    final at = _pointOnLanes(global);
    if (track != null && at != null && HardwareKeyboard.instance.isAltPressed) {
      final clip = cutClipGrabAt(track, _laneAxis, at.dx)?.clip;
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
      soundOnly: soundOnly,
      linked: linked,
      arrival: arrival,
    );
  }

  void _previewDrop(CompositionReference comp, Object data, CutLanding? landing, Offset global) {
    final ui = _ui;
    final revision = _tracksRevision;
    if (data is! FootageDragData || ui == null || revision == null || landing == null) {
      _footagePreview.clear();
      _landing.value = [if (landing != null) landing];
      return;
    }
    final action = _planFootage(ui, landing, global)(data.footage);
    if (action is! BridgeSelectionEdit_Place) {
      _footagePreview.clear();
      _landing.value = [landing];
      return;
    }
    final next = (comp: comp, revision: revision, action: action, label: data.label);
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
          frame: row.startFrame,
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
            frame: clip.startFrame + drag.shift, length: clip.endFrame - clip.startFrame,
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
    final rowHeight = min(_trackHeight * _heightScale(_tracks.getRange(pane.first, pane.end)),
        pane.viewport / max(1, split ? (pane.audio ? newAudio : newVideo) : newVideo + newAudio));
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
        height = rowHeight;
        if (box.sound) {
          final first = max(_tops.last + pane.shift, scroll + (split ? 0 : newVideo * height));
          top = min(first, scroll + pane.viewport - newAudio * height) +
              (newAudio - box.fresh - 1) * height;
        } else {
          top = max(scroll, pane.shift - newVideo * height) +
              (newVideo - box.fresh - 1) * height;
        }
      }
      final x = axis.xOf(box.frame);
      final colour = box.sound ? timelineAudioTint(t, row == null ? 0 : _tracks[row].entry.info.label) : t.m.drop;
      final label = row != null ? box.label
          : box.sound ? l10n.cutNewAudioDestination : l10n.cutNewVideoDestination;
      final spec = _motion?.hoverIn ?? MotionSpec.still;
      final source = _drag.value?.destination?.from;
      final start = source != null && source >= pane.first && source < pane.end
          ? _tops[source] + pane.shift : top;
      children.add(TweenAnimationBuilder<double>(
        tween: Tween(begin: spec.isStill ? top : start, end: top),
        duration: spec.duration,
        curve: spec.curve,
        builder: (_, y, child) => Positioned(
          key: ValueKey(i == 0 ? 'ctl-landing' : 'ctl-landing-$i'),
          left: x, top: y + 1, height: max(2.0, height - 2),
          width: max(2.0, box.length * axis.perFrame),
          child: child!,
        ),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 6),
          alignment: Alignment.centerLeft,
          decoration: BoxDecoration(
            color: Color.alphaBlend(colour.withValues(alpha: 0.22), t.m.raised.withValues(alpha: 0.78)),
            border: Border.all(color: colour, width: 1.5),
            borderRadius: BorderRadius.circular(t.m.timeline.barRadius),
          ),
          child: Text(label, maxLines: 1, overflow: TextOverflow.ellipsis,
              style: t.small.copyWith(color: t.textPrimary)),
        ),
      ));
    }
    return Stack(children: children);
  }
}
