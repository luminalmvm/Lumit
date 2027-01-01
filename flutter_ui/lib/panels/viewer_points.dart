import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/tracking.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/theme_name_dialog.dart' show askThemeName;
import '../state/dock.dart' show Panel;
import '../state/dropper.dart';
import '../state/point_tracking.dart';
import '../state/tools.dart';
import '../state/track_grip.dart';
import '../state/track_surface.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/escape_ladder.dart';
import '../widgets/hit_where.dart';
import '../widgets/name_direction.dart';
import 'timeline_layer_menu_frb.dart' show showMenuEntriesAt;
import 'layer_link.dart' show PointSpot, pointSpots;
import 'track_point_menu.dart';
import 'viewer_gizmo.dart';
import 'viewer_layer_map.dart';
import 'viewer_magnifier.dart';
import 'viewer_menus.dart';
import 'viewer_point_bar.dart';
import 'viewer_tool_cursor.dart' show paintTwoPassStroke;

const double _half = 10 / 560;
const double _leastHalf = 5 / 560;
const double _mostHalf = 52 / 560;
const double _leastReach = 6 / 560;
const double _mostReach = 90 / 560;
const Size _fresh = Size(60 / 560, 48 / 560);
const double _leastSide = 3 / 560;

typedef _Hit = ({UuidValue id, int? corner, bool reach});

void _noPick(DropperSample _) {}

class ViewerPointsLayer extends StatefulWidget {
  final LumitState state;
  final LumitUiState uiState;
  final CompositionReference comp;
  final int viewId;
  final Rect fitted;
  final List<LayerBox> boxes;
  final bool showControls;
  final ViewerMenuHost menus;

  const ViewerPointsLayer({
    super.key,
    required this.state,
    required this.uiState,
    required this.comp,
    required this.viewId,
    required this.fitted,
    required this.boxes,
    required this.showControls,
    required this.menus,
  });

  @override
  State<ViewerPointsLayer> createState() => _ViewerPointsLayerState();
}

