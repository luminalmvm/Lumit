import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/pop_out.dart' show NativeWindows;
import '../src/rust/api/audio_editor.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/layer.dart';
import 'app_state.dart';

class AudioPluginEditors {
  AudioPluginEditors(this._app, this._frame);

  final LumitState _app;
  final int? Function(CompositionReference) _frame;
  final _windows = <(CompositionReference, UuidValue), _EditorWindow>{};
  bool _disposed = false;

  void open(CompositionReference comp, LayerReference layer, UuidValue effect,
      UuidValue? clip, BridgeAudioEditorChrome chrome) {
    if (_disposed) return;
    final key = (comp, effect);
    if (_windows[key] case final window?) {
      window.raise = true;
      window.wake();
      return;
    }
    final window = _EditorWindow();
    _windows[key] = window;
    unawaited(_run(key, layer, clip, window, chrome));
  }

  Future<void> _run(
      (CompositionReference, UuidValue) key,
      LayerReference layer,
      UuidValue? clip,
      _EditorWindow window,
      BridgeAudioEditorChrome chrome) async {
    final (comp, effect) = key;
    final project = _app.project;
    bool current() => !_disposed && _app.project == project;
    var frame = _frame(comp) ?? 0;
    AudioPluginEditor? editor;
    StreamSubscription<bool>? changes;
    var publishing = false;
    var closed = false;
    void documentChanged() {
      if (!current() || (!publishing && window.listening)) window.wake();
    }

    try {
      final owner = await NativeWindows.mainHandle() ?? 0;
      if (!current()) return;
      if (owner == 0 && defaultTargetPlatform == TargetPlatform.windows) {
        _app.postNotice(l10n.audioPluginWindowFailed, error: true);
        return;
      }
      editor = await layer.openAudioPluginEditor(
          effect: effect,
          clip: clip,
          frame: frame,
          owner: owner,
          chrome: chrome);
      changes = editor.changes().listen((connected) {
        window.listening = true;
        if (!connected) window.failed = true;
        window.wake();
      }, onError: (Object _) => window.fail(), onDone: window.fail);
      _app.addListener(documentChanged);
      while (current()) {
        await window.wait();
        if (!current()) break;
        if (window.failed) {
          _app.postNotice(l10n.audioPluginWindowFailed, error: true);
          break;
        }
        if (!window.listening) continue;
        frame = _frame(comp) ?? frame;
        final status = await editor.poll(close: false, frame: frame);
        closed = !status.visible;
        if (!current()) break;
        if (status.changed) {
          publishing = true;
          try {
            _app.notifyDocumentChanged();
          } finally {
            publishing = false;
          }
        }
        if (closed) break;
        if (window.raise) {
          window.raise = false;
          await editor.raiseWindow();
        }
      }
    } catch (error) {
      if (current()) _app.postNotice(l10n.audioPluginWindowFailed, error: true, cause: error);
    } finally {
      if (changes != null) {
        _app.removeListener(documentChanged);
        try {
          await changes.cancel();
        } catch (_) {}
      }
      try {
        final status = closed
            ? null
            : await editor?.poll(
                close: true, frame: current() ? _frame(comp) ?? frame : frame);
        if (current() && (status?.changed ?? false)) {
          _app.notifyDocumentChanged();
        }
      } catch (_) {}
      editor?.dispose();
      _windows.remove(key);
    }
  }

  void dispose() {
    _disposed = true;
    for (final window in _windows.values) {
      window.wake();
    }
  }
}

class _EditorWindow {
  bool raise = false;
  bool failed = false;
  bool listening = false;
  Completer<void> _wake = Completer<void>();

  void fail() {
    failed = true;
    wake();
  }

  void wake() {
    if (!_wake.isCompleted) _wake.complete();
  }

  Future<void> wait() async {
    await _wake.future;
    _wake = Completer<void>();
  }
}
