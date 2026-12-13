import 'dart:async';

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
      return;
    }
    final window = _EditorWindow();
    _windows[key] = window;
    unawaited(_run(key, layer, clip, window, chrome));
  }

  Future<void> _run((CompositionReference, UuidValue) key, LayerReference layer,
      UuidValue? clip, _EditorWindow window, BridgeAudioEditorChrome chrome) async {
    final (comp, effect) = key;
    final project = _app.project;
    bool current() => !_disposed && _app.project == project;
    var frame = _frame(comp) ?? 0;
    AudioPluginEditor? editor;
    try {
      final owner = await NativeWindows.mainHandle();
      if (!current()) return;
      if (owner == null || owner == 0) {
        _app.postNotice(l10n.audioPluginWindowFailed, error: true);
        return;
      }
      editor = await layer.openAudioPluginEditor(
          effect: effect, clip: clip, frame: frame, owner: owner, chrome: chrome);
      while (current()) {
        final open = await editor.poll(close: false);
        if (!current()) break;
        frame = _frame(comp) ?? frame;
        if (editor.apply(frame: frame)) {
          if (_frame(comp) != null) comp.audioPrepare();
          _app.notifyDocumentChanged();
        }
        if (!open) break;
        if (window.raise) {
          window.raise = false;
          await editor.raiseWindow();
        }
        await Future<void>.delayed(const Duration(milliseconds: 32));
      }
    } catch (_) {
      if (current()) _app.postNotice(l10n.audioPluginWindowFailed, error: true);
    } finally {
      try {
        await editor?.poll(close: true);
        if (current() && (editor?.apply(frame: _frame(comp) ?? frame) ?? false)) {
          if (_frame(comp) != null) comp.audioPrepare();
          _app.notifyDocumentChanged();
        }
      } catch (_) {}
      _windows.remove(key);
    }
  }

  void dispose() {
    _disposed = true;
  }
}

class _EditorWindow {
  bool raise = false;
}