class _ViewerPointsLayerState extends State<ViewerPointsLayer>
    with ViewerMagnifier<ViewerPointsLayer> {
  static const _arm = DropperArm(
    id: 'track-point',
    reads: DropperReads.position,
    label: '',
    onPick: _noPick,
  );

  late final Listenable _changes;
  final _releases = <VoidCallback>[];

  _Hit? _held;
  LayerBox? _box;
  Offset _down = Offset.zero;
  Offset? _to;
  bool _went = false;
  bool _had = false;
  double? _stagedHalf;
  double? _stagedReach;
  List<Offset>? _quad;
  List<Offset>? _stagedQuad;
  Offset? _aim;
  Rect? _barBeside;
  bool _overBar = false;
  late ToolMode _tool;
  (UuidValue, Duration)? _clicked;

  LumitUiState get _ui => widget.uiState;
  PointTracking get _tracking => _ui.pointTracking;
  bool get _armed => _ui.tools.tool.group == ToolGroup.track;
  bool get _surfacing => _ui.tools.tool == ToolMode.trackSurface;
  bool get _placing => _box != null && _held == null;

  @override
  LumitUiState get magnifierUi => _ui;
  @override
  CompositionReference get magnifierComp => widget.comp;
  @override
  int get magnifierView => widget.viewId;
  @override
  Rect get magnifierFitted => widget.fitted;
  @override
  DropperArm? get magnifierArm => _arm;
  @override
  int get magnifierReach {
    final width = _ui.dropperPatch.value?.width ?? 0;
    return math.min(gripReach(width), dropperWindow ~/ 2 - 8);
  }

  @override
  (Color, String)? magnifierWord(BridgeSampledPixels window, int x, int y) {
    if (_surfacing || _quad != null) return null;
    final grip = _gripAt(window, x, y);
    if (grip == null) return null;
    return (
      _gripColour(ThemeScope.of(context).theme, grip),
      switch (grip) {
        TrackGrip.holds => l10n.trackGripHolds,
        TrackGrip.slips => l10n.trackGripSlips,
        TrackGrip.plain => l10n.trackGripPlain,
      }
    );
  }

  TrackGrip? _gripAt(BridgeSampledPixels window, int x, int y) =>
      windowCovers(window, x, y) ? gripAt(window, x, y) : null;

  Color _gripColour(LumitTheme t, TrackGrip grip) => switch (grip) {
        TrackGrip.holds => t.success,
        TrackGrip.slips => t.warning,
        TrackGrip.plain => t.error,
      };

  @override
  void initState() {
    super.initState();
    _tool = _ui.tools.tool;
    _changes = Listenable.merge([
      _ui.playheadFrame,
      _ui.playing,
      _ui.selectedLayers,
      _ui.selectedProperties,
      _ui.tools,
      _ui.model,
      _ui.dropperPatch,
      _tracking,
    ]);
    pointSpots.add(_spotAt);
    _ui.penKeys.add(_onKey);
    _ui.tools.addListener(_onTool);
    _ui.playing.addListener(_onPlaying);
    _releases.addAll([
      EscapeLadder.register(EscapeRung.gesture, _letGo),
      EscapeLadder.register(EscapeRung.selection, _stepBack),
    ]);
  }

  @override
  void dispose() {
    pointSpots.remove(_spotAt);
    _ui.penKeys.remove(_onKey);
    _ui.tools.removeListener(_onTool);
    _ui.playing.removeListener(_onPlaying);
    for (final release in _releases) {
      release();
    }
    super.dispose();
  }

  @override
  void didUpdateWidget(ViewerPointsLayer old) {
    super.didUpdateWidget(old);
    if (old.comp != widget.comp) _let();
    if (old.fitted != widget.fitted) redrawMagnifierAfterFrame();
  }

  PointSpot? _spotAt(Offset global) {
    final area = context.findRenderObject();
    final box = _target;
    if (box == null || area is! RenderBox || !area.hasSize) return null;
    final at = area.globalToLocal(global);
    final id = area.size.contains(at) ? _hitAt(at, menu: true)?.id : null;
    final on = _shown(box).where((s) => s.point.id == id).firstOrNull;
    if (on == null) return null;
    return (
      layer: box.layer,
      points: [on.point.id],
      box: MatrixUtils.transformRect(area.getTransformTo(null), on.area),
      row: false,
    );
  }

  void _onTool() {
    if (_tool == _ui.tools.tool) return;
    _tool = _ui.tools.tool;
    setState(_let);
    if (!_armed) _tracking.waiting = null;
  }

  void _onPlaying() {
    if (_ui.playing.value) setState(_let);
  }

  bool _letGo() {
    if (_box == null) return false;
    setState(_let);
    return true;
  }

  bool _stepBack() {
    if (_tracking.running) {
      _tracking.stop();
      return true;
    }
    if (_armed) {
      _ui.tools.select(ToolMode.select);
      return true;
    }
    if (_tracking.waiting != null) {
      _tracking.waiting = null;
      return true;
    }
    if (_tracking.pickedOn == null) return false;
    _ui.selectedProperties.value = const [];
    return true;
  }

  void _let() {
    _held = null;
    _box = null;
    _to = null;
    _went = false;
    _stagedHalf = _stagedReach = null;
    _quad = _stagedQuad = null;
    _aim = null;
    _overBar = false;
    dropMagnifier();
  }

  LayerBox? _pictured(LayerBox box) {
    if (box.isClip ||
        !box.shown ||
        !canTrackPoints(_ui.model.byId(box.id))) {
      return null;
    }
    if (!_armed && _tracking.pointsOf(box.layer).isEmpty) return null;
    final picture = _tracking.picture(box.layer);
    if (picture == null) return null;
    final place = picture.place;
    if (place != null && box.map.projected) return null;
    return LayerBox(
      layer: box.layer,
      id: box.id,
      map: place == null ? box.map : _placed(box.map, place),
      bounds: Size(picture.width.toDouble(), picture.height.toDouble()),
      draggable: false,
      scalable: false,
      rotationDegrees: 0,
    );
  }

  ViewerLayerMap _placed(ViewerLayerMap row, List<double> place) =>
      ViewerLayerMap.of(
        positionX: 0,
        positionY: 0,
        anchorX: 0,
        anchorY: 0,
        scaleXPercent: 100,
        scaleYPercent: 100,
        rotationDegrees: 0,
        origin: row.origin,
        viewScale: row.viewScale,
        parent: row.carry((
          a: place[0],
          b: place[1],
          c: place[2],
          d: place[3],
          e: place[4],
          f: place[5],
          g: 0,
          h: 0,
          i: 1,
        )),
      );

  LayerBox? get _target {
    final on = _tracking.runningOn ??
        _tracking.pickedOn ??
        primarySelectedBox(widget.boxes, _ui.selectedLayerIds)?.layer;
    final box = widget.boxes
        .where((b) => b.id == on?.internallayerId && !b.isClip)
        .firstOrNull;
    return box == null ? null : _pictured(box);
  }

  bool _within(LayerBox box, Offset at) =>
      box.frameRect.contains(box.map.layerOf(at));

  List<_Shown> _shown(LayerBox box) {
    final points = {for (final p in _tracking.pointsOf(box.layer)) p.id: p};
    final picked = {for (final p in _tracking.picked(box.layer)) p.id};
    final held = _held;
    return [
      for (final mark in _tracking.marks(box.layer))
        if (points[mark.id] case final point?)
          _Shown(
            point,
            mark,
            box.map,
            picked: picked.contains(mark.id),
            quad: !point.surface
                ? null
                : held?.id == mark.id && _stagedQuad != null
                    ? _stagedQuad
                    : [for (final (x, y) in mark.corners) Offset(x, y)],
            at: held != null &&
                    !point.surface &&
                    held.id == mark.id &&
                    held.corner == null &&
                    _went &&
                    _to != null
                ? _clamped(box, _to!)
                : Offset(mark.x, mark.y),
            half: held?.id == mark.id ? _stagedHalf ?? point.half : point.half,
            reach:
                held?.id == mark.id ? _stagedReach ?? point.reach : point.reach,
          ),
    ];
  }

  Offset _clamped(LayerBox box, Offset screen) {
    final (at, rect) = (box.map.layerOf(screen), box.frameRect);
    return Offset(at.dx.clamp(rect.left, rect.right),
        at.dy.clamp(rect.top, rect.bottom));
  }

  _Hit? _hitAt(Offset p, {bool menu = false}) {
    final box = _target;
    if (box == null || !widget.showControls && !_armed) return null;
    final placing = _armed && !menu;
    if (placing && _surfacing) return null;
    final shown = [
      for (final s in _shown(box))
        if (!placing || !s.surface) s,
    ];
    _Shown? near;
    var nearest = placing ? 10.0 : 13.0;
    for (final s in shown) {
      if (s.surface) continue;
      final d = (s.centre - p).distance;
      if (d < nearest) (near, nearest) = (s, d);
    }
    _Hit point(_Shown s) => (id: s.point.id, corner: null, reach: false);
    final picked = [
      for (final s in shown)
        if (s.picked) s
    ];
    _Hit? surface() {
      for (final s in shown.reversed) {
        if (s.surface && !s.picked && (menu ? s.holds(box.map.layerOf(p)) : s.edged(p))) {
          return point(s);
        }
      }
      return null;
    }

    if (picked.length != 1) {
      if (near != null) return point(near);
      for (final s in picked) {
        if (s.holds(box.map.layerOf(p))) return point(s);
      }
      return surface();
    }
    final one = picked.single;
    double far(Offset q) => (q - p).distance;
    double edge(Offset q) => math.min(5, 0.35 * (q - one.centre).distance);
    final inside = one.holds(box.map.layerOf(p)) &&
        (menu || !one.surface || !_pinnedAt(box, one, p));
    final other = near == null || near.point.id == one.point.id ? null : near;
    if (other == null &&
        !one.surface &&
        far(one.centre) < 5 &&
        one.inner.every((q) => far(q) > edge(q))) {
      return point(one);
    }
    final grab = placing ? 5.0 : 10.0;
    var best = grab;
    _Hit? corner;
    for (final (reach, corners) in [
      (false, one.inner),
      if (!one.surface) (true, one.outer),
    ]) {
      for (final (i, q) in corners.indexed) {
        final d = far(q);
        if (d >= best || !reach && inside && !one.surface && d >= edge(q)) {
          continue;
        }
        best = d;
        corner = (id: one.point.id, corner: i, reach: reach);
      }
    }
    if (corner != null && (other == null || far(other.centre) >= best)) {
      return corner;
    }
    return near != null
        ? point(near)
        : inside
            ? point(one)
            : surface();
  }

  bool _pinnedAt(LayerBox box, _Shown surface, Offset p) {
    final on = {
      for (final entry
          in _tracking.followersOf(box.layer, [surface.point.id]))
        entry.layer.internallayerId,
    };
    return widget.boxes.any((b) => on.contains(b.id) && b.shown && b.contains(p));
  }

  List<Offset> _drawn(LayerBox box, Offset from, Offset to) {
    final (a, b) = (_clamped(box, from), _clamped(box, to));
    final far = (b - a) * box.map.scaleAt(from);
    if (far.dx.abs() >= 6 && far.dy.abs() >= 6) {
      return cornersOf(Rect.fromPoints(a, b));
    }
    final all = box.frameRect;
    final size = Size(all.width * _fresh.width, all.width * _fresh.height);
    final at = Offset(
      (a.dx - size.width / 2).clamp(all.left, all.right - size.width),
      (a.dy - size.height / 2)
          .clamp(all.top, math.max(all.top, all.bottom - size.height)),
    );
    return cornersOf(at & size);
  }

  bool _claims(Offset at) {
    if (_box != null) return true;
    if (_ui.playing.value ||
        _tracking.running ||
        _ui.dropper.value != null ||
        !_armed && _ui.tools.tool != ToolMode.select) {
      return false;
    }
    return _armed && widget.fitted.contains(at) || _hitAt(at) != null;
  }

  void _press(PointerDownEvent e) {
    if (e.buttons != kPrimaryButton || _box != null) return;
    final p = e.localPosition;
    final box = _target;
    final hit = _hitAt(p);
    _overBar = false;
    if (box != null && hit != null) {
      final picked = [for (final x in _tracking.picked(box.layer)) x.id];
      _had = picked.contains(hit.id);
      if (hit.corner == null && HardwareKeyboard.instance.isShiftPressed) {
        _tracking.pick(box.layer, [
          for (final id in picked)
            if (id != hit.id) id,
          if (!_had) hit.id,
        ]);
        return;
      }
      if (!_had) _tracking.pick(box.layer, [hit.id]);
      setState(() {
        _held = hit;
        _box = box;
        _down = _to = p;
        _aim = null;
      });
      return;
    }
    if (!_armed) return;
    final on = _under(p);
    if (on == null) return;
    setState(() {
      _box = on;
      _down = _to = p;
      _aim = null;
    });
    magnify(p, e.position);
  }

  LayerBox? _under(Offset p) {
    final why = whyNotDrawnOn(_ui);
    final on = why != null
        ? null
        : [_target]
            .followedBy(widget.boxes.map(_pictured))
            .nonNulls
            .where((b) => _within(b, p))
            .firstOrNull;
    if (on == null) {
      widget.state.postNotice(why ?? l10n.trackPointNeedsFootage);
    }
    return on;
  }

  void _move(PointerMoveEvent e) {
    final box = _box;
    if (box == null) return;
    final p = e.localPosition;
    final held = _held;
    if (held == null) {
      setState(() => _to = p);
      magnify(p, e.position);
      return;
    }
    if (!_went) {
      if ((p - _down).distance < (_had ? 3 : 4)) return;
      _went = true;
      if (held.corner == null) _tracking.pick(box.layer, [held.id]);
      _quad = _shown(box).where((s) => s.point.id == held.id).firstOrNull?.quad;
    }
    final quad = _quad;
    setState(() {
      _to = p;
      if (quad != null) {
        _bend(box, quad, held.corner, p);
      } else if (held.corner != null) {
        _stretch(box, held, p);
      }
    });
    if ((held.corner == null) == (quad == null)) magnify(p, e.position);
  }

  void _bend(LayerBox box, List<Offset> quad, int? corner, Offset p) {
    final to = box.map.layerOf(p);
    final by = to - box.map.layerOf(_down);
    _stagedQuad = corner == null
        ? [for (final c in quad) c + by]
        : withCorner(quad, corner, to, box.frameRect.width * _leastSide);
  }

  void _stretch(LayerBox box, _Hit held, Offset p) {
    final shown = _shown(box).where((s) => s.point.id == held.id).firstOrNull;
    if (shown == null) return;
    final width = box.frameRect.width;
    final size = shown.mark.size == 0 ? 1.0 : shown.mark.size;
    final away = box.map.layerOf(p) - shown.at;
    if (held.reach) {
      final far = math.max(away.dx.abs(), away.dy.abs()) - shown.half * size;
      _stagedReach = far.clamp(width * _leastReach, width * _mostReach);
    } else {
      final on = shown.upright(away);
      _stagedHalf = (math.max(on.dx.abs(), on.dy.abs()) / size)
          .clamp(width * _leastHalf, width * _mostHalf);
    }
  }

  void _release(PointerUpEvent e) {
    final (box, held, went) = (_box, _held, _went);
    if (box == null) return;
    final at = _clamped(box, e.localPosition);
    final (half, reach, quad) = (_stagedHalf, _stagedReach, _stagedQuad);
    final drawn = held == null && _surfacing
        ? _drawn(box, _down, e.localPosition)
        : null;
    setState(_let);
    if (held == null) {
      drawn == null ? _place(box, at) : _lay(box, drawn);
      return;
    }
    final frame = _ui.playheadFrame.value;
    if (!went) {
      if (held.corner != null) return;
      _tracking.pick(box.layer, [held.id]);
      final last = _clicked;
      _clicked = (held.id, e.timeStamp);
      if (last != null &&
          last.$1 == held.id &&
          e.timeStamp - last.$2 < kDoubleTapTimeout) {
        _clicked = null;
        _rename(box.layer, held.id);
      }
      return;
    }
    if (quad != null) {
      _tracking.edit(box.layer, () => box.layer.moveTrackSurface(
            frame: frame,
            id: held.id,
            corners: [for (final c in quad) (c.dx, c.dy)],
          ));
      return;
    }
    if (held.corner == null) {
      _tracking.edit(box.layer, () => box.layer.moveTrackPoints(
            frame: frame,
            moves: [BridgePointMove(id: held.id, x: at.dx, y: at.dy)],
          ));
      return;
    }
    final point =
        _tracking.pointsOf(box.layer).where((p) => p.id == held.id).firstOrNull;
    if (point == null) return;
    _tracking.edit(box.layer, () => box.layer.setTrackBox(
          id: held.id,
          half: half ?? point.half,
          reach: reach ?? point.reach,
        ));
  }

  int _nextNumber(LayerBox box, bool surface, String Function(int) named) {
    final points = _tracking.pointsOf(box.layer);
    final names = {for (final p in points) p.name};
    var number = points.where((p) => p.surface == surface).length + 1;
    while (names.contains(named(number))) {
      number++;
    }
    return number;
  }

  void _lay(LayerBox box, List<Offset> quad) {
    final number = _nextNumber(box, true, l10n.trackSurfaceNumbered);
    final before = _tracking.pointsOf(box.layer).length;
    final colours = ThemeScope.of(context).theme.labels.length - 1;
    UuidValue? made;
    _tracking.edit(box.layer, () => made = box.layer.addTrackSurface(
          frame: _ui.playheadFrame.value,
          name: l10n.trackSurfaceNumbered(number),
          colour: 1 + before % colours,
          corners: [for (final c in quad) (c.dx, c.dy)],
          reach: box.frameRect.width * _ui.tools.trackMotion.reach,
        ));
    final id = made;
    if (id == null) return;
    _tracking.pick(box.layer, [id]);
    _tracking.putAway(box.layer);
  }

  void _place(LayerBox box, Offset at) {
    final picked = [
      for (final p in _tracking.picked(box.layer))
        if (!p.surface) p,
    ];
    final number = _nextNumber(box, false, l10n.trackPointNumbered);
    final width = box.frameRect.width;
    final colours = ThemeScope.of(context).theme.labels.length - 1;
    UuidValue? made;
    _tracking.edit(box.layer, () => made = box.layer.addTrackPoint(
          frame: _ui.playheadFrame.value,
          name: l10n.trackPointNumbered(number),
          colour: 1 + (number - 1) % colours,
          at: (at.dx, at.dy),
          half: width * _half,
          reach: width * _ui.tools.trackMotion.reach,
        ));
    final id = made;
    if (id == null) return;
    _tracking.pick(box.layer, [
      if (picked.every((p) => !p.tracked))
        for (final p in picked) p.id,
      id,
    ]);
  }

  Future<void> _rename(LayerReference layer, UuidValue id) async {
    final point =
        _tracking.pointsOf(layer).where((p) => p.id == id).firstOrNull;
    if (point == null) return;
    final name = await askThemeName(context,
        title: l10n.rename, suggested: point.name, confirm: l10n.rename);
    if (name == null || name.trim().isEmpty) return;
    _tracking.edit(layer, () => layer.renameTrackPoint(id: id, name: name.trim()));
  }

  void _menu(TapUpDetails details) {
    final box = _target;
    final hit = _hitAt(details.localPosition, menu: true);
    if (box == null || hit == null) {
      widget.menus.openPicture?.call(details);
      return;
    }
    if (!_tracking.picked(box.layer).any((p) => p.id == hit.id)) {
      _tracking.pick(box.layer, [hit.id]);
    }
    showMenuEntriesAt(
      context,
      details.globalPosition,
      trackPointEntries(_ui, box.layer,
          onRename: () => _rename(box.layer, hit.id)),
    );
  }

  bool _onKey(KeyEvent event) {
    if (event is KeyUpEvent ||
        _ui.activePanel != Panel.viewer ||
        _ui.activeViewId != widget.viewId ||
        _ui.playing.value ||
        _tracking.running ||
        _box != null) {
      return false;
    }
    final key = event.logicalKey;
    final box = _target;
    if (_armed &&
        (key == LogicalKeyboardKey.enter ||
            key == LogicalKeyboardKey.numpadEnter)) {
      if (event is! KeyDownEvent) return true;
      final middle = widget.fitted.center;
      final on = _under(middle);
      if (on != null) {
        _surfacing
            ? _lay(on, _drawn(on, middle, middle))
            : _place(on, _clamped(on, middle));
      }
      return true;
    }
    if (box == null) return false;
    final picked = _tracking.picked(box.layer);
    if (picked.isEmpty) return false;
    if (picked.length == 1 &&
        _ui.keymap.actionFor(BridgeKeyContext.timeline, event) ==
            'layer.rename') {
      if (event is KeyDownEvent) _rename(box.layer, picked.single.id);
      return true;
    }
    final keys = HardwareKeyboard.instance;
    if (keys.isControlPressed || keys.isMetaPressed || keys.isAltPressed) {
      return false;
    }
    final step = switch (key) {
      LogicalKeyboardKey.arrowLeft => const Offset(-1, 0),
      LogicalKeyboardKey.arrowRight => const Offset(1, 0),
      LogicalKeyboardKey.arrowUp => const Offset(0, -1),
      LogicalKeyboardKey.arrowDown => const Offset(0, 1),
      _ => null,
    };
    if (step == null) return false;
    final by = step * (keys.isShiftPressed ? 10 : 1);
    final ids = {for (final p in picked) p.id};
    final marks = _tracking.marks(box.layer);
    return _tracking.edit(box.layer, () => box.layer.moveTrackPoints(
          frame: _ui.playheadFrame.value,
          moves: [
            for (final mark in marks)
              if (ids.contains(mark.id))
                BridgePointMove(
                    id: mark.id, x: mark.x + by.dx, y: mark.y + by.dy),
          ],
        ));
  }

  void _hover(PointerHoverEvent e) {
    final at = e.localPosition;
    final aim = _armed && _hitAt(at) == null && widget.fitted.contains(at);
    setState(() => _aim = aim ? at : null);
    if (aim) {
      magnify(at, e.position);
    } else {
      dropMagnifier();
    }
  }

  MouseCursor _cursorAt(Offset? at) {
    final hit = _held ?? (at == null ? null : _hitAt(at));
    final surface = hit != null &&
        _target != null &&
        _tracking.pointsOf(_target!.layer).any((p) => p.surface && p.id == hit.id);
    return switch (hit?.corner) {
      null when hit != null => SystemMouseCursors.move,
      _ when surface => SystemMouseCursors.precise,
      null => SystemMouseCursors.precise,
      0 || 2 => SystemMouseCursors.resizeUpLeftDownRight,
      _ => SystemMouseCursors.resizeUpRightDownLeft,
    };
  }

  Offset? _over;

  @override
  Widget build(BuildContext context) => Positioned.fill(
        child: ListenableBuilder(
          listenable: _changes,
          builder: (context, _) => _overlay(context),
        ),
      );

  Widget _overlay(BuildContext context) {
    if (_ui.playing.value) return const SizedBox.shrink();
    final box = _box ?? _target;
    final running = _tracking.running;
    final drawn = widget.showControls || running;
    if (!_armed && _box == null && (!drawn || box == null)) {
      return const SizedBox.shrink();
    }
    final t = ThemeScope.of(context).theme;
    final shown = box == null ? const <_Shown>[] : _shown(box);
    final window = _ui.dropperPatch.value;
    final aim = _aim;
    TrackGrip? grip;
    if (aim != null && window != null && magnifierCovers(aim)) {
      final (x, y) = windowPixelAt(window, magnifierU(aim), magnifierV(aim));
      grip = _gripAt(window, x, y);
    }
    return Stack(
      children: [
        Positioned.fill(
          child: HitWhere(
            test: _claims,
            child: MouseRegion(
              cursor: _cursorAt(_over),
              onHover: (e) => _over = e.localPosition,
              onExit: (_) => setState(() {
                _over = _aim = null;
                if (_box == null) dropMagnifier();
              }),
              child: Listener(
                behavior: HitTestBehavior.opaque,
                onPointerDown: _press,
                onPointerMove: _move,
                onPointerUp: _release,
                onPointerCancel: (_) => setState(_let),
                onPointerHover: _hover,
                child: RawGestureDetector(
                  gestures: {
                    EagerGestureRecognizer:
                        GestureRecognizerFactoryWithHandlers<
                            EagerGestureRecognizer>(
                      () => EagerGestureRecognizer(
                          allowedButtonsFilter: (b) => b == kPrimaryButton),
                      (_) {},
                    ),
                  },
                  child: GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onSecondaryTapUp: _menu,
                  ),
                ),
              ),
            ),
          ),
        ),
        Positioned.fill(
          child: IgnorePointer(
            child: CustomPaint(
              key: const ValueKey('viewer-track-point-marks'),
              painter: _PointsPainter(
                theme: t,
                shown: shown,
                editing: !running,
                named: _box == null,
                grid: _tracking.grid && !running,
                placing: _placing && _to != null
                    ? _Shown.fresh(
                        box!.map,
                        _clamped(box, _to!),
                        box.frameRect.width * _half,
                        box.frameRect.width * _ui.tools.trackMotion.reach,
                        _surfacing ? _drawn(box, _down, _to!) : null,
                      )
                    : null,
                aim: _surfacing ? null : aim,
                aimColour: grip == null ? null : _gripColour(t, grip),
              ),
            ),
          ),
        ),
        if (box != null && _box == null)
          if (_bar(box, shown) case final bar?) bar,
      ],
    );
  }

  Widget? _bar(LayerBox box, List<_Shown> shown) {
    final picked = [
      for (final s in shown)
        if (s.picked) s
    ];
    final running = _tracking.running;
    final on = picked.isNotEmpty
        ? picked
        : running
            ? shown
            : _tracking.waiting != null
                ? const <_Shown>[]
                : [
                    for (final s in shown)
                      if (s.point.due) s
                  ];
    final held = running || _overBar ? _barBeside : null;
    final beside = held ??
        on.map((s) => s.area).fold<Rect?>(
            null, (all, area) => all?.expandToInclude(area) ?? area);
    _barBeside = beside;
    if (beside == null || on.isEmpty && !running) {
      _overBar = false;
      return null;
    }
    return Positioned.fill(
      child: CustomSingleChildLayout(
        delegate: _Beside(beside),
        child: MouseRegion(
          onEnter: (_) => _overBar = true,
          onExit: (_) => setState(() => _overBar = false),
          child: ViewerPointBar(
            uiState: _ui,
            layer: box.layer,
            points: [for (final s in on) s.point],
            marks: [for (final s in on) s.mark],
            picked: picked.isNotEmpty,
          ),
        ),
      ),
    );
  }
}

