// How often a live drag is allowed to ask the engine for a preview frame, and
// — the part that matters — what happens to the ticks in between.
//
// Ignoring anything that arrives too soon after the last one throws away the
// one tick that matters most: the last one before you let go. So the newest
// tick is held and sent when the interval is up. The engine coalesces its side
// too (`drain_to_newest` in the worker), so at most one superseded render is
// ever in flight.

import 'dart:async';

/// A coalescing rate limit for live preview renders: the first tick goes at
/// once, the newest of the ticks that follow goes when [interval] is up.
class PreviewThrottle {
  /// The shortest gap between two preview requests. 20 ms — about one render on
  /// a warm comp, and fast enough that the picture reads as following the
  /// pointer rather than catching up with it.
  static const Duration defaultInterval = Duration(milliseconds: 20);

  final Duration interval;

  /// Running between a send and the earliest the next one may go out. Null
  /// means the next tick can go immediately.
  Timer? _timer;

  void Function()? _pending;

  PreviewThrottle({this.interval = defaultInterval});

  bool get holding => _pending != null;

  /// Ask for a preview. [send] is called now, or at the end of the interval if
  /// it is still the newest by then — so build the request *inside* it, never
  /// before, or a held tick will send a stale one.
  void request(void Function() send) {
    if (_timer == null) {
      _send(send);
      return;
    }
    // Too soon: hold it, replacing any earlier held tick. A superseded position
    // is the only thing ever dropped, and its replacement is already here.
    _pending = send;
  }

  void _send(void Function() send) {
    send();
    _timer = Timer(interval, _fire);
  }

  void _fire() {
    _timer = null;
    final send = _pending;
    _pending = null;
    if (send != null) _send(send);
  }

  void flush() {
    final send = _pending;
    if (send == null) return;
    _pending = null;
    _timer?.cancel();
    _send(send);
  }

  void cancel() {
    _timer?.cancel();
    _timer = null;
    _pending = null;
  }
}
