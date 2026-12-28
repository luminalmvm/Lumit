import '../l10n/strings.dart';
import 'timeline_clip.dart';
import '../src/rust/api/layer.dart';
import '../state/clipboard.dart';
import '../state/dock.dart';
import '../widgets/controls.dart';
import 'cut_kinds.dart';
import 'dart:convert';
import 'dart:math' as math;
import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'preset_actions.dart';
import 'preset_library.dart';
import 'timeline_clip_window.dart';
import '../state/clip_key_times.dart';
import 'timeline_extras_frb.dart';

typedef _Span = ({BridgeClip clip, bool? edge, int start, int end});

class TransitionLane extends StatefulWidget {
  final LumitUiState ui;
  final LayerReference layer;
  final List<BridgeClip> clips;
  final TimelineAxis axis;
  final ScrollController? scroll;
  final (num, num) Function(BridgeClip) span;
  final Listenable? motion;
  final bool locked;
  const TransitionLane(
      {super.key,
      required this.ui,
      required this.layer,
      required this.clips,
      required this.axis,
      required this.scroll,
      required this.span,
      this.motion,
      required this.locked});
  @override
  State<TransitionLane> createState() => _Lane();
}

_Span? _target(
    List<BridgeClip> clips, int i, int frame, int frames, double fps) {
  final c = clips[i];
  final tail = frame - c.startFrame > c.endFrame - frame;
  final n = i + (tail ? 1 : -1);
  final other = n >= 0 && n < clips.length ? clips[n] : null;
  final a = tail ? c : other;
  final b = tail ? other : c;
  if (a != null &&
      b != null &&
      a.startFrame <= b.startFrame &&
      a.endFrame >= b.startFrame &&
      a.endFrame <= b.endFrame) {
    final cut = b.startFrame;
    if (a.endFrame > cut) {
      return (clip: b, edge: null, start: cut, end: a.endFrame);
    }
    return (
      clip: b,
      edge: null,
      start: math.max(a.startFrame, cut - (frames + 1) ~/ 2),
      end: math.min(b.endFrame, cut + frames ~/ 2)
    );
  }
  final current = ((tail ? c.fadeOut : c.fadeIn).seconds * fps).round();
  final size =
      math.min(c.endFrame - c.startFrame, current > 0 ? current : frames);
  return (
    clip: c,
    edge: tail,
    start: tail ? c.endFrame - size : c.startFrame,
    end: tail ? c.endFrame : c.startFrame + size
  );
}

bool copyTransition(LumitUiState ui) {
  final pick = ui.cutOverlap.value;
  if (pick == null) return false;
  final clip = ui.model.placement(pick.clip.toString())?.clip;
  if (clip == null) return false;
  readTransition(ui, clip, pick.edge).then((v) {
    if (v != null) {
      ui.copyTransitionToClipboard(jsonEncode({'kind': 'transition', ...v}));
    }
  }).catchError((_) {});
  return true;
}

bool removeTransition(LumitUiState ui) {
  final pick = ui.cutOverlap.value;
  if (pick == null) return false;
  if (ui.commitClipEdit(sizeClipTransition(
      clip: pick.clip, endEdge: pick.edge == true, frames: 0))) {
    ui.cutOverlap.value = null;
  }
  return true;
}

bool pasteTransition(LumitUiState ui) {
  if (ui.clipboard.kind != ClipboardKind.transition) return false;
  final pick = ui.cutOverlap.value;
  final dest = pick?.clip ?? ui.cutClip.value?.clip;
  if (dest == null) return false;
  final placement = ui.model.placement(dest.toString());
  if (placement == null || placement.entry.info.kind == BridgeLayerKind.audio) {
    return false;
  }
  final c = placement.clip;
  final frame = ui.frameOn(placement.entry.layer);
  final end = (pick == null
      ? frame - c.startFrame > c.endFrame - frame
      : pick.edge == true);
  final v = jsonDecode(ui.clipboard.text!) as Map<String, dynamic>;
  return ui.commitClipEdit(setClipTransition(
      clip: dest,
      endEdge: end,
      kind: v['match'] as String,
      settings: v['settings'] as String,
      frames: (v['frames'] as int).clamp(1, 100000)));
}

class _Lane extends State<TransitionLane> {
  LumitUiState get ui => widget.ui;
  _Span? preview;
  _Span? resizing;
  double dx = 0;
  bool left = false;
  TimelineClipWindow get window => TimelineClipWindow.of(widget.clips);

  _Span? at(DragTargetDetails<Object> d) {
    final drag = d.data;
    if (widget.locked ||
        drag is! PresetDrag ||
        drag.item.kind != PresetKind.transitions) {
      return null;
    }
    final box = context.findRenderObject();
    if (box is! RenderBox) return null;
    final frame = widget.axis.frameAt(box.globalToLocal(d.offset).dx);
    final list = window;
    final (first, last) = list.window(frame, frame);
    for (var i = first; i < last; i++) {
      final c = list.clips[i];
      if (c.startFrame <= frame && frame <= c.endFrame) {
        return _target(
            list.clips,
            i,
            frame,
            drag.item.data?['frames'] as int? ?? transitionFrames(ui),
            ui.model.fps);
      }
    }
    return null;
  }