class _Beside extends SingleChildLayoutDelegate {
  final Rect beside;

  const _Beside(this.beside);

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) =>
      constraints.loosen();

  @override
  Offset getPositionForChild(Size size, Size child) {
    const edge = 6.0;
    final below = beside.bottom + 9;
    final above = beside.top - child.height - 24;
    final y = below + child.height > size.height - edge && above > edge
        ? above
        : below;
    return Offset(
      (beside.center.dx - child.width / 2)
          .clamp(edge, math.max(edge, size.width - child.width - edge)),
      y.clamp(edge, math.max(edge, size.height - child.height - edge)),
    );
  }

  @override
  bool shouldRelayout(_Beside old) => old.beside != beside;
}

class _Shown {
  final BridgeTrackedPoint point;
  final BridgeTrackMark mark;
  final ViewerLayerMap map;
  final bool picked;
  final Offset at;
  final double half;
  final double reach;
  final List<Offset>? quad;
  final Offset centre;

  _Shown(this.point, this.mark, this.map,
      {required this.picked,
      required this.at,
      required this.half,
      required this.reach,
      this.quad})
      : centre = map.toScreen(at.dx, at.dy);

  _Shown.fresh(ViewerLayerMap map, Offset at, double half, double reach,
      List<Offset>? quad)
      : this(
            BridgeTrackedPoint(
              id: UuidValue.fromString(Namespace.nil.value),
              name: '',
              colour: 0,
              surface: quad != null,
              half: half,
              reach: reach,
              tracked: false,
              due: true,
              gaps: 0,
            ),
            BridgeTrackMark(
              id: UuidValue.fromString(Namespace.nil.value),
              x: at.dx,
              y: at.dy,
              turn: 0,
              size: 1,
              followed: true,
              hidden: false,
              stale: false,
              key: true,
              before: false,
              after: false,
              corners: const [],
              trail: const [],
            ),
            map,
            picked: true,
            at: at,
            half: half,
            reach: reach,
            quad: quad);

