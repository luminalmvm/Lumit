import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;
import 'package:flutter/widgets.dart';
import '../src/rust/api/assets.dart' show BridgeTextAlign;
import '../src/rust/api/assets/style.dart' show BridgeVerticalAlign;
import '../src/rust/api/audio.dart' show audioStop;
import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/effect/samples.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/presets/preview.dart';
import '../main.dart' show LumitState, LumitUiState;
import '../state/effect_target.dart';
import '../state/layer_bounds.dart' show measuredText;
import '../state/text_documents.dart';
import 'caption_styles.dart' show CaptionStyle;
import 'preset_actions.dart';
import 'preset_library.dart';
import 'graph_panel.dart' show presetGraphLayout;

typedef PreviewGraph = ({List<Rect> boxes, List<(Offset, Offset)> wires});

extension PreviewType on LibraryPreset {
  bool get audio => kind == PresetKind.audio || data?['audio'] == true;
  bool get moving =>
      !audio &&
      (template != null ||
          file?.keyed == true ||
          const {
            PresetKind.text,
            PresetKind.animation,
            PresetKind.expressions,
            PresetKind.transitions,
            PresetKind.models
          }.contains(kind));
  int sampleFrame(double position) {
    final t = template;
    if (t != null) {
      final first = t.previewStart ?? 0;
      final end = t.previewEnd ?? (t.seconds * t.framesPerSecond).round();
      return first + (position * math.max(0, end - first - 1)).floor();
    }
    return kind == PresetKind.transitions
        ? 15 + (position * 29).round()
        : (position * 59).round();
  }

  int posterFrame(String text) {
    final t = template;
    if (t != null) {
      return t.posterFrame
          .clamp(0, math.max(0, (t.seconds * t.framesPerSecond).round() - 1));
    }
    if (!usesText) return sampleFrame(.5);
    if (captionWords == 1) {
      final words = text.isEmpty ? 2 : text.split(' ').length;
      return (60 / words).ceil() - 1;
    }
    final style = CaptionStyle.values.asNameMap()[data?['caption']];
    return sampleFrame(switch (style) {
      CaptionStyle.reveal => .28,
      CaptionStyle.pop => .58,
      CaptionStyle.karaoke => .5,
      CaptionStyle.wordBox => .44,
      _ => .75,
    });
  }

  PresetScene get scene => switch (kind) {
        _ when usesText => PresetScene.text,
        PresetKind.transitions => PresetScene.transition,
        PresetKind.nodes when composition => PresetScene.graph,
        _ => PresetScene.picture,
      };
}

class PresetSample {
  final LibraryPreset item;
  final int edge;
  final String text;
  PresetSample(this.item, this.edge, {this.text = ''});
  String? _key;
  PresetStage? _stage;
  CompositionReference? _scene;
  bool _closed = false;
  List<double>? curve;
  PreviewGraph? graph;

  Future<String> _identity() async {
    final path = item.path;
    final stat = path == null ? null : await File(path).stat();
    return jsonEncode([
      item.usesText ? 13 : 8,
      if (item.usesText && text.isNotEmpty) {'text': text},
      item.id,
      item.data,
      path,
      stat?.size,
      stat?.modified.microsecondsSinceEpoch
    ]);
  }

