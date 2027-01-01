import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../src/rust/api/audio.dart' show audioEndScrub, setPlayheadDragged;
import '../src/rust/api/composition.dart';
import 'ui_state.dart';

final playheadHeld = ValueNotifier<bool>(false);

void playheadDragged(bool on) {
  if (on == playheadHeld.value) return;
  try {
    setPlayheadDragged(held: on);
  } catch (_) {}
  playheadHeld.value = on;
}

class PlayheadScrub {
  CompositionReference? _comp;
  int? _frame;
  bool _dragging = false;

  static void step(LumitUiState ui, CompositionReference? comp, int frame) {
    if (!ui.playing.value && ui.workspace.scrubOnDrag && frame >= 0) {
      comp?.audioScrub(frame: frame, dragging: false);
    }
  }

  void seek(LumitUiState ui, int frame, {bool press = false}) {
    ui.scrubTo(frame);
    audition(ui, ui.selectedComp, frame, press: press);
  }

  void audition(LumitUiState? ui, CompositionReference? comp, int frame,
      {required bool press}) {
    if (!press && !_dragging) {
      _dragging = true;
      playheadDragged(true);
    }
    final keys = HardwareKeyboard.instance;
    final enabled = keys.isControlPressed ||
        keys.isMetaPressed ||
        (ui?.workspace.scrubOnDrag ?? false);
    if (comp == null || !enabled || frame < 0) {
      _stopAudio();
      return;
    }
    if (!press && _comp == comp && _frame == frame) return;
    _comp = comp;
    _frame = press ? null : frame;
    comp.audioScrub(frame: frame, dragging: !press);
  }

  void _stopAudio() {
    if (_frame != null) audioEndScrub();
    _comp = null;
    _frame = null;
  }

  void end() {
    _stopAudio();
    if (_dragging) playheadDragged(false);
    _dragging = false;
  }
}