  bool get surface => quad != null;

  static const _corners = [
    Offset(-1, -1),
    Offset(1, -1),
    Offset(1, 1),
    Offset(-1, 1),
  ];

  Offset _turned(Offset v, double degrees) {
    final turn = degrees * math.pi / 180;
    final (c, s) = (math.cos(turn), math.sin(turn));
    return Offset(v.dx * c - v.dy * s, v.dx * s + v.dy * c);
  }

  Offset upright(Offset away) => _turned(away, -mark.turn);

  Offset _onScreen(Offset away) => map.toScreen(at.dx + away.dx, at.dy + away.dy);

  late final List<Offset> inner = [
    for (final c in quad ?? const <Offset>[]) map.toScreen(c.dx, c.dy),
    if (!surface)
      for (final c in _corners)
        _onScreen(_turned(c * half * mark.size, mark.turn)),
  ];

  late final List<Offset> outer = surface
      ? inner
      : [
          for (final c in _corners) _onScreen(c * (half * mark.size + reach)),
        ];

  late final Rect area = outer.fold(
      Rect.fromPoints(outer.first, outer.first),
      (r, p) => r.expandToInclude(Rect.fromPoints(p, p)));

  bool edged(Offset p) {
    for (var i = 0; i < 4; i++) {
      final (a, b) = (inner[i], inner[(i + 1) % 4]);
      final (along, to) = (b - a, p - a);
      final t = along.distanceSquared == 0
          ? 0.0
          : ((to.dx * along.dx + to.dy * along.dy) / along.distanceSquared)
              .clamp(0.0, 1.0);
      if ((a + along * t - p).distance < 7) return true;
    }
    return false;
  }

