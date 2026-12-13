import 'dart:math' as math;
import 'package:flutter/material.dart';
import 'package:provider/provider.dart';
import '../l10n/strings.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/keymap.dart';
import '../state/app_state.dart';
import '../state/ui_state.dart';
import '../widgets/controls.dart';
import 'effect_param_row_frb.dart' show instanceParameters;
import 'graph_editor_frb.dart';
import 'graph_lens_guides.dart';
import 'graph_maths.dart' show easyEase;
import 'key_block.dart';
import 'layer_fold_frb.dart';
import 'timeline_extras_frb.dart' show TimelineAxis, showMenuAt;
import 'timeline_key_lane_frb.dart';
import 'timeline_snap.dart';

class CutAnimation extends StatefulWidget {
  final LumitUiState ui;
  final CompositionReference comp;
  final BridgeLayerEntry entry;
  final BridgeClip? placement;
  final bool magnet;
  final List<SnapTarget> targets;
  const CutAnimation(
      {super.key,
      required this.ui,
      required this.comp,
      required this.entry,
      required this.placement,
      required this.magnet,
      required this.targets});
  @override
  State<CutAnimation> createState() => CutAnimationState();
}

class _RangeAxis extends TimelineAxis {
  final double first;
  final int visibleFrames;
  const _RangeAxis(this.first, this.visibleFrames,
      {required super.frames, required super.width});
  @override
  double get perFrame => span / visibleFrames;
  @override
  double xOf(num frame) => super.xOf(frame - first);
  @override
  double frameAtExact(double x) => first + super.frameAtExact(x);
}

class CutAnimationState extends State<CutAnimation> {
  final _focus = FocusNode();
  final _stretch = ValueNotifier<KeyStretch?>(null);
  final _keys = <String>{};
  List<GraphChannel> _choices = [];
  String? _id;
  GraphLens _lens = GraphLens.value;
  bool _autoFit = true;
  bool _breakHandles = false;
  double? _first;
  int? _frames;
  bool get ownsKeys => _focus.hasFocus;
  void leave() => _focus.unfocus();
  void reveal(String path) {
    final channel = _choices.where((c) => c.path == path).firstOrNull;
    if (channel != null) {
      setState(() {
        _id = channel.id;
        _keys.clear();
      });
    }
  }

  GraphChannel? get _channel =>
      _choices.where((c) => c.id == _id).firstOrNull ?? _choices.firstOrNull;

  @override
  void initState() {
    super.initState();
    _read();
    if (_channel?.retime == true &&
        widget.ui.workspace.interface.retimeOpensToSpeed) {
      _lens = GraphLens.speed;
    }
  }

