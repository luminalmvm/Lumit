part of 'cut_timeline_panel_frb.dart';

class ClipEditPreview {
  ({LumitUiState ui, CompositionReference comp, int revision, int frame,
      BridgeSelectionEdit action})? _next;
  bool _queued = false;
  bool _shown = false;

  void update(LumitUiState ui, int revision, LayerReference layer, BridgeClip clip,
      BridgeSelectionEdit action, {double? near}) {
    final comp = ui.selectedComp;
    if (comp == null || revision != ui.model.heldRevision) {
      finish();
      return;
    }
    final playhead = ui.playheadFrame.value;
    final head = ui.frameOn(layer);
    int onClip(int shift) {
      final start = clip.startFrame + shift;
      return head >= start && head < clip.endFrame + shift ? head : start;
    }

    final int own = switch (action) {
      BridgeSelectionEdit_Move(:final byFrames) ||
      BridgeSelectionEdit_Slide(:final byFrames) => onClip(byFrames),
      BridgeSelectionEdit_Trim(:final startFrame, :final endFrame, :final ripple) =>
        startFrame == clip.startFrame ? endFrame - 1 : ripple ? clip.startFrame : startFrame,
      BridgeSelectionEdit_Stretch(:final frames, :final fromStart, :final ripple) =>
        !fromStart ? clip.startFrame + frames - 1 : ripple ? clip.startFrame : clip.endFrame - frames,
      BridgeSelectionEdit_Roll(:final endEdge, :final toFrame) => endEdge ? toFrame - 1 : toFrame,
      BridgeSelectionEdit_Transition(:final endEdge, :final frames) => endEdge
          ? max(clip.startFrame, clip.endFrame - max<int>(1, frames ~/ 2))
          : min(clip.endFrame - 1, clip.startFrame + frames ~/ 2),
      _ => onClip(0),
    };
    final frame = own == head ? playhead : compFrameOf(layer, own, near: near ?? playhead);
    _next = (ui: ui, comp: comp, revision: revision, frame: max(0, frame), action: action);
    if (_queued) return;
    _queued = true;
    WidgetsBinding.instance.scheduleFrameCallback((_) {
      _queued = false;
      final edit = _next;
      if (edit == null) return;
      final state = edit.ui;
      if (edit.comp != state.selectedComp || edit.revision != state.model.heldRevision ||
          state.playing.value || state.viewerSuspended.value) {
        return;
      }
      try {
        edit.comp.previewSelection(
          frame: edit.frame,
          scale: state.viewerScale,
          revision: edit.revision,
          action: edit.action,
        );
        _shown = true;
      } catch (_) {
        if (_shown) state.requestFrame();
        _shown = false;
      }
    });
  }

  int? finish({bool commit = false, bool restore = true}) {
    final edit = _next;
    _next = null;
    final shown = _shown;
    _shown = false;
    if (edit == null || edit.ui.selectedComp != edit.comp) return null;
    final changed = commit && edit.ui.commitClipEdit(edit.action, revision: edit.revision);
    if (restore && shown) edit.ui.requestFrame();
    return changed ? edit.ui.model.heldRevision : null;
  }
}

class _CutDragPreview extends ChangeNotifier implements ValueListenable<CutDrag?> {
  CutDrag? _value;

  @override
  CutDrag? get value => _value;

  set value(CutDrag? next) {
    if (_value == next) return;
    _value = next;
    notifyListeners();
  }

  void adoptTimeline() => _value = null;
}