  bool holds(Offset layer) {
    if (quad case final quad?) {
      return (Path()..addPolygon(quad, true)).contains(layer);
    }
    final away = upright(layer - at);
    final far = half * mark.size;
    return away.dx.abs() < far && away.dy.abs() < far;
  }
}

class _PointsPainter extends CustomPainter {
  final LumitTheme theme;
  final List<_Shown> shown;
  final bool editing;
  final bool named;
  final bool grid;
  final _Shown? placing;
  final Offset? aim;
  final Color? aimColour;

  const _PointsPainter({
    required this.theme,
    required this.shown,
    required this.editing,
    required this.named,
    required this.grid,
    required this.placing,
    required this.aim,
    required this.aimColour,
  });

  Color get _outline => theme.surface0.withValues(alpha: 0.65);

  void _closed(Canvas canvas, List<Offset> corners, Color colour, double width,
      {bool dashed = false}) {
    paintTwoPassStroke(_outline, colour, (paint) {
      if (!dashed) {
        canvas.drawPath(Path()..addPolygon(corners, true), paint);
        return;
      }
      for (var i = 0; i < corners.length; i++) {
        final (a, b) = (corners[i], corners[(i + 1) % corners.length]);
        final length = (b - a).distance;
        for (var x = 0.0; x < length; x += 8) {
          canvas.drawLine(Offset.lerp(a, b, x / length)!,
              Offset.lerp(a, b, math.min(1, (x + 4) / length))!, paint);
        }
      }
    }, outlineWidth: width + 1.8, markWidth: width);
  }

