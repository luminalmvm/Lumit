import 'dart:async';

import 'package:flutter/foundation.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/cut/recording.dart';
import '../src/rust/api/layer.dart';
import '../l10n/strings.dart';
import 'app_state.dart';
import 'settings.dart';
import 'ui_state.dart';

class MicrophoneRecording extends ChangeNotifier {
  CutRecording? _input;
  Timer? _timer;
  LumitUiState? _ui;
  int? _syncFrame;
  int _leadIn = 0;
  bool _withPlayback = false;
  bool _disposed = false;
  bool busy = false;
  LayerReference? layer;
  LayerReference? armed;
  final _devices = <LayerReference, String>{};
  BridgeRecordingMeter? meter;
  Future<void> Function()? _save;
  Future<void>? _closing;

  bool get recording => _input != null;

  String? deviceOf(LayerReference target) => _devices[target];

  void setDevice(LayerReference target, String? device) {
    if (busy || recording) return;
    if (device == null) {
      _devices.remove(target);
    } else {
      _devices[target] = device;
    }
    _changed();
  }

  void toggleArm(LayerReference target) {
    if (busy || recording) return;
    armed = armed == target ? null : target;
    _changed();
  }

  Future<void> start(LumitState app, LumitUiState ui, CompositionReference comp,
      LayerReference target) async {
    if (busy ||
        recording ||
        _disposed ||
        comp != ui.selectedComp ||
        app.finishCutRecording != null) {
      return;
    }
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
      input = await comp.startCutRecording(
          target: target, device: deviceOf(target));
    } catch (error) {
      busy = false;
      layer = null;
      if (app.finishCutRecording == finishForLeaving) {
        app.finishCutRecording = null;
      }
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
        if (app.finishCutRecording == finishForLeaving) {
          app.finishCutRecording = null;
        }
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