  @override
  void didUpdateWidget(CutAnimation oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.comp != widget.comp ||
        oldWidget.entry.layer != widget.entry.layer ||
        oldWidget.placement?.id != widget.placement?.id) {
      _keys.clear();
      _id = null;
      _first = null;
      _frames = null;
    }
    if (!identical(oldWidget.entry, widget.entry) ||
        !identical(oldWidget.placement, widget.placement)) {
      _read();
    }
  }

  void _read() {
    final entry = widget.entry, clip = widget.placement;
    final owner = entry.layer.internallayerId.toString();
    final paths = <String>{};
    if (clip != null) {
      paths.add(retimePath(owner));
      for (final fx in clip.effects) {
        for (final param in instanceParameters(fx)) {
          paths.add('${effectPath(owner, fx.id.toString())}/${param.id}');
        }
      }
    } else {
      for (final row in layerFoldRows(
          entry: entry,
          open: everyFoldPath,
          hasAudio: true,
          volumeDb: entry.info.volumeDb)) {
        paths.add(foldRowPath(owner, row));
      }
    }
    final seen = <String>{};
    _choices = graphChannels(
            layers: [entry], selected: paths.toList(), placement: clip)
        .where((c) => !c.isSeed && !c.isWords && seen.add(c.id))
        .toList();
  }

  bool copy() {
    final c = _channel;
    return c != null &&
        copySelectedKeys(
            comp: widget.comp,
            channels: [c],
            selectedKeys: _keys,
            fps: widget.ui.model.fps);
  }

  void delete() {
    final c = _channel;
    if (c == null || widget.entry.info.switches.locked) return;
    if (deleteKeysFromChannels(channels: [c], selectedKeys: _keys)) {
      _keys.clear();
      widget.ui.model.refresh();
    }
  }

  Future<void> paste() async {
    final c = _channel;
    if (c == null || widget.entry.info.switches.locked) return;
    final ui = widget.ui;
    final (n, d) = ui.model.fpsExact;
    if (await pasteKeysAtPlayhead(
        channels: [c],
        playheadFrame: ui.playheadFrame.value,
        fps: ui.model.fps,
        fpsNum: n,
        fpsDen: d,
        project: context.read<LumitState>().project)) {
      ui.model.refresh();
    }
  }

  void _add(GraphChannel c) {
    final ui = widget.ui;
    final (n, d) = ui.model.fpsExact;
    final at = ui.playheadFrame.value.toDouble();
    if (c.isStatic) {
      commitChannelEdits({
        c: BridgeScalar.keyframed(
            withKeyAt([], at, c.staticValue, ui.model.fps, n, d))
      });
    } else if (!plantKeyOnChannels(
        channels: [c], frame: at, fps: ui.model.fps, fpsNum: n, fpsDen: d)) {
      return;
    }
    ui.model.refresh();
  }

  void _frameAll() => setState(() {
        _first = null;
        _frames = null;
        _autoFit = true;
      });

  void _frameKeys() {
    final c = _channel;
    if (c == null) return;
    final frames = [
      for (final (i, key) in c.keys.indexed)
        if (_keys.isEmpty || _keys.contains('${c.id}#$i'))
          key.time.num / key.time.den * widget.ui.model.fps
    ];
    if (frames.length < 2) {
      _frameAll();
      return;
    }
    final lo = frames.reduce(math.min), hi = frames.reduce(math.max);
    final pad = math.max(1.0, (hi - lo) * 0.06);
    setState(() {
      _first = lo - pad;
      _frames = math.max(1, (hi - lo + 2 * pad).ceil());
      _autoFit = true;
    });
  }

  bool handleAction(String? action) {
    if (action == 'graph.fit') {
      _frameKeys();
      return true;
    }
    if (action == 'graph.frame.all') {
      _frameAll();
      return true;
    }
    final c = _channel;
    if (c == null || widget.entry.info.switches.locked) return false;
    if (action == 'graph.ease' ||
        action == 'graph.ease.in' ||
        action == 'graph.ease.out') {
      applyInterpToSelection(
          channels: [c],
          selectedKeys: _keys,
          side: easyEase,
          inSide: action != 'graph.ease.out',
          outSide: action != 'graph.ease.in');
    } else if (action == 'graph.reverse') {
      final ui = widget.ui;
      final (n, d) = ui.model.fpsExact;
      reverseSelection(
          channels: [c],
          selectedKeys: _keys,
          fps: ui.model.fps,
          fpsNum: n,
          fpsDen: d);
    } else {
      return false;
    }
    widget.ui.model.refresh();
    return true;
  }

  @override
  void dispose() {
    _stretch.dispose();
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final c = _channel, ui = widget.ui, clip = widget.placement;
    if (c == null) return Center(child: Text(l10n.graphEditorEmpty));
    final fps = ui.model.fps;
    final (n, d) = ui.model.fpsExact;
    final start = clip?.startFrame ?? widget.entry.info.inFrame;
    final end = clip?.endFrame ?? widget.entry.info.outFrame;
    final total = math.max(1, ui.model.durationFrames);
    final locked = widget.entry.info.switches.locked;
    final theme = ThemeScope.of(context).theme;
    return Focus(
        focusNode: _focus,
        child: Listener(
            onPointerDown: (_) => _focus.requestFocus(),
            child: LayoutBuilder(builder: (context, size) {
              final frames = _frames ?? math.max(1, end - start);
              final first = _first ?? start.toDouble();
              final axis = _RangeAxis(first, frames,
                  frames: total, width: size.maxWidth);
              void zoom(double factor, double x) {
                final span = (frames * factor).round().clamp(1, total);
                final at = axis.frameAtExact(x);
                setState(() {
                  _first = (at - (at - first) * span / frames)
                      .clamp(0, math.max(0, total - span))
                      .toDouble();
                  _frames = span;
                });
              }

              void pan(double pixels) =>
                  setState(() => _first = (first + axis.framesOfPx(pixels))
                      .clamp(0, math.max(0, total - frames))
                      .toDouble());
              return Column(children: [
                SizedBox(
                    height: math.min(
                        size.maxHeight, theme.density.timelineChromeRow),
                    child: Row(children: [
                      Expanded(
                          child: BareDropdown<String>(
                              key: const ValueKey('cut-curve-property'),
                              value: c.id,
                              options: [for (final p in _choices) p.id],
                              label: (id) =>
                                  _choices.firstWhere((p) => p.id == id).label,
                              onChanged: (id) => setState(() {
                                    _id = id;
                                    _keys.clear();
                                  }))),
                      GraphLensSwitch(
                          lens: _lens,
                          compact: true,
                          onLens: (lens) => setState(() => _lens = lens)),
                      HouseButton(
                          small: true,
                          onPressed: locked || c.isPath ? null : () => _add(c),
                          child: Text(l10n.tipAddKeyframe)),
                    ])),
                if (size.maxHeight >= theme.density.timelineChromeRow + 35)
                  SizedBox(
                      height: 17,
                      child: IgnorePointer(
                          ignoring: locked,
                          child: KeyLane(
                              rowId: c.id,
                              keys: c.keys,
                              axis: axis,
                              fps: fps,
                              fpsNum: n,
                              fpsDen: d,
                              magnet: widget.magnet,
                              barShift: 0,
                              snapTargets: widget.targets,
                              selectedKeys: _keys,
                              stretch: _stretch,
                              onSelectKey: (i, add) => setState(() {
                                    final id = '${c.id}#$i';
                                    if (!add) _keys.clear();
                                    if (!add || !_keys.remove(id)) {
                                      _keys.add(id);
                                    }
                                  }),
                              onKeyMenu: (i, at) => _keyMenu(context, c, i, at),
                              onMoveKeys: (move) {
                                moveSelectedKeys(
                                    channels: [c],
                                    selectedKeys: move.keys,
                                    fps: fps,
                                    fpsNum: n,
                                    fpsDen: d,
                                    frameOf: (ch, f) => move.frameOf(f,
                                        whole: widget.magnet, row: ch.id));
                                ui.model.refresh();
                              },
                              onChanged: ui.model.refresh))),
                if (size.maxHeight > theme.density.timelineChromeRow + 20)
                  Expanded(
                      child: IgnorePointer(
                          ignoring: locked,
                          child: GraphEditorFrb(
                            comp: widget.comp,
                            channels: [c],
                            axis: axis,
                            frames: total,
                            fps: fps,
                            fpsNum: n,
                            fpsDen: d,
                            magnet: widget.magnet,
                            snapTargets: widget.targets,
                            lens: _lens,
                            autoFit: _autoFit,
                            vegas: ui.workspace.interface.retimeOpensToSpeed,
                            breakHandles: _breakHandles,
                            onAutoFitOff: () =>
                                setState(() => _autoFit = false),
                            onToggleAutoFit: () =>
                                setState(() => _autoFit = !_autoFit),
                            onToggleBreakHandles: () =>
                                setState(() => _breakHandles = !_breakHandles),
                            onCopyKeys: _keys.isEmpty ? null : copy,
                            onPasteKeys: paste,
                            playhead: ui.playheadFrame,
                            selectedKeys: _keys,
                            onSelectionChanged: () => setState(() {}),
                            onChanged: ui.model.refresh,
                            onWheelTime: (event, x) {
                              if (ui.keymap
                                  .wheelHeld(BridgeWheelAction.zoomTime)) {
                                zoom(
                                    math.exp(
                                        event.scrollDelta.dy.clamp(-240, 240) /
                                            550),
                                    x);
                              } else {
                                pan(event.scrollDelta.dy);
                              }
                            },
                            onPanTime: pan,
                            onZoomTime: (by, x) =>
                                zoom(1 / by, x ?? size.maxWidth / 2),
                            onLens: (v) => setState(() => _lens = v),
                            onFrame: _frameKeys,
                            onFrameAll: _frameAll,
                          ))),
              ]);
            })));
  }

  void _keyMenu(BuildContext context, GraphChannel c, int i, Offset at) {
    setState(() {
      _keys.clear();
      _keys.add('${c.id}#$i');
    });
    showMenuAt<void>(
        context: context,
        position: at,
        rows: (close) => [
              MenuRow(
                  onPressed: () {
                    close(null);
                    delete();
                  },
                  child: Text(l10n.deleteKeys)),
            ]);
  }
}