  void _handles(Canvas canvas, List<Offset> corners, double size,
      {bool solid = false}) {
    for (final c in corners) {
      final rect = Rect.fromCircle(center: c, radius: size);
      canvas.drawRect(
          rect, Paint()..color = solid ? theme.textPrimary : theme.surface0);
      if (solid) continue;
      canvas.drawRect(
          rect,
          Paint()
            ..color = theme.textPrimary
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1.4);
    }
  }

  void _trail(Canvas canvas, _Shown s, Color colour) {
    for (final dot in s.mark.trail) {
      final fade = (0.9 - dot.away * 0.95).clamp(0.12, 1.0);
      final paint = Paint()
        ..color = (dot.hidden ? theme.textPrimary : colour)
            .withValues(alpha: fade * (dot.stale ? 0.35 : 1));
      if (dot.hidden) {
        paint
          ..style = PaintingStyle.stroke
          ..strokeWidth = 0.9;
      }
      canvas.drawCircle(
          s.map.toScreen(dot.x, dot.y), dot.key ? 3.2 : 1.4, paint);
    }
  }

  void _cross(Canvas canvas, Offset at, Color colour) {
    paintTwoPassStroke(_outline, colour, (paint) {
      canvas.drawCircle(at, 5, paint);
      for (final d in const [
        Offset(1, 0),
        Offset(-1, 0),
        Offset(0, 1),
        Offset(0, -1),
      ]) {
        canvas.drawLine(at + d * 2, at + d * 9, paint);
      }
    }, outlineWidth: 3.2, markWidth: 1.5);
  }