  Future<void> prepare() async {
    if (_scene != null || _closed) return;
    final stage = await presetStage();
    if (_closed) {
      stage.dispose();
      return;
    }
    _stage = stage;
    if (item.template case final t?) {
      _scene = await stage.handle().placeTemplate(path: t.path, folder: '');
      return;
    }
    final comp = await stage.scene(kind: item.scene);
    if (_closed) return;
    final layers = comp.getLayers();
    if (item.usesText && text.isNotEmpty) {
      layers.first.setCueText(cue: 0, text: text);
    }
    if (item.captionWords case final words?) {
      final count = layers.first.captions()!.cues.first.words.length;
      for (var at = (count - 1) ~/ words * words; at > 0; at -= words) {
        layers.first.splitCue(cue: 0, atWord: at);
      }
    }
    if (item.kind == PresetKind.expressions) {
      final code = item.data!['code'] as String;
      final language = BridgeExpressionLanguage.values
          .byName(item.data!['language'] as String);
      final samples = await sampleGraphCurve(
          scalar: BridgeScalar.expression(code, language),
          layer: layers.first,
          start: comp.timeOfFrame(frame: 0),
          end: comp.timeOfFrame(frame: 60),
          intervals: 80);
      if (samples.every((v) => v.isFinite) &&
          samples.any((v) => v != samples.first)) {
        curve = samples;
      }
      return;
    }
    if (item.kind == PresetKind.animation && !item.usesText) {
      layers.first.setTransforms(
          props: const [BridgeTransformProp.scaleX, BridgeTransformProp.scaleY],
          values: const [BridgeScalar.static_(54), BridgeScalar.static_(54)]);
    }
    final transition = item.kind == PresetKind.transitions;
    final applied = await _apply(stage, comp, item,
        [for (final layer in layers) (layer: layer, clip: transition ? layer.getClips().last.id : null)], transition ? 30 : 0, const []);
    if (_closed || !applied) return;
    if (item.usesText && item.textPlacement == null) {
      var sample = layers.first.getText();
      if (sample == null) return;
      final paragraph = sample.paragraph;
      if (paragraph.align != BridgeTextAlign.centre ||
          paragraph.vertical != BridgeVerticalAlign.bottom) {
        sample = sample.copyWith(
            paragraph: paragraph.copyWith(
                align: BridgeTextAlign.centre,
                vertical: BridgeVerticalAlign.bottom));
        layers.first.setText(document: sample);
      }
      final settings = comp.getSettings();
      final height = settings.height;
      final size = sample.size;
      final grouped = item.captionWords != null;
      final shown = grouped
          ? layers.first.captions()!.cues.map((cue) => cue.text).join('\n')
          : text;
      final single = item.captionWords == 1;
      var scale = single
          ? height * .5 / size
          : (height * .19 / size).clamp(.05, 3.1);
      var anchor = height * .925 - size * (single ? .76 : .65);
      if (shown.isNotEmpty) {
        final block = measuredText(sample, text: shown);
        final span = grouped
            ? 0.0
            : block.lines.last.baseline - block.lines.first.baseline;
        anchor -= span / 2;
        scale = math.min(scale, height * .76 / (span + size));
        for (final line in block.lines) {
          if (line.carets.isEmpty) continue;
          final width =
              line.carets.reduce(math.max) - line.carets.reduce(math.min);
          if (width > 0) scale = math.min(scale, settings.width * .84 / width);
        }
      }
      final zoom = scale * 100;
      layers.first.setTransforms(props: const [
        BridgeTransformProp.anchorY,
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY
      ], values: [
        BridgeScalar.static_(anchor),
        BridgeScalar.static_(zoom),
        BridgeScalar.static_(zoom)
      ]);
    }
    if (item.kind == PresetKind.nodes) {
      if (item.composition) {
        final g = comp.getNodeGraph();
        final positions = {
          for (final p in g.wiring.layout) p.node: Offset(p.x, p.y)
        };
        final boxes = {
          for (final (i, n) in g.nodes.indexed)
            if (n.id != g.wiring.output)
              n.id: (positions[n.id] ?? Offset(i * 210.0, 0)) &
                  const Size(158, 78)
        };
        graph = (
          boxes: boxes.values.toList(),
          wires: [
            for (final e in g.wiring.edges)
              if (boxes.containsKey(e.from) && boxes.containsKey(e.to))
                (boxes[e.from]!.centerRight, boxes[e.to]!.centerLeft)
          ]
        );
      } else {
        graph = presetGraphLayout(layers.first.getGraph());
      }
    }
    _scene = comp;
  }

  Future<ui.Image?> image(int frame) async {
    if (item.kind == PresetKind.expressions || item.kind == PresetKind.nodes) {
      await prepare();
      return null;
    }
    final key = _key ??= await _identity();
    if (_closed) return null;
    var picture =
        await presetImage(key: key, edge: edge, frame: frame, scene: _scene);
    if (picture == null && _scene == null && !_closed) {
      await prepare();
      if (_closed || _scene == null) return null;
      picture =
          await presetImage(key: key, edge: edge, frame: frame, scene: _scene);
    }
    if (_closed || picture == null) return null;
    final result = Completer<ui.Image>();
    ui.decodeImageFromPixels(picture.rgba, picture.width, picture.height,
        ui.PixelFormat.rgba8888, result.complete);
    return result.future;
  }

  void dispose() {
    _closed = true;
    _stage?.dispose();
    _stage = null;
  }
}

Future<bool> _apply(
    PresetStage stage,
    CompositionReference comp,
    LibraryPreset item,
    List<EffectTarget> targets,
    int frame,
    List<String> properties) async {
  final app = LumitState()..project = stage.handle();
  final view = LumitUiState.preset(app, comp, frame);
  try {
    view.selectedProperties.value = properties;
    final controls = Object();
    view.model.showControls(controls, {
      for (final t in targets)
        if (t.clip != null) t.clip!
    });
    for (final t in targets) {
      if (t.clip != null) presetArtwork(view, t);
    }
    return await applyLibraryPreset(app, view, item, previewTargets: targets);
  } finally {
    view.dispose();
    app.dispose();
  }
}

