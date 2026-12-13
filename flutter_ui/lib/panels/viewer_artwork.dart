import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../state/animated_mask_paths.dart';
import 'artwork_edit_target.dart';
import 'artwork_target.dart';
import 'clip_curve_clock.dart' show addCurveTime;
import 'graph_maths.dart' show evaluateScalar, rationalSeconds;
import 'viewer_gizmo.dart' show LayerBox;
import 'viewer_layer_map.dart';

typedef ViewerArtworkBox = ({ViewerArtwork scope, LayerBox box});

class ViewerArtwork {
  final ArtworkEditTarget editTarget;
  final BridgeEffectInstanceInfo? clipTransform;
  final ViewerLayerMap? Function() shownPlacement;
  final double fps;
  final BridgeCompSize sourceSize;
  final int Function() shownFrame;
  final AnimatedMaskPaths animatedMaskPaths;

  const ViewerArtwork({
    required this.editTarget,
    required this.clipTransform,
    required this.shownPlacement,
    required this.fps,
    required this.sourceSize,
    required this.shownFrame,
    required this.animatedMaskPaths,
  });

  CompositionReference get host => editTarget.host;
  CompositionReference get source => editTarget.source;
  ViewerClipTarget get target => editTarget.selection;
  BridgeClip get clip => editTarget.clip;
  LayerReference get layer => editTarget.layer;
  BridgeLayerInfo get info => editTarget.info;
  bool get shared => editTarget.shared;
  BridgeRational get programmeStart => editTarget.programmeStart;

  bool get isText => info.kind == BridgeLayerKind.text;
  bool get isShape => info.kind == BridgeLayerKind.shape;

  int sourceFrame(int frame) => editTarget.sourceFrame(frame);

  LayerBox? placeBox(LayerBox? row, LayerBox? content, int frame) {
    if (row == null ||
        content == null ||
        row.map.projected ||
        content.map.projected ||
        row.id != target.layer.internallayerId ||
        frame < clip.startFrame ||
        frame >= clip.endFrame) {
      return null;
    }
    final clipMap = shownPlacement();
    if (clipTransform != null && clipMap == null) return null;
    final map = content.map;
    Offset toComp(double x, double y) {
      final parent = map.parent;
      final local = parent == null
          ? Offset(x, y)
          : Offset(parent.a * x + parent.c * y + parent.e,
              parent.b * x + parent.d * y + parent.f);
      if (clip.sourceIsAdjustment) {
        final trackParent = row.map.parent;
        if (trackParent == null) return local;
        return Offset(
          trackParent.a * local.dx + trackParent.c * local.dy + trackParent.e,
          trackParent.b * local.dx + trackParent.d * local.dy + trackParent.f,
        );
      }
      final p = clipMap?.toScreen(local.dx, local.dy) ?? local;
      return (row.map.toScreen(p.dx, p.dy) - row.map.origin) /
          row.map.viewScale;
    }

    final o = toComp(0, 0);
    final x = toComp(1, 0) - o;
    final y = toComp(0, 1) - o;
    return content.copyWith(
      placement: this,
      map: ViewerLayerMap(
        px: map.px, py: map.py, ax: map.ax, ay: map.ay, sx: map.sx, sy: map.sy,
        sin: map.sin, cos: map.cos,
        origin: row.map.origin, viewScale: row.map.viewScale,
        parent: (a: x.dx, b: x.dy, c: y.dx, d: y.dy, e: o.dx, f: o.dy),
      ),
    );
  }
}

ViewerLayerMap? clipPlacementMap(
    BridgeEffectInstanceInfo effect, double Function() time) {
  if (effect.name != 'transform') return null;
  final values = {
    for (final p in effect.values)
      if (p.value
          case BridgeEffectValue_Float(:final field0)
              when field0 is! BridgeScalar_Expression)
        p.id: field0 is BridgeScalar_Static
            ? field0.field0
            : evaluateScalar(field0, time()),
  };
  if (effect.values.any(
      (p) => (p.id == 'skew' || p.id == 'mix') && !values.containsKey(p.id))) {
    return null;
  }
  const names = [
    'anchor_x',
    'anchor_y',
    'position_x',
    'position_y',
    'scale_x',
    'scale_y',
    'rotation'
  ];
  if (!names.every(values.containsKey) ||
      (values['skew'] ?? 0) != 0 ||
      (values['mix'] ?? 100) != 100) {
    return null;
  }
  return ViewerLayerMap.of(
      positionX: values['position_x']!,
      positionY: values['position_y']!,
      anchorX: values['anchor_x']!,
      anchorY: values['anchor_y']!,
      scaleXPercent: values['scale_x']!,
      scaleYPercent: values['scale_y']!,
      rotationDegrees: values['rotation']!,
      origin: Offset.zero,
      viewScale: 1);
}

BridgeEffectInstanceInfo? _transformOf(BridgeLayerEntry entry, BridgeClip clip) {
  final id = clip.transformEffect;
  if (id == null || !entry.info.switches.fx || !clip.fx) return null;
  return clip.effects.where((fx) => fx.enabled && fx.id == id).firstOrNull;
}