  void _name(Canvas canvas, Size size, String name, Offset at) {
    final text = TextPainter(
      text: TextSpan(
          text: name, style: theme.small.copyWith(color: theme.textPrimary)),
      textDirection: nameDirection(name) ?? TextDirection.ltr,
      maxLines: 1,
      ellipsis: '…',
    )..layout(maxWidth: 160);
    final wide = text.width + 10;
    final box = Rect.fromLTWH(
      at.dx.clamp(3, math.max(3, size.width - wide - 3)),
      at.dy.clamp(3, math.max(3, size.height - 19)),
      wide,
      16,
    );
    canvas.drawRRect(
      RRect.fromRectAndRadius(box, Radius.circular(theme.tokens.rSm)),
      Paint()..color = theme.surface1.withValues(alpha: 0.93),
    );
    text.paint(canvas, Offset(box.left + 5, box.center.dy - text.height / 2));
  }

  void _boxes(Canvas canvas, _Shown s, {required bool handles}) {
    final lost = s.mark.hidden || !s.mark.followed;
    if (!s.surface) {
      _closed(canvas, s.outer, theme.textPrimary.withValues(alpha: 0.8), 1);
    }
    _closed(canvas, s.inner, lost ? theme.warning : theme.textPrimary, 1.5,
        dashed: lost);
    if (!handles) return;
    _handles(canvas, s.inner, 3.5);
    if (!s.surface) _handles(canvas, s.outer, 2.8, solid: true);
  }

