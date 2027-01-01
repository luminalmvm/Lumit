import 'package:flutter/widgets.dart';
import 'caption_layers.dart' show isCaptionLayer;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../state/animated_mask_paths.dart';
import 'artwork_edit_target.dart';
import 'artwork_target.dart';
import '../src/rust/api/layer/clip_transform.dart';
import '../state/comp_time.dart' show sampledScalar;
import 'viewer_gizmo.dart' show LayerBox;
import 'viewer_layer_map.dart';

typedef ViewerArtworkBox = ({ViewerArtwork scope, LayerBox box});

class ViewerArtwork {
  final ArtworkEditTarget editTarget;
  final ViewerLayerMap? Function() shownPlacement;
  final double fps;
  final BridgeCompSize sourceSize;
  final int Function() shownFrame;
  final AnimatedMaskPaths animatedMaskPaths;

  const ViewerArtwork({
    required this.editTarget,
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
    if (clip.placementTransform != null && clipMap == null) return null;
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

ViewerLayerMap clipPlacementMap(BridgePlacementTransform picture, BridgeTransform transform,
    BridgeRational time, {ViewerLayerMap? row}) {
  return placedTransformMap(transform, time, row: row, sizing: picture.factors);
}

ViewerLayerMap placedTransformMap(BridgeTransform transform, BridgeRational time,
    {ViewerLayerMap? row, (double, double) sizing = (1, 1)}) {
  double at(BridgeScalar value) => value is BridgeScalar_Static
      ? value.field0 : sampledScalar(value, time);
  ParentPlacement? parent;
  if (row != null) {
    Offset project(double x, double y) => (row.toScreen(x,y) - row.origin) / row.viewScale;
    final o = project(0,0);
    final x = project(1,0) - o;
    final y = project(0,1) - o;
    parent = (a: x.dx, b: x.dy, c: y.dx, d: y.dy, e: o.dx, f: o.dy);
  }
  return ViewerLayerMap.of(
      positionX: at(transform.positionX), positionY: at(transform.positionY),
      anchorX: at(transform.anchorX), anchorY: at(transform.anchorY),
      scaleXPercent: at(transform.scaleX) * sizing.$1,
      scaleYPercent: at(transform.scaleY) * sizing.$2,
      rotationDegrees: at(transform.rotation),
      origin: row?.origin ?? Offset.zero, viewScale: row?.viewScale ?? 1, parent: parent);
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

  ViewerClipTarget? _subject(LumitUiState ui) {
    final clip = selectedViewerClip(ui);
    if (clip != null) return clip;
    final id = ui.selectedLayerIds.singleOrNull;
    if (id == null || !isCaptionLayer(ui.model.byId(id))) return null;
    final captions = ui.captionTracks.track(id.toString());
    final row = ui.selectedLayer.value;
    if (row == null || row.internallayerId != id) return null;
    final at = captions?.at(ui.frameOn(row).toDouble());
    final active = at == null ? null : captions?.cues[at].clip;
    return active == null ? null : (layer: row, clip: active);
  }

  List<Listenable> _signals(LumitUiState ui) =>
      [ui.model, ui.workspace, ui.selectedLayers, ui.captionTracks, ui.cutClip, ui.cutClips, ui.timelineClipIds,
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
      final target = _subject(ui);
      final key = (target, ui.model.heldRevision, widget.comp);
      var next = _held;
      if (_readKey != key || (target != null &&
          !ui.artworkTargets.hasRead(widget.comp, ui.model, target))) {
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
          final own = ui.frameOn(artwork.target.layer, frame);
          if (own >= artwork.clip.startFrame && own < artwork.clip.endFrame) {
            shown = artwork.sourceFrame(frame);
            onScreen = true;
            if (artwork.clip.placementTransform case final picture?) {
              placement = clipPlacementMap(picture, picture.transform,
                  ui.timeOn(artwork.target.layer, artwork.host, frame));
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
        shownPlacement: () => _shownPlacement);
  }

  @override
  Widget build(BuildContext context) => widget.builder(
      context,
      _held?.target == _subject(widget.ui)
          ? _held
          : null);
}