class PresetPreviews extends ChangeNotifier {
  final LumitUiState host;
  final Map<Object, Future<void> Function()> _queue = {};
  bool _busy = false, _closed = false, _shown = false;
  Object? _owner, _inspector;
  int _generation = 0;
  Timer? _timer;
  bool _audio = false;
  bool wet = false;
  bool owns(Object owner) => identical(owner, _owner);
  late final _changes = Listenable.merge([
    host.selectedLayers,
    host.timelineClipIds,
    host.selectedProperties,
    host.playheadFrame,
    host.viewerSuspended,
    host.playing,
    host.model
  ]);
  PresetPreviews(this.host) {
    host.playing.addListener(_pump);
    _changes.addListener(cancel);
  }

  void schedule(Object tile, Future<void> Function() task,
      {bool priority = false}) {
    if (_closed) return;
    if (priority) {
      _queue.remove(tile);
      final rest = Map.of(_queue);
      _queue
        ..clear()
        ..[tile] = task
        ..addAll(rest);
    } else {
      _queue[tile] = task;
    }
    _pump();
  }

  void inspect(Object tile) {
    _inspector = tile;
  }

  void _pump() {
    if (_busy || _closed || host.playing.value || _queue.isEmpty) return;
    if (_inspector != null && !_queue.containsKey(_inspector)) return;
    _busy = true;
    Future<void>.microtask(() async {
      if (_closed || host.playing.value || _queue.isEmpty) return;
      final task = _queue.remove(_inspector ?? _queue.keys.first);
      await task?.call();
    }).whenComplete(() {
      _busy = false;
      _pump();
    });
  }

  void forget(Object tile) {
    _queue.remove(tile);
    if (owns(tile)) cancel();
    if (identical(_inspector, tile)) {
      _inspector = null;
      _pump();
    }
  }

  void cancel() {
    if (_owner == null) return;
    _timer?.cancel();
    _generation++;
    _owner = null;
    if (_shown && !host.playing.value && !host.viewerSuspended.value) {
      host.requestFrame();
    }
    _shown = false;
    if (_audio) {
      host.stopAudioPreview = null;
      if (!host.playing.value) audioStop();
      _audio = false;
      if (!_closed) notifyListeners();
    }
  }

  void audition(Object owner, LibraryPreset item, {required bool processed}) {
    if (owns(owner) && wet == processed) {
      cancel();
      return;
    }
    cancel();
    if (host.playing.value || host.sourcePlaying.value) return;
    host.stopAudioPreview?.call();
    host.stopAudioPreview = cancel;
    _owner = owner;
    _audio = true;
    wet = processed;
    notifyListeners();
    _compare(owner, item, processed);
  }

  void hover(Object owner, LibraryPreset item) {
    if (_audio ||
        host.playing.value ||
        item.audio ||
        item.composition ||
        item.kind == PresetKind.models ||
        item.template != null) {
      return;
    }
    cancel();
    _owner = owner;
    _timer = Timer(
        const Duration(milliseconds: 260), () => _compare(owner, item, true));
  }

  Future<void> _compare(
      Object owner, LibraryPreset item, bool processed) async {
    final source = host.selectedComp;
    if (source == null || host.playing.value || !owns(owner)) {
      if (owns(owner)) cancel();
      return;
    }
    final token = _generation;
    final frame = host.playheadFrame.value;
    final revision = host.model.heldRevision;
    final paths = host.selectedProperties.value;
    final targets = selectedEffectTargets(host, host.selectedLayers.value)
        .where((t) => compatiblePreset(host, item, t))
        .toList();
    bool current() =>
        _generation == token &&
        owns(owner) &&
        !_closed &&
        host.selectedComp == source &&
        host.playheadFrame.value == frame &&
        host.model.heldRevision == revision &&
        !host.playing.value;
    PresetStage? stage;
    var started = false;
    try {
      if (targets.isEmpty && item.kind != PresetKind.expressions) return;
      var scene = source;
      if (processed) {
        stage = await presetStage(source: source);
        if (!current()) return;
        scene = await stage.scene(kind: item.scene);
        if (!current()) return;
        final mapped = <EffectTarget>[
          for (final t in targets)
            (
              layer: LayerReference(
                  internalprojectId: scene.internalproject,
                  internalcompId: scene.internalid,
                  internallayerId: t.layer.internallayerId),
              clip: t.clip
            )
        ];
        if (!await _apply(stage, scene, item, mapped, frame, paths) ||
            !current()) {
          return;
        }
      }
      if (item.audio) {
        scene.audioPlay(start: frame / host.model.fps);
        _timer = Timer(const Duration(seconds: 5), cancel);
      } else if (!host.viewerSuspended.value) {
        stage!.show_(frame: frame, scale: host.viewerScale);
        _shown = true;
      }
      started = true;
    } catch (_) {
      return;
    } finally {
      stage?.dispose();
      if (!started && _generation == token && owns(owner)) cancel();
    }
  }

  @override
  void dispose() {
    _closed = true;
    _changes.removeListener(cancel);
    host.playing.removeListener(_pump);
    _queue.clear();
    cancel();
    super.dispose();
  }
}
