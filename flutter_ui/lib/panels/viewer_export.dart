import 'dart:async';
import 'dart:ui' as ui;
import 'package:flutter/widgets.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/export/preview.dart';
import '../src/rust/api/state.dart';
import '../state/ui_state.dart';
import '../widgets/panel_visibility.dart';
import '../widgets/controls.dart';
import 'viewer_compare.dart';

class ExportViewer extends StatefulWidget {
  final LumitUiState ui;
  final CompositionReference comp;
  final Rect fitted;
  final Widget child;
  const ExportViewer(
      {super.key,
      required this.ui,
      required this.comp,
      required this.fitted,
      required this.child});
  @override
  State<ExportViewer> createState() => _ExportViewerState();
}

class _ExportViewerState extends State<ExportViewer> {
  final _ahead = <int, ui.Image>{};
  int get _aheadBytes => _ahead.values
      .fold<int>(0, (sum, frame) => sum + frame.width * frame.height * 4);
  int _next = 0;
  int _last = -1;
  bool _playing = false;
  int _lead = 0;

  void _clearAhead() {
    for (final image in _ahead.values) {
      image.dispose();
    }
    _ahead.clear();
  }

  void _position() {
    final at = widget.ui.playheadFrame.value;
    final playing = widget.ui.playing.value;
    final moved = at != _last;
    final jump = at < _last || at > _last + 32;
    final stopped = _playing && !playing;
    _last = at;
    _playing = playing;
    if (_running) return;
    if (stopped || jump || (!playing && !_ahead.containsKey(at))) {
      _refresh();
      return;
    }
    _timer?.cancel();
    for (final old in _ahead.keys.where((key) => key < at).toList()) {
      _ahead.remove(old)?.dispose();
    }
    final ready = _ahead.remove(at);
    if (ready != null || (moved && _image != null)) _replace(ready);
    if (!playing) {
      _refresh(keep: true);
    } else if (!_encoding &&
        at + 12 >= _next &&
        _aheadBytes < 64 * 1024 * 1024) {
      _compare(playback: true);
    }
  }

  Timer? _timer;
  Timer? _poll;
  double _split = .5;
  int _revision = 0;
  bool _encoding = false, _running = false;
  bool _hidden = false;
  ui.Image? _image;

  @override
  void initState() {
    super.initState();
    widget.ui.exportSource.addListener(_refresh);
    widget.ui.playing.addListener(_position);
    widget.ui.playheadFrame.addListener(_position);
    _last = widget.ui.playheadFrame.value;
    _playing = widget.ui.playing.value;
    _poll = Timer(Duration.zero, _monitor);
    _refresh();
  }

  @override
  void didUpdateWidget(ExportViewer old) {
    super.didUpdateWidget(old);
    if (old.comp != widget.comp) _refresh();
  }

  @override
  void dispose() {
    widget.ui.exportSource.removeListener(_refresh);
    widget.ui.playing.removeListener(_position);
    widget.ui.playheadFrame.removeListener(_position);
    _clearAhead();
    _timer?.cancel();
    _poll?.cancel();
    if (_encoding) cancelEncodedPreview();
    _image?.dispose();
    super.dispose();
  }

  void _replace(ui.Image? image) {
    _image?.dispose();
    setState(() => _image = image);
  }

  void _refresh({bool keep = false}) {
    _clearAhead();
    _next = widget.ui.playheadFrame.value;
    _lead = 0;
    _revision++;
    _timer?.cancel();
    if (_encoding) cancelEncodedPreview();
    if (_running) return;
    if (!keep && _image != null) _replace(null);
    if (!widget.ui.playing.value) {
      _timer = Timer(const Duration(milliseconds: 110), _compare);
    }
  }

  Future<ui.Image> _decode(BridgeRenderedFrame frame) {
    final image = Completer<ui.Image>();
    ui.decodeImageFromPixels(frame.rgba, frame.width, frame.height,
        ui.PixelFormat.rgba8888, image.complete);
    return image.future;
  }