ViewerLayerMap footagePlacementMap(
    ViewerLayerMap row, BridgeLayerEntry entry, BridgeClip clip, double seconds) {
  if (row.projected) return row;
  final effect = _transformOf(entry, clip);
  final transform = effect == null ? null : clipPlacementMap(effect, () => seconds);
  if (transform == null) return row;
  Offset mapped(double x, double y) {
    final p = transform.toScreen(x, y);
    return (row.toScreen(p.dx, p.dy) - row.origin) / row.viewScale;
  }
  final origin = mapped(0, 0);
  final x = mapped(1, 0) - origin;
  final y = mapped(0, 1) - origin;
  return ViewerLayerMap(
    px: 0, py: 0, ax: 0, ay: 0, sx: 1, sy: 1, sin: 0, cos: 1,
    origin: row.origin, viewScale: row.viewScale,
    parent: (a: x.dx, b: x.dy, c: y.dx, d: y.dy, e: origin.dx, f: origin.dy),
  );
}

class ViewerArtworkReader extends StatefulWidget {
  final CompositionReference comp;
  final LumitUiState ui;
  final BridgeCompSize size;
  final Widget Function(BuildContext, ViewerArtwork?) builder;

  const ViewerArtworkReader(
      {super.key,
      required this.comp,
      required this.ui,
      required this.size,
      required this.builder});

  @override
  State<ViewerArtworkReader> createState() => _ViewerArtworkReaderState();
}

class _ViewerArtworkReaderState extends State<ViewerArtworkReader> {
  ViewerArtwork? _held;
  bool _queued = false;
  int _shownFrame = 0;
  bool _onScreen = false;
  ViewerLayerMap? _shownPlacement;
  final _animatedMaskPaths = AnimatedMaskPaths();
  (ViewerClipTarget?, int?, CompositionReference)? _readKey;

  List<Listenable> _signals(LumitUiState ui) =>
      [ui.model, ui.workspace, ui.cutClip, ui.cutClips, ui.timelineClipIds,
        ui.playheadFrame];

  @override
  void initState() {
    super.initState();
    for (final signal in _signals(widget.ui)) {
      signal.addListener(_schedule);
    }
    _schedule();
  }

  @override
  void didUpdateWidget(ViewerArtworkReader oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.ui != widget.ui) {
      for (final signal in _signals(oldWidget.ui)) {
        signal.removeListener(_schedule);
      }
      for (final signal in _signals(widget.ui)) {
        signal.addListener(_schedule);
      }
      _readKey = null;
    }
    if (oldWidget.comp != widget.comp ||
        oldWidget.ui != widget.ui ||
        oldWidget.size != widget.size) {
      _held = null;
      _readKey = null;
      _schedule();
    }
  }

  @override
  void dispose() {
    for (final signal in _signals(widget.ui)) {
      signal.removeListener(_schedule);
    }
    super.dispose();
  }

  void _schedule() {
    if (_queued) return;
    _queued = true;
    WidgetsBinding.instance.scheduleFrameCallback((_) {
      _queued = false;
      if (!mounted) return;
      final ui = widget.ui;
      final target = selectedViewerClip(ui);
      final key = (target, ui.model.heldRevision, widget.comp);
      var next = _held;
      if (_readKey != key) {
        _readKey = key;
        try {
          next = target == null ? null : _read(target);
        } catch (_) {
          next = null;
        }
      }
      var shown = _shownFrame;
      var onScreen = false;
      ViewerLayerMap? placement;
      if (next != null) {
        try {
          final artwork = next;
          final frame = ui.playheadFrame.value;
          if (frame >= artwork.clip.startFrame && frame < artwork.clip.endFrame) {
            shown = artwork.sourceFrame(frame);
            onScreen = true;
            if (artwork.clipTransform case final transform?) {
              late final seconds = rationalSeconds(addCurveTime(
                  artwork.host.timeOfFrame(frame: frame), artwork.programmeStart,
                  subtract: true));
              placement = clipPlacementMap(transform, () => seconds);
            }
          }
        } catch (_) {}
      }
      if (_held != next || _shownFrame != shown || _shownPlacement != placement ||
          _onScreen != onScreen) {
        setState(() {
          _held = next;
          _shownFrame = shown;
          _shownPlacement = placement;
          _onScreen = onScreen;
        });
      }
    });
  }

  ViewerArtwork? _read(ViewerClipTarget target) {
    final placement = widget.ui.artworkTargets.read(widget.comp, widget.ui.model, target);
    if (placement == null || placement.owner.info.switches.locked) return null;
    final clip = placement.clip;
    final transform = _transformOf(placement.owner, clip);
    final info = placement.info;
    if (info.switches.threeD ||
        !info.switches.visible ||
        info.switches.locked) {
      return null;
    }
    final settings = placement.sourceSettings;
    return ViewerArtwork(
        editTarget: placement,
        fps: settings.fpsNum / settings.fpsDen,
        sourceSize: BridgeCompSize(width: settings.width, height: settings.height),
        shownFrame: () => _shownFrame,
        animatedMaskPaths: _animatedMaskPaths,
        clipTransform: transform,
        shownPlacement: () => _shownPlacement);
  }

  @override
  Widget build(BuildContext context) => widget.builder(
      context,
      _held?.target == selectedViewerClip(widget.ui)
          ? _held
          : null);
}