  Iterable<_Span> visible() sync* {
    final axis = widget.axis;
    final sc = widget.scroll;
    final list = window;
    final pos = sc != null &&
            sc.hasClients &&
            sc.positions.length == 1 &&
            sc.position.hasContentDimensions
        ? sc.position
        : null;
    final wide = pos?.viewportDimension ?? axis.width;
    final from = pos?.pixels ?? 0;
    final l = axis is ClockedAxis && axis.mirrored
        ? axis.width - from - wide
        : from;
    final (a, b) = list.window(axis.frameAt(l) - 1, axis.frameAt(l + wide) + 1);
    for (var i = a; i < b; i++) {
      final c = list.clips[i];
      if (c.transition == null &&
          c.transitionIn == null &&
          c.transitionOut == null) {
        continue;
      }
      final (a, b) = widget.span(c);
      final start = a.round(), end = b.round();
      if (end <= start) continue;
      if (c.transition != null &&
          i > 0 &&
          widget.span(list.clips[i - 1]).$2.round() > start) {
        yield (
          clip: c,
          edge: null,
          start: start,
          end: math.min(end, widget.span(list.clips[i - 1]).$2.round())
        );
      }
      for (final tail in const [false, true]) {
        if (transitionName(c, tail) == null) continue;
        final length = math.min(end - start,
            ((tail ? c.fadeOut : c.fadeIn).seconds * ui.model.fps).round());
        if (length > 0) {
          yield (
            clip: c,
            edge: tail,
            start: tail ? end - length : start,
            end: tail ? end : start + length
          );
        }
      }
    }
  }

  void select(_Span s, {bool open = true}) {
    ui.selectTimelineClip(widget.layer, s.clip.id);
    ui.cutOverlap.value = (layer: widget.layer, clip: s.clip.id, edge: s.edge);
    if (open) {
      setPanelVisible(ui.split, Panel.effectControls, true);
      ui.frontPanel(Panel.effectControls);
    }
  }

  void menu(_Span s, Offset position) {
    select(s, open: false);
    showMenuAt<void>(
        context: context,
        position: position,
        width: 200,
        rows: (close) {
          Widget row(String name, VoidCallback action) => MenuRow(
              onPressed: () {
                close(null);
                action();
              },
              child: MenuLabel(name));
          return [
            row(l10n.effectControls, () => select(s)),
            row(l10n.presetBrowserTransition,
                () => saveTransitionPreset(context, ui, s.clip, edge: s.edge)),
            const MenuDivider(),
            row(l10n.menuCopy, () => copyTransition(ui)),
            if (ui.clipboard.kind == ClipboardKind.transition)
              row(l10n.menuPaste, () => pasteTransition(ui)),
            row(l10n.cutRemoveTransition, () => removeTransition(ui)),
          ];
        });
  }

  _Span stretch(_Span s) {
    if (resizing != s || widget.axis.perFrame <= 0) return s;
    final edge = widget.axis.xOf(left ? s.start : s.end);
    final change = widget.axis.travel(edge, dx).round() * (left ? -1 : 1);
    final limit =
        s.edge == null ? s.start + s.end : s.clip.endFrame - s.clip.startFrame;
    final len = (s.end - s.start + change * (s.edge == null ? 2 : 1))
        .clamp(1, math.max(1, limit))
        .toInt();
    final start = s.edge == null
        ? (s.start + s.end - len) ~/ 2
        : s.edge!
            ? s.end - len
            : s.start;
    return (clip: s.clip, edge: s.edge, start: start, end: start + len);
  }

