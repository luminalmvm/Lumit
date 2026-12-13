part of 'cut_timeline_panel_frb.dart';

class _CutMicrophone extends ChangeNotifier {
  CutRecording? _input;
  Timer? _timer;
  LumitUiState? _ui;
  int? _syncFrame;
  int _leadIn = 0;
  bool _withPlayback = false;
  bool _disposed = false;
  bool busy = false;
  LayerReference? layer;
  BridgeRecordingMeter? meter;
  Future<void> Function()? _save;
  Future<void>? _closing;

  bool get recording => _input != null;

  Future<void> start(LumitState app, LumitUiState ui, CompositionReference comp,
      LayerReference target) async {
    if (busy ||
        recording ||
        _disposed ||
        comp != ui.selectedComp ||
        app.finishCutRecording != null) return;
    final project = app.project;
    final at = ui.playheadFrame.value;
    final last = ui.model.durationFrames - 1;
    final opened = Completer<void>();
    Future<void> finishForLeaving() async {
      await opened.future;
      await stop();
    }

    app.finishCutRecording = finishForLeaving;
    busy = true;
    layer = target;
    _changed();
    CutRecording input;
    try {
      input = await comp.startCutRecording(target: target);
    } catch (error) {
      busy = false;
      layer = null;
      if (app.finishCutRecording == finishForLeaving)
        app.finishCutRecording = null;
      opened.complete();
      if (!_disposed) app.postNotice(_recordingError(error), error: true);
      _changed();
      return;
    }
    _input = input;
    _save = () async {
      final path = input.filePath();
      try {
        final take = await input.finish();
        if (app.project != project) {
          app.postNotice(l10n.cutMicSavedFile(path));
          return;
        }
        try {
          final placed = comp.cutPlaceRecording(
              take: take,
              target: target,
              atFrame: _syncFrame ?? at,
              offset: _leadIn,
              name: l10n.cutMicTakeName);
          app.notifyDocumentChanged();
          if (!_disposed && ui.selectedComp == comp) {
            ui.model.refresh();
            ui.setSelection([placed.layer]);
            ui.seekAfterEdit(placed.endFrame);
          }
          if (placed.interrupted) {
            app.postNotice(l10n.cutMicInterrupted);
          }
          if (placed.differentLayer) app.postNotice(l10n.cutMicDifferentLayer);
        } catch (_) {
          app.postNotice(l10n.cutMicSavedFile(path), error: true);
        }
      } catch (error) {
        app.postNotice(_recordingError(error), error: true);
      } finally {
        if (app.finishCutRecording == finishForLeaving)
          app.finishCutRecording = null;
      }
    };
    busy = false;
    opened.complete();
    _changed();
    if (_disposed || ui.selectedComp != comp || app.project != project) {
      await stop();
      return;
    }
    _ui = ui;
    _timer = Timer.periodic(const Duration(milliseconds: 100), (_) {
      if (ui.selectedComp != comp) {
        unawaited(stop());
        return;
      }
      meter = input.meter();
      if (meter?.interrupted ?? true) {
        unawaited(stop());
      } else {
        _changed();
      }
    });
    try {
      ui.scrubTo(at);
      if (at < last) {
        ui.frameArrived.addListener(_firstFrame);
        ui.play(loopMode: LoopMode.once, range: (start: 0, end: last + 1));
        _withPlayback = true;
      }
    } catch (_) {
      ui.frameArrived.removeListener(_firstFrame);
    }
  }

  void _firstFrame() {
    final ui = _ui;
    if (ui == null || !ui.playing.value) return;
    ui.frameArrived.removeListener(_firstFrame);
    scheduleMicrotask(() {
      if (busy || _ui != ui || !ui.playing.value) return;
      final status = _input?.meter();
      if (status == null) return;
      _leadIn = status.frames;
      _syncFrame = ui.playheadFrame.value;
    });
  }

  Future<void> stop() {
    if (_closing case final closing?) return closing;
    final save = _save;
    if (save == null) return Future.value();
    return _closing = _stop(save);
  }