  void _grid(Canvas canvas, _Shown s) {
    final at = across(s.inner);
    paintTwoPassStroke(_outline, theme.accent, (paint) {
      for (var i = 1; i < 6; i++) {
        canvas.drawLine(at(i / 6, 0), at(i / 6, 1), paint);
        canvas.drawLine(at(0, i / 6), at(1, i / 6), paint);
      }
    }, outlineWidth: 2.2, markWidth: 1);
  }

  @override
  void paint(Canvas canvas, Size size) {
    final single = shown.where((s) => s.picked).length == 1;
    for (final s in shown) {
      final colour = theme.labelColour(s.point.colour);
      if (s.picked) {
        if (!s.surface) _trail(canvas, s, colour);
        if (s.surface && grid) _grid(canvas, s);
        if (editing || s.surface) {
          _boxes(canvas, s, handles: single && editing);
        }
      }
      final lost = s.mark.hidden || !s.mark.followed;
      final mark = lost ? theme.textPrimary.withValues(alpha: 0.7) : colour;
      if (!s.surface) {
        _cross(canvas, s.centre, mark);
      } else if (!s.picked) {
        _closed(canvas, s.inner, mark, 1.5);
      }
      if (!editing || !named) continue;
      final corner = s.picked || s.surface ? s.area.topLeft : null;
      _name(
          canvas,
          size,
          s.point.name,
          corner == null
              ? s.centre + const Offset(12, -21)
              : corner - const Offset(0, 19));
    }
    if (placing case final s?) {
      _boxes(canvas, s, handles: false);
      if (!s.surface) _cross(canvas, s.centre, theme.textPrimary);
    }
    if (aim case final at?) {
      paintTwoPassStroke(_outline, aimColour ?? theme.textPrimary,
          (paint) => canvas.drawCircle(at, 13, paint),
          outlineWidth: 4, markWidth: 2);
    }
  }

  @override
  bool shouldRepaint(_PointsPainter old) => true;
}