  Widget band(_Span original, double height, {bool drop = false}) {
    final s = stretch(original);
    final t = ThemeScope.of(context).theme;
    final axis = widget.axis;
    final width = math.max(1.0, axis.xOf(s.end) - axis.xOf(s.start));
    final selected = ui.cutOverlap.value;
    final hot = drop || selected?.clip == s.clip.id && selected?.edge == s.edge;
    final kind = transitionName(s.clip, s.edge);
    final active = hot || resizing == original;
    final ink = active ? t.m.drop : t.m.inkAt(.85);
    final overlap = s.edge == null;
    final keyed = s.clip.stripFrames(ui.model.fps).isNotEmpty;
    final top =
        overlap || drop ? 3.0 : math.min(height - 7, 2 + clipStripHeight);
    final bottom = keyed && !drop && height >= 40 ? 11.0 : 3.0;
    final showName = !drop && width >= 58 && height - top - bottom >= 22;
    final radius = math.min(t.m.rSm, width / 2);
    final label = transitionKinds.where((e) => e.matchName == kind).firstOrNull;
    final text = label == null ? l10n.cutTransitionMenu : kindLabel(label);
    return Positioned(
        key: ValueKey((s.clip.id, s.edge, drop)),
        left: axis.xOf(s.start),
        width: width,
        top: math.max(0, top),
        bottom: bottom,
        child: IgnorePointer(
            ignoring: drop || widget.locked,
            child: GestureDetector(
              supportedDevices: dragDevices,
              dragStartBehavior: DragStartBehavior.down,
              behavior: HitTestBehavior.opaque,
              onTap: () => select(original),
              onSecondaryTapUp: (d) => menu(s, d.globalPosition),
              onHorizontalDragStart: (d) {
                resizing = original;
                dx = 0;
                left = s.edge ?? (d.localPosition.dx < width / 2);
              },
              onHorizontalDragUpdate: (d) => setState(() => dx += d.delta.dx),
              onHorizontalDragCancel: () => setState(() => resizing = null),
              onHorizontalDragEnd: (_) {
                final result = stretch(original);
                setState(() => resizing = null);
                if (result != original) {
                  ui.commitClipEdit(sizeClipTransition(
                      clip: s.clip.id,
                      endEdge: s.edge == true,
                      frames: result.end - result.start));
                }
              },
              child: MouseRegion(
                  cursor: SystemMouseCursors.resizeLeftRight,
                  child: LumitTooltip(
                      message: text,
                      child: CustomPaint(
                          painter: _TransitionMark(
                              fill: drop
                                  ? t.m.drop.withValues(alpha: .17)
                                  : overlap
                                      ? t.m.over(t.m.raised, .16)
                                      : t.m.sunk.withValues(alpha: .42),
                              guide: ink,
                              edge: active ? ink : t.m.inkAt(.32),
                              end: s.edge,
                              label: showName,
                              radius: radius,
                              drop: drop),
                          child: !showName
                              ? null
                              : Align(
                                  alignment: Alignment.bottomCenter,
                                  child: Container(
                                      height: 14,
                                      width: width,
                                      padding: const EdgeInsets.symmetric(
                                          horizontal: 4),
                                      decoration: BoxDecoration(
                                          color: t.m.sunk,
                                          border: Border.all(
                                              color: active
                                                  ? ink
                                                  : t.m.inkAt(.38)),
                                          borderRadius:
                                              BorderRadius.circular(radius)),
                                      alignment: Alignment.center,
                                      child: Upright(child: Text(text,
                                          style: t.small
                                              .copyWith(height: 1, color: ink),
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis))))))),
            )));
  }

  @override
  Widget build(BuildContext context) => DragTarget<Object>(
        hitTestBehavior: HitTestBehavior.translucent,
        onWillAcceptWithDetails: (d) =>
            !widget.locked &&
            d.data is PresetDrag &&
            (d.data as PresetDrag).item.kind == PresetKind.transitions,
        onMove: (d) {
          final next = at(d);
          if (next != preview) setState(() => preview = next);
        },
        onLeave: (_) {
          if (preview != null) setState(() => preview = null);
        },
        onAcceptWithDetails: (d) async {
          final s = at(d);
          setState(() => preview = null);
          final data = d.data as PresetDrag;
          if (s == null) {
            data.app.postNotice(l10n.presetBrowserFailed);
            return;
          }
          final changed = await applyLibraryPreset(data.app, ui, data.item,
              target: (layer: widget.layer, clip: s.clip.id),
              atEnd: s.edge == true);
          if (changed && mounted) select(s, open: false);
        },
        builder: (_, __, ___) => ListenableBuilder(
            listenable:
                Listenable.merge([ui.cutOverlap, widget.scroll, widget.motion]),
            builder: (_, __) => LayoutBuilder(
                builder: (_, box) => Stack(children: [
                      for (final s in visible()) band(s, box.maxHeight),
                      if (preview case final s?)
                        band(s, box.maxHeight, drop: true)
                    ]))),
      );
}

class _TransitionMark extends CustomPainter {
  final Color fill, guide, edge;
  final bool? end;
  final double radius;
  final bool drop, label;
  const _TransitionMark(
      {required this.fill,
      required this.guide,
      required this.edge,
      required this.end,
      required this.label,
      required this.radius,
      required this.drop});

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    if (size.width < 3 || size.height < 3) {
      canvas.drawRect(Offset.zero & size, Paint()..color = guide);
      return;
    }
    final rect = (Offset.zero & size).deflate(.5);
    final shape = RRect.fromRectAndRadius(rect, Radius.circular(radius));
    canvas.drawRRect(shape, Paint()..color = fill);
    final pen = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1;
    if (!drop) {
      canvas.save();
      canvas.clipRRect(shape);
      final ramp = label
          ? Rect.fromLTRB(rect.left, rect.top, rect.right, size.height - 14)
          : rect;
      canvas.drawLine(end == true ? ramp.topLeft : ramp.bottomLeft,
          end == true ? ramp.bottomRight : ramp.topRight, pen..color = guide);
      canvas.restore();
    }
    canvas.drawRRect(shape, pen..color = edge);
  }

  @override
  bool shouldRepaint(_TransitionMark old) =>
      fill != old.fill ||
      guide != old.guide ||
      edge != old.edge ||
      end != old.end ||
      label != old.label ||
      radius != old.radius ||
      drop != old.drop;
}