  Future<void> _stop(Future<void> Function() save) async {
    busy = true;
    _save = null;
    _timer?.cancel();
    _timer = null;
    final ui = _ui;
    _ui = null;
    ui?.frameArrived.removeListener(_firstFrame);
    if (_withPlayback && (ui?.playing.value ?? false)) {
      try {
        ui!.stopPlayback(restorePlayhead: false);
      } catch (_) {}
    }
    _withPlayback = false;
    _changed();
    await save();
    busy = false;
    _input = null;
    _syncFrame = null;
    _leadIn = 0;
    layer = null;
    meter = null;
    _closing = null;
    _changed();
  }

  void _changed() {
    if (!_disposed) notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(stop());
    super.dispose();
  }

  static String _recordingError(Object error) => switch (error) {
        BridgeRecordingError.noDevice => l10n.cutMicNoDevice,
        BridgeRecordingError.busy => l10n.cutMicBusy,
        BridgeRecordingError.file => l10n.cutMicFileError,
        BridgeRecordingError.empty => l10n.cutMicEmpty,
        BridgeRecordingError.target => l10n.cutMicTarget,
        BridgeRecordingError.unsupported => l10n.cutMicUnavailable,
        _ => l10n.cutMicDeviceError,
      };
}

extension _CutMicrophoneControls on _CutTimelinePanelFrbState {
  bool _micTarget(CutTrack track) => !kIsWeb && track.sound && !track.layerWave;

  void _toggleMicrophone(
      LumitUiState ui, CompositionReference comp, CutTrack track) {
    if (_microphone.recording && _microphone.layer == track.entry.layer) {
      unawaited(_microphone.stop());
    } else {
      unawaited(_microphone.start(
          context.read<LumitState>(), ui, comp, track.entry.layer));
    }
  }

  Widget _micButton(LumitTheme t, LumitUiState ui, CompositionReference comp,
      CutTrack track) {
    return ListenableBuilder(
      listenable: _microphone,
      builder: (context, _) {
        final active =
            _microphone.recording && _microphone.layer == track.entry.layer;
        final enabled = !_microphone.busy &&
            (active ||
                !_microphone.recording && !track.entry.info.switches.locked);
        final label = active ? l10n.cutMicStop : l10n.cutMicRecord;
        return SizedBox(
          width: switchCellWidth,
          child: LumitTooltip(
            message: label,
            child: Semantics(
              label: label,
              child: HouseButton(
                key: ValueKey('ctl-mic-${track.id}'),
                frameless: true,
                padding: EdgeInsets.zero,
                onPressed:
                    enabled ? () => _toggleMicrophone(ui, comp, track) : null,
                child: glyph.LumitIcon(
                    active ? LumitIcons.stop : LumitIcons.microphone,
                    size: iconSize,
                    colour: active ? t.error : t.textSecondary),
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _micStatus(LumitTheme t) {
    return ListenableBuilder(
      listenable: _microphone,
      builder: (context, _) {
        if (!_microphone.recording && !_microphone.busy)
          return const SizedBox.shrink();
        final meter = _microphone.meter;
        final frames = meter?.frames ?? 0;
        final seconds =
            meter == null || meter.rate == 0 ? 0 : frames ~/ meter.rate;
        final elapsed =
            '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';
        final busy = _microphone.busy;
        final label = busy
            ? _microphone.recording
                ? l10n.cutMicSaving
                : l10n.cutMicStarting
            : l10n.cutMicStop;
        return Row(mainAxisSize: MainAxisSize.min, children: [
          if (!busy) ...[
            SizedBox(
                width: 26,
                height: 3,
                child: ColoredBox(
                  color: t.hairline,
                  child: Align(
                      alignment: Alignment.centerLeft,
                      child: FractionallySizedBox(
                        widthFactor: meter?.level.clamp(0, 1).toDouble() ?? 0,
                        heightFactor: 1,
                        child: ColoredBox(color: t.error),
                      )),
                )),
            const SizedBox(width: 4),
            Text(elapsed, style: t.mono.copyWith(color: t.error)),
          ],
          LumitTooltip(
              message: label,
              child: HouseButton(
                key: const ValueKey('ctl-mic-status'),
                frameless: true,
                padding: const EdgeInsets.symmetric(horizontal: 6),
                onPressed: busy ? null : () => unawaited(_microphone.stop()),
                child: busy
                    ? Text(label, style: t.small)
                    : glyph.LumitIcon(LumitIcons.stop, colour: t.error),
              )),
        ]);
      },
    );
  }
}
