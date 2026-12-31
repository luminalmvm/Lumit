import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/export/strip.dart';
import '../state/export_session.dart';

typedef ExportStill = Future<ui.Image?> Function(
    CompositionReference comp, int frame, int edge, Future<void> unwanted);

int _tickets = 0;

Future<ui.Image?> _still(CompositionReference comp, int frame, int edge,
    Future<void> unwanted) async {
  final ticket = _tickets = (_tickets + 1) & 0xffffffff;
  var here = false;
  unawaited(unwanted.then((_) {
    if (!here) cancelExportStill(ticket: ticket);
  }));
  final frameRead = await comp
      .exportStill(frame: frame, maxEdge: edge, ticket: ticket)
      .whenComplete(() => here = true);
  return frameRead == null || frameRead.width == 0
      ? null
      : decodeExportFrame(frameRead.rgba, frameRead.width, frameRead.height);
}

List<int> coarseFirst(List<int> frames) => {
      for (final step in const [4, 2, 1])
        for (var i = step ~/ 2; i < frames.length; i += step) frames[i],
    }.toList();

class ExportStrip extends ChangeNotifier {
  ExportStrip({required this.resting, this.read = _still});

  final bool Function() resting;
  final ExportStill read;
  static const _keep = 4;
  final _kept = <CompositionReference, Map<int, ui.Image>>{};
  Map<int, ui.Image> _pictures = {};
  final _fresh = <int>{};
  List<int> _frames = const [];
  (CompositionReference, int?, int)? _of;
  Completer<void>? _asking;
  bool _busy = false;
  bool _gone = false;

  ui.Image? near(int frame, double within) {
    if (_pictures[frame] case final exact?) return exact;
    final at = _pictures.keys
        .where((f) => (f - frame).abs() <= within)
        .fold<int?>(null,
            (best, f) => best == null || (f - frame).abs() < (best - frame).abs() ? f : best);
    return _pictures[at];
  }

  void show(CompositionReference comp, int? revision, List<int> frames, int edge) {
    final of = (comp, revision, edge);
    if (of == _of && listEquals(frames, _frames)) return;
    if (_of?.$1 != comp) _turnTo(comp);
    if (_of != of) {
      _fresh.clear();
      _leave();
    }
    _of = of;
    _frames = frames;
    unawaited(fill());
  }

  void _leave() {
    _asking?.complete();
    _asking = null;
  }

  Future<void> fill() async {
    if (_busy || _gone) return;
    _busy = true;
    final missed = <int>{};
    try {
      while (!_gone && !resting()) {
        final of = _of;
        final next = coarseFirst(_frames)
            .where((f) => !_fresh.contains(f) && !missed.contains(f))
            .firstOrNull;
        if (of == null || next == null) break;
        ui.Image? image;
        try {
          final asking = _asking = Completer();
          image = await read(of.$1, next, of.$3, asking.future);
        } catch (_) {}
        if (_gone || of != _of) {
          image?.dispose();
          missed.clear();
          continue;
        }
        _asking = null;
        if (image == null) {
          missed.add(next);
          continue;
        }
        _fresh.add(next);
        _put(next, image);
      }
      if (!_gone && _frames.every(_fresh.contains)) {
        _drop((frame) => !_frames.contains(frame));
      }
    } finally {
      _busy = false;
    }
  }

  void offer(CompositionReference comp, int frame, ui.Image image) {
    final of = _of;
    if (of == null || of.$1 != comp || _frames.isEmpty) return;
    final gap = _frames.length < 2 ? 1 : _frames[1] - _frames[0];
    final tile = _frames
        .where((f) => (f - frame).abs() * 2 <= gap && !_fresh.contains(f))
        .firstOrNull;
    if (tile == null || _pictures.containsKey(tile)) return;
    final scale = of.$3 / (image.width > image.height ? image.width : image.height);
    final size = ui.Size(image.width * scale, image.height * scale);
    final recorder = ui.PictureRecorder();
    ui.Canvas(recorder).drawImageRect(
        image,
        ui.Offset.zero & ui.Size(image.width.toDouble(), image.height.toDouble()),
        ui.Offset.zero & size,
        ui.Paint()..filterQuality = ui.FilterQuality.medium);
    final picture = recorder.endRecording();
    _put(tile, picture.toImageSync(size.width.ceil(), size.height.ceil()));
    picture.dispose();
  }

  void _turnTo(CompositionReference comp) {
    _kept[comp] = _pictures = _kept.remove(comp) ?? {};
    while (_kept.length > _keep) {
      for (final image in _kept.remove(_kept.keys.first)!.values) {
        image.dispose();
      }
    }
  }

  void _put(int frame, ui.Image image) {
    _pictures.remove(frame)?.dispose();
    _pictures[frame] = image;
    notifyListeners();
  }

  void _drop(bool Function(int frame) which) {
    _fresh.removeWhere(which);
    for (final frame in _pictures.keys.where(which).toList()) {
      _pictures.remove(frame)?.dispose();
    }
  }

  @override
  void dispose() {
    _gone = true;
    _leave();
    for (final image in _kept.values.expand((of) => of.values)) {
      image.dispose();
    }
    _kept.clear();
    _pictures = {};
    super.dispose();
  }
}