  Future<void> _compare({bool playback = false}) async {
    if (!panelOnStage(context)) {
      _hidden = true;
      return;
    }
    final source = widget.ui.exportSource.value;
    if (source == null || source.comp != widget.comp || _running || _encoding) {
      return;
    }
    final head = widget.ui.playheadFrame.value;
    final at = playback ? (_next > head ? _next : head + _lead) : head;
    final spec = source.sample(at, playback);
    if (spec == null) return;
    final generation = _revision;
    _encoding = true;
    if (playback) _next = spec.rangeEndFrame;
    try {
      final result =
          await source.comp.encodedPreview(spec: spec, playback: playback);
      if (!mounted || generation != _revision || result.isEmpty) return;
      if (playback) _next = result.last.frame.toInt() + 1;
      for (final frame in result) {
        final index = frame.frame.toInt();
        if (index < widget.ui.playheadFrame.value) continue;
        final image = await _decode(frame);
        if (!mounted || generation != _revision) {
          image.dispose();
          return;
        }
        final now = widget.ui.playheadFrame.value;
        if (index == now) {
          _replace(image);
        } else if (index > now && playback && _ahead.length < 32) {
          _ahead.remove(index)?.dispose();
          _ahead[index] = image;
        } else {
          image.dispose();
        }
      }
      if (!playback && !widget.ui.playing.value) {
        _next = head + 1;
        _timer = Timer(
            const Duration(milliseconds: 450), () => _compare(playback: true));
      } else if (playback) {
        _lead = (widget.ui.playheadFrame.value - head).clamp(0, 24);
      }
    } catch (e) {
      debugPrint('Export preview: $e');
    } finally {
      _encoding = false;
      if (mounted &&
          generation != _revision &&
          !_running &&
          !widget.ui.playing.value &&
          !(_timer?.isActive ?? false)) {
        _refresh();
      }
    }
  }

  Future<void> _monitor() async {
    var delay = const Duration(milliseconds: 100);
    try {
      if (!panelOnStage(context)) {
        _hidden = true;
        return;
      }
      if (_hidden) {
        _hidden = false;
        _refresh();
      }
      final state = await exportMonitor();
      if (!mounted || !panelOnStage(context)) return;
      final active = state.comp != null;
      if (active != _running) {
        _running = active;
        _replace(null);
        _refresh();
        if (!active) widget.ui.requestFrame();
      }
      if (state.image case final frame?) {
        final image = await _decode(frame);
        if (!mounted || !panelOnStage(context)) {
          image.dispose();
          return;
        }
        if (state.comp == widget.comp.internalid) {
          widget.ui.followExportFrame(widget.comp, frame.frame.toInt());
        }
        _replace(image);
      }
      if (active) delay = Duration.zero;
    } catch (e) {
      debugPrint('Export monitor: $e');
    } finally {
      if (mounted) _poll = Timer(delay, _monitor);
    }
  }

  @override
  Widget build(BuildContext context) {
    final rect = widget.fitted;
    final t = ThemeScope.of(context).theme;
    final x = _split * rect.width;
    return Stack(fit: StackFit.expand, children: [
      widget.child,
      if (_image != null && !rect.isEmpty)
        Positioned.fromRect(
            rect: rect,
            child: Stack(fit: StackFit.expand, children: [
              IgnorePointer(
                  child: ClipRect(
                      clipper: ViewerWipeClip(_running ? 0 : x),
                      child: ColoredBox(
                          color: t.room,
                          child:
                              RawImage(image: _image, fit: BoxFit.contain)))),
              if (!_running)
                Positioned(
                    left: x - ViewerCompare.grab / 2,
                    top: 0,
                    bottom: 0,
                    width: ViewerCompare.grab,
                    child: viewerCompareSeam(context, t, rect.width, x,
                        (v) => setState(() => _split = v),
                        menu: false)),
            ])),
    ]);
  }
}
