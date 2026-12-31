import 'dart:async';
import 'dart:math';
import 'dart:ui' as ui;
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../src/rust/api/composition.dart';
import '../shell/export_dialog_frb.dart' show exportFormatName;
import '../shell/export_queue_frb.dart' show fileSize;
import '../src/rust/api/export/preview.dart';
import '../state/export_plan.dart';
import '../state/export_session.dart';
import '../state/ui_state.dart';
import '../widgets/panel_visibility.dart';
import '../widgets/controls.dart';
import 'viewer_compare.dart';
import 'viewer_view_cube.dart' show ViewLookTag;

typedef _Shot = (List<ui.Image> images, int until);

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
  final _ahead = <int, _Shot>{};
  int get _aheadBytes => _ahead.values
      .expand((shot) => shot.$1)
      .fold<int>(0, (sum, frame) => sum + frame.width * frame.height * 4);
  int _next = 0;
  int _last = -1;
  bool _playing = false;
  int _lead = 0;

  void _clearAhead() {
    _ahead.values.forEach(_drop);
    _ahead.clear();
  }

  static void _drop(_Shot shot) {
    for (final image in shot.$1) {
      image.dispose();
    }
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
    for (final past in _ahead.keys.where((key) => key <= at).toList()..sort()) {
      final shot = _ahead.remove(past)!;
      shot.$2 > at ? _replace(shot) : _drop(shot);
    }
    if (moved && _shot.$1.isNotEmpty && _shot.$2 <= at) _replace();
    if (!playing) {
      _refresh(keep: true);
    } else if (!_encoding &&
        at + 12 >= _next &&
        _aheadBytes < 64 * 1024 * 1024) {
      _compare(playback: true);
    }
  }

  Timer? _timer;
  double _split = .5;
  int _revision = 0;
  bool _encoding = false, _running = false;
  static const _Shot _none = ([], 0);
  _Shot _shot = _none;

  @override
  void initState() {
    super.initState();
    widget.ui.exportSource.addListener(_refresh);
    widget.ui.exportSession.look.addListener(_refresh);
    widget.ui.exportSession.beside.addListener(_refresh);
    widget.ui.playing.addListener(_position);
    widget.ui.playheadFrame.addListener(_position);
    _last = widget.ui.playheadFrame.value;
    _playing = widget.ui.playing.value;
    widget.ui.exportSession.addListener(_syncMonitor);
    _syncMonitor(reset: true);
  }

  @override
  void didUpdateWidget(ExportViewer old) {
    super.didUpdateWidget(old);
    if (old.comp != widget.comp) _syncMonitor(reset: true);
  }

  @override
  void dispose() {
    widget.ui.exportSource.removeListener(_refresh);
    widget.ui.exportSession.look.removeListener(_refresh);
    widget.ui.exportSession.beside.removeListener(_refresh);
    widget.ui.playing.removeListener(_position);
    widget.ui.playheadFrame.removeListener(_position);
    _clearAhead();
    _timer?.cancel();
    widget.ui.exportSession.removeListener(_syncMonitor);
    if (_encoding) cancelEncodedPreview();
    _drop(_shot);
    super.dispose();
  }

  void _replace([_Shot shot = _none]) {
    _drop(_shot);
    setState(() => _shot = shot);
  }

  void _refresh({bool keep = false}) {
    _clearAhead();
    _next = widget.ui.playheadFrame.value;
    _lead = 0;
    _revision++;
    _timer?.cancel();
    if (_encoding) cancelEncodedPreview();
    if (_running) return;
    if (!keep && _shot.$1.isNotEmpty) _replace();
    if (!widget.ui.playing.value) {
      _timer = Timer(const Duration(milliseconds: 110), _compare);
    }
  }

  Future<void> _compare({bool playback = false}) async {
    if (!panelOnStage(context)) {
      _timer?.cancel();
      _timer = Timer(const Duration(milliseconds: 250), _compare);
      return;
    }
    final session = widget.ui.exportSession;
    final source = session.shown;
    if (source == null || source.comp != widget.comp || _running || _encoding) {
      return;
    }
    final head = widget.ui.playheadFrame.value;
    final at = playback ? (_next > head ? _next : head + _lead) : head;
    final spec = source.sample(at, playback);
    if (spec == null) return;
    final other = session.shownBeside?.sample(at, playback);
    final generation = _revision;
    _encoding = true;
    if (playback) _next = spec.rangeEndFrame;
    try {
      final first = source.comp.encodedPreview(spec: spec, playback: playback);
      final pair = <BridgeSampleFrame>[];
      if (other != null) {
        await for (final sample in first) {
          if (!mounted || generation != _revision) return;
          pair.add(sample);
        }
        if (pair.isEmpty) return;
      }
      final frames = other == null
          ? first
          : source.comp.encodedPreview(spec: other, playback: playback);
      var received = false;
      await for (final sample in frames) {
        if (!mounted || generation != _revision) return;
        final start = (other ?? spec).rangeStartFrame + sample.offset;
        final end = start + sample.duration;
        if (other == null) {
          await _show(start, end, [sample], generation, playback);
          received = true;
        } else {
          for (final right in pair) {
            final at = spec.rangeStartFrame + right.offset;
            if (at >= end) break;
            final until = min(end, at + right.duration);
            if (until <= start) continue;
            await _show(max(start, at), until, [right, sample], generation, playback);
            if (!mounted || generation != _revision) return;
            received = true;
          }
        }
      }
      if (!received || !mounted || generation != _revision) return;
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

  Future<void> _show(int index, int until, List<BridgeSampleFrame> samples,
      int generation, bool playback) async {
    if (playback) _next = until;
    if (until <= widget.ui.playheadFrame.value) return;
    final images = <ui.Image>[];
    final shot = (images, until);
    try {
      for (final frame in samples) {
        images.add(await decodeExportFrame(frame.rgba, frame.width, frame.height));
        if (!mounted || generation != _revision) {
          _drop(shot);
          return;
        }
      }
    } catch (_) {
      _drop(shot);
      rethrow;
    }
    final now = widget.ui.playheadFrame.value;
    if (index <= now && now < until) {
      _replace(shot);
    } else if (index > now && playback && _ahead.length < 32) {
      if (_ahead.remove(index) case final old?) _drop(old);
      _ahead[index] = shot;
    } else {
      _drop(shot);
    }
  }

  void _syncMonitor({bool reset = false}) {
    final session = widget.ui.exportSession;
    final active = session.following && session.running == widget.comp;
    if (reset || active != _running) {
      _running = active;
      _replace();
      _refresh();
    }
    if (active) {
      final image = session.image?.clone();
      _replace(([if (image != null) image], session.imageFrame + 1));
    }
  }

  @override
  Widget build(BuildContext context) {
    final rect = widget.fitted;
    final t = ThemeScope.of(context).theme;
    final x = _split * rect.width;
    return Stack(fit: StackFit.expand, children: [
      widget.child,
      if (_shot.$1.isNotEmpty && !rect.isEmpty)
        Positioned.fromRect(
            rect: rect,
            child: Stack(fit: StackFit.expand, children: [
              for (final (n, image) in _shot.$1.indexed)
                IgnorePointer(
                    child: ClipRect(
                        clipper:
                            ViewerWipeClip(_running ? 0 : x, swapped: n == 1),
                        child: ColoredBox(
                            color: t.room,
                            child:
                                RawImage(image: image, fit: BoxFit.contain)))),
              if (_shot.$1.length > 1)
                if (widget.ui.exportSession.pair case (final list, final file))
                  _names(list, file, rect.width, x),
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

  static const double _gap = 8;

  Widget _names(ExportList list, ExportFile file, double width, double x) =>
      ListenableBuilder(
        listenable: list,
        builder: (context, _) {
          final formats = [
            for (final f in [file, list.open]) exportFormatName(f.format)
          ];
          final alike = formats.first == formats.last;
          String name(ExportFile f, String format) => [
                alike ? list.stemOf(f) : format,
                if (f.bytes case final bytes?)
                  f.under ? l10n.exportUnder(fileSize(bytes)) : fileSize(bytes),
              ].join(' · ');
          return Stack(children: [
            Positioned(
              left: 0,
              right: width - x + _gap,
              bottom: _gap,
              child: Align(
                  alignment: Alignment.bottomRight,
                  child: ViewLookTag(look: name(file, formats.first))),
            ),
            Positioned(
              left: x + _gap,
              right: 0,
              bottom: _gap,
              child: Align(
                  alignment: Alignment.bottomLeft,
                  child: ViewLookTag(look: name(list.open, formats.last))),
            ),
          ]);
        },
      );
}
