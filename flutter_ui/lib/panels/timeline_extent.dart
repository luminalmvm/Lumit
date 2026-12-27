import 'dart:math';

import 'package:flutter/widgets.dart';

import '../widgets/smooth_zoom.dart';

class TimelineExtent {
  TimelineExtent(this.scroll, this.zoom, this.refresh) {
    scroll.addListener(_check);
    zoom.addListener(_check);
  }

  final ScrollController scroll;
  final SmoothZoom zoom;
  final VoidCallback refresh;
  Object? _owner;
  int _frames = 0;
  bool _queued = false;
  bool _extend = false;
  double fitSpan = 1;
  double _inset = 0;
  double get fitZoom => _frames / fitSpan + _inset;

  bool get _nearEnd {
    if (_frames == 0 ||
        _frames >= 0x40000000 ||
        zoom.moving ||
        scroll.positions.length != 1) {
      return false;
    }
    final pos = scroll.position;
    return pos.hasContentDimensions &&
        pos.viewportDimension > 0 &&
        pos.extentAfter < pos.viewportDimension * 0.3;
  }

  void _check() {
    if (_queued) return;
    _queued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _queued = false;
      if (_nearEnd) {
        _extend = true;
        refresh();
      }
    });
  }

  int layout(Object owner, int duration, double fps, double viewport,
      double pad, int playhead,
      {int saved = 0}) {
    final initial =
        duration <= 1 ? max(20, (fps * 10).round()) : max(20, duration);
    fitSpan = initial * 1.06;
    _inset = (2 * pad / viewport).clamp(0.0, 0.95);
    if (_owner != owner) {
      _owner = owner;
      _frames = initial;
      _extend = false;
      zoom.resetScale();
      _grow(saved >= initial ? saved : initial * 2);
    }
    final required = max(duration, playhead + 1);
    if (required > _frames || (_extend && _nearEnd)) {
      _grow(max(required + initial, _frames * 2));
    }
    _extend = false;
    return _frames;
  }

  void seek(int frame, ValueChanged<int> scrub) {
    scrub(frame);
    final owner = _owner;
    if (frame >= _frames) refresh();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_owner != owner || scroll.positions.length != 1) return;
      final pos = scroll.position;
      if (!pos.hasContentDimensions || _frames == 0) return;
      final width = pos.viewportDimension;
      final x = (pos.maxScrollExtent + width * (1 - _inset)) * frame / _frames +
          width * _inset / 2;
      if (x < pos.pixels || x > pos.pixels + width) {
        scroll.jumpTo((x - width / 2).clamp(0, pos.maxScrollExtent));
      }
    });
  }

  void _grow(int next) {
    zoom.rescale(next / _frames, _inset);
    _frames = next;
  }
}
