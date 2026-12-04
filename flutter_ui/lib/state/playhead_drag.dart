import '../src/rust/api/audio.dart' show setPlayheadDragged;

bool _held = false;

void playheadDragged(bool on) {
  if (on == _held) return;
  _held = on;
  try {
    setPlayheadDragged(held: on);
  } catch (_) {}
}
