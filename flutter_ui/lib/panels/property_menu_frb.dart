import 'dart:math' as math;

import 'package:flutter/rendering.dart' show OverflowBoxFit;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/fx_console_frb.dart'
    show lastKnownPointerPosition, pointerInWindow;
import '../state/timeline_columns.dart';
import '../theme/motion.dart';
import '../widgets/controls.dart';
import 'fx_key_strip.dart' show FxTimeStrip;
import 'layer_fold_frb.dart';
import 'layer_mirror.dart';
import 'timeline_layer_rows_frb.dart';
import 'transform_rows_frb.dart' show TransformGroup, transformCellWidth;

typedef RevealPaths = List<String> Function(
    String id, BridgeLayerEntry entry, String action);

typedef FoldRowsOf = List<LayerFoldRow> Function(
    BridgeLayerEntry entry, Set<String> open);

const double _nameWidth = 212;
const double _cellGap = 4;

class PropertyMenu {
  PropertyMenu({required this.paths, required this.foldRows});

  final RevealPaths paths;
  final FoldRowsOf foldRows;

  ValueNotifier<_Shown>? _shown;
  void Function(String action)? _toggle;
  VoidCallback? _close;

  void hold(BuildContext context, LumitUiState ui, String action) {
    if (lumitModalOpen) return;
    if (_shown != null) {
      _toggle?.call(action);
      return;
    }
    final comp = ui.selectedComp;
    final picked = ui.selectedLayers.value;
    final layer = picked
            .where((l) => !(ui.model
                    .byId(l.internallayerId)
                    ?.info
                    .switches
                    .locked ??
                true))
            .firstOrNull ??
        ui.selectedLayer.value;
    if (comp == null || layer == null) return;
    final shown = _shown =
        ValueNotifier((actions: [action], hidden: const <String>{}));
    showLumitPopup<void>(
      context: context,
      position: _anchor(context),
      springs: true,
      builder: (close) {
        _close = () => close(null);
        return _PropertyMenuBody(
          ui: ui,
          comp: comp,
          layer: layer,
          shown: shown,
          onToggle: (toggle) => _toggle = toggle,
          paths: paths,
          foldRows: foldRows,
          close: () => close(null),
        );
      },
    ).whenComplete(() {
      if (identical(_shown, shown)) {
        _shown = null;
        _close = null;
        _toggle = null;
      }
    });
  }

  static Offset _anchor(BuildContext context) {
    final pointer = lastKnownPointerPosition;
    if (pointer != null && pointerInWindow) return pointer;
    final box = context.findRenderObject()! as RenderBox;
    return box.localToGlobal(box.size.center(Offset.zero));
  }

  void dispose() {
    if (_close case final close?) {
      WidgetsBinding.instance.addPostFrameCallback((_) => close());
    }
  }
}

typedef _Shown = ({List<String> actions, Set<String> hidden});

typedef _MenuRow = ({String path, String? heading, LayerFoldRow row});

class _PropertyMenuBody extends StatefulWidget {
  final LumitUiState ui;
  final CompositionReference comp;
  final LayerReference layer;
  final ValueNotifier<_Shown> shown;
  final ValueChanged<ValueChanged<String>> onToggle;
  final RevealPaths paths;
  final FoldRowsOf foldRows;
  final VoidCallback close;

  const _PropertyMenuBody({
    required this.ui,
    required this.comp,
    required this.layer,
    required this.shown,
    required this.onToggle,
    required this.paths,
    required this.foldRows,
    required this.close,
  });

  @override
  State<_PropertyMenuBody> createState() => _PropertyMenuBodyState();
}

class _PropertyMenuBodyState extends State<_PropertyMenuBody> {
  late final LumitUiState _ui = widget.ui;
  late final Set<UuidValue> _picked;
  late final LayerReference _layer = _picked.length < 2
      ? widget.layer
      : LayerMirror(
          widget.layer,
          comp: widget.comp,
          frame: () => _ui.playheadFrame.value,
          others: () => [
            for (final entry in _ui.model.heldLayers)
              if (_picked.contains(entry.layer.internallayerId) &&
                  entry.layer.internallayerId != widget.layer.internallayerId &&
                  !entry.info.switches.locked)
                entry,
          ],
          sounds: (entry) => widget
              .foldRows(entry, everyFoldPath)
              .any((row) => row is FoldVolumeRow),
        );
  late final Listenable _shows = Listenable.merge([_ui.model, widget.shown]);

  @override
  void initState() {
    super.initState();
    _picked = _ui.selectedLayerIds;
    widget.onToggle(_toggle);
    _ui.selectedLayers.addListener(_leave);
    _ui.model.addListener(_leave);
  }

  @override
  void dispose() {
    _ui.selectedLayers.removeListener(_leave);
    _ui.model.removeListener(_leave);
    super.dispose();
  }

  void _leave() {
    final now = _ui.selectedLayerIds;
    if (now.length != _picked.length ||
        !now.containsAll(_picked) ||
        _ui.model.byId(widget.layer.internallayerId) == null) {
      widget.close();
    }
  }

  void _toggle(String action) {
    final entry = _ui.model.byId(widget.layer.internallayerId);
    if (entry == null) return;
    final id = widget.layer.internallayerId.toString();
    final every = widget.foldRows(entry, everyFoldPath);
    final (:actions, :hidden) = widget.shown.value;
    final own = {
      for (final row in _rowsFor(id, entry, every, action)) foldRowPath(id, row)
    };
    final (seen, _) = _rowsOf(id, entry, widget.shown.value);
    final all = action == 'reveal.animated';
    final rest = [...actions.where((a) => a != action)];
    final _Shown next;
    if (all && actions.contains(action)) {
      next = (actions: rest, hidden: const {});
    } else if (actions.contains(action) ||
        (!all && seen.any((row) => own.contains(row.path)))) {
      next = (actions: rest, hidden: {...hidden, ...own});
    } else {
      final back = own.isNotEmpty && hidden.containsAll(own);
      final shown = (actions: actions, hidden: hidden.difference(own));
      final covered = back &&
          _rowsOf(id, entry, shown).$1.where((r) => own.contains(r.path)).length ==
              own.length;
      next = covered
          ? shown
          : (actions: [...actions, action], hidden: shown.hidden);
    }
    final (rows, missing) = _rowsOf(id, entry, next);
    rows.isEmpty && !missing ? widget.close() : widget.shown.value = next;
  }

  Iterable<LayerFoldRow> _rowsFor(String id, BridgeLayerEntry entry,
          List<LayerFoldRow> every, String action) =>
      switch (action) {
        'reveal.animated' => every.where(_keyed),
        'reveal.effects' => every.where((row) =>
            _keyed(row) && isUnderPath(effectsPath(id), foldRowPath(id, row))),
        'reveal.masks' => every
            .where((r) => r is FoldMaskValueRow && r.value == MaskValue.path),
        _ => _named(id, entry, action),
      };

  (List<_MenuRow>, bool) _rowsOf(
      String id, BridgeLayerEntry entry, _Shown shown) {
    final every = widget.foldRows(entry, everyFoldPath);
    final headings = _headingsOf(id, every);
    final out = <String, _MenuRow>{};
    var missing = false;
    for (final action in shown.actions) {
      final rows = _rowsFor(id, entry, every, action);
      if (rows.isEmpty) missing = true;
      for (final row in rows) {
        final path = foldRowPath(id, row);
        if (shown.hidden.contains(path)) continue;
        out.putIfAbsent(
            path, () => (path: path, heading: headings[path], row: row));
      }
    }
    return ([...out.values], missing);
  }

  static bool _keyed(LayerFoldRow row) =>
      foldRowRevealed(row, RevealFilter.keyframed);

  Iterable<LayerFoldRow> _named(
      String id, BridgeLayerEntry entry, String action) {
    final open = widget.paths(id, entry, action).toSet();
    return open.isEmpty
        ? const []
        : widget.foldRows(entry, open).whereType<FoldTransformRow>();
  }

  static Map<String, String> _headingsOf(String id, List<LayerFoldRow> rows) {
    final out = <String, String>{};
    final above = <({int depth, String? label})>[];
    for (final row in rows) {
      while (above.isNotEmpty && above.last.depth >= row.depth) {
        above.removeLast();
      }
      if (above.lastOrNull?.label case final label?) {
        out[foldRowPath(id, row)] = label;
      }
      final label = switch (row) {
        FoldGroupRow(:final label) => label,
        FoldMaskRow(:final mask) => mask.name,
        FoldShapeRow(:final item) => item.name,
        FoldShapeModifierRow(:final modifier) => modifier.name,
        FoldShapeGroupRow(:final group) => group.name,
        FoldStrokeRow(:final stroke) => stroke.name,
        FoldPuppetPinRow(:final pin) => pin.name,
        _ => null,
      };
      above.add((depth: row.depth, label: label));
    }
    return out;
  }

  static int _cellsOf(LayerFoldRow row) =>
      row is FoldTransformRow ? _cells(row.group) : 2;

  static int _cells(TransformGroup group) =>
      group.colour || (group.isLinked && group.axes.length < 3)
          ? 1
          : group.axes.length;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: _shows,
        builder: (context, _) {
          final entry = _ui.model.byId(widget.layer.internallayerId);
          if (entry == null) return const SizedBox.shrink();
          final t = ThemeScope.of(context).theme;
          final id = widget.layer.internallayerId.toString();
          final (rows, missing) = _rowsOf(id, entry, widget.shown.value);
          final cells = rows.map((r) => _cellsOf(r.row)).fold(0, math.max);
          final values =
              math.max(0.0, cells * transformCellWidth + (cells - 1) * _cellGap);
          final start = math.max(0, entry.info.inFrame);
          final end = math.min(_ui.model.durationFrames, entry.info.outFrame);
          return _Rooms(
            width: _nameWidth + values + outlineRowTrailing,
            head: Padding(
              padding: const EdgeInsets.only(bottom: 4),
              child: FxTimeStrip(
                spanStart: start,
                spanFrames: math.max(1, end - start),
                keys: [for (final each in rows) ...laneKeysOf(each.row)],
              ),
            ),
            children: {
              if (_picked.length > 1)
                'count': Padding(
                  key: const ValueKey<String>('property-menu-count'),
                  padding: const EdgeInsetsDirectional.fromSTEB(8, 6, 8, 2),
                  child: Text(l10n.propertyMenuLayers(_picked.length),
                      style: t.small.copyWith(color: t.textMuted)),
                ),
              for (final (i, each) in rows.indexed) ...{
                if (each.heading case final heading?
                    when i == 0
                        ? each.row is! FoldTransformRow
                        : rows[i - 1].heading != heading)
                  '${each.path}#': Padding(
                    padding: const EdgeInsetsDirectional.fromSTEB(8, 6, 8, 2),
                    child: Text(
                      t.kickerCase(heading),
                      style: t.kicker,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                  ),
                each.path: _row(each, entry, values),
              },
              if (missing || rows.isEmpty)
                'nothing': Padding(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                  child: Text(l10n.propertyMenuEmpty,
                      style: t.body.copyWith(color: t.textMuted)),
                ),
            },
          );
        },
      );

  Widget _row(_MenuRow each, BridgeLayerEntry entry, double values) {
    final row = FoldRow(
      key: ValueKey<String>('property-menu-${each.path}'),
      comp: widget.comp,
      layer: _layer,
      row: each.row,
      valueColumn: ValueColumn(values, 0),
      timingsColumn: const ValueColumn(0, 0),
      baseIndent: -(each.row.depth - 1) * 12.0,
      path: each.path,
      selectedProperties: const [],
      graphColours: const {},
      onSelectProperty: _ui.touchProperty,
      onEditProperty: _ui.touchProperty,
      playheadFrame: _ui.playheadFrame.value,
      onSeek: (frame) => _ui.playheadFrame.value = frame,
      onToggle: (_) {},
      onChanged: _ui.model.refresh,
      locked: entry.info.switches.locked,
    );
    return _layer is LayerMirror
        ? ValueEditScope(run: mirrorEdit, child: row)
        : row;
  }
}

typedef _Room = ({double width, Widget child, bool leaving});

class _Rooms extends StatefulWidget {
  final double width;
  final Widget head;
  final Map<String, Widget> children;

  const _Rooms(
      {required this.width, required this.head, required this.children});

  @override
  State<_Rooms> createState() => _RoomsState();
}

class _RoomsState extends State<_Rooms> {
  late Map<String, _Room> _rooms;
  late final Set<String> _first;

  Map<String, _Room> _asked() => {
        for (final MapEntry(:key, :value) in widget.children.entries)
          key: (width: widget.width, child: value, leaving: false),
      };

  @override
  void initState() {
    super.initState();
    _rooms = _asked();
    _first = {..._rooms.keys};
  }

  @override
  void didUpdateWidget(_Rooms old) {
    super.didUpdateWidget(old);
    final asked = _asked();
    if (ThemeScope.of(context).motion.makeRoom.isStill) {
      _rooms = asked;
      return;
    }
    final order = [...asked.keys];
    String? before;
    for (final MapEntry(:key, :value) in _rooms.entries) {
      if (!asked.containsKey(key)) {
        order.insert(before == null ? 0 : order.indexOf(before) + 1, key);
        asked[key] = (width: value.width, child: value.child, leaving: true);
      }
      before = key;
    }
    _rooms = {for (final key in order) key: asked[key]!};
  }

  @override
  Widget build(BuildContext context) {
    final spec = ThemeScope.of(context).motion.makeRoom;
    return TweenAnimationBuilder<double>(
      tween: Tween(end: widget.width),
      duration: spec.duration,
      curve: spec.curve,
      builder: (context, width, _) => FloatSurface(
        width: width,
        child: LayoutBuilder(
          builder: (context, box) => Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              widget.head,
              for (final MapEntry(:key, value: room) in _rooms.entries)
                _RoomFor(
                  key: ValueKey<String>('room-$key'),
                  spec: spec,
                  width: box.maxWidth + room.width - width,
                  arrives: !_first.contains(key),
                  leaving: room.leaving,
                  onGone: () => setState(() {
                    _rooms.remove(key);
                    _first.remove(key);
                  }),
                  child: room.child,
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _RoomFor extends StatefulWidget {
  final MotionSpec spec;
  final double width;
  final bool arrives;
  final bool leaving;
  final VoidCallback onGone;
  final Widget child;

  const _RoomFor({
    super.key,
    required this.spec,
    required this.width,
    required this.arrives,
    required this.leaving,
    required this.onGone,
    required this.child,
  });

  @override
  State<_RoomFor> createState() => _RoomForState();
}

class _RoomForState extends State<_RoomFor>
    with SingleTickerProviderStateMixin {
  late final AnimationController _run = AnimationController(
    vsync: this,
    duration: widget.spec.duration,
    reverseDuration: widget.spec.exit.duration,
    value: widget.arrives && !widget.spec.isStill ? 0 : 1,
  );
  late final Animation<double> _open = CurvedAnimation(
      parent: _run, curve: widget.spec.curve, reverseCurve: Curves.easeIn);

  @override
  void initState() {
    super.initState();
    _run.addStatusListener((status) {
      if (status == AnimationStatus.dismissed && widget.leaving) {
        widget.onGone();
      }
    });
    _run.forward();
  }

  @override
  void didUpdateWidget(_RoomFor old) {
    super.didUpdateWidget(old);
    if (old.leaving == widget.leaving) return;
    widget.leaving ? _run.reverse() : _run.forward();
  }

  @override
  void dispose() {
    _run.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
        animation: _open,
        child: OverflowBox(
          alignment: AlignmentDirectional.topStart,
          fit: OverflowBoxFit.deferToChild,
          minWidth: widget.width,
          maxWidth: widget.width,
          child: IgnorePointer(ignoring: widget.leaving, child: widget.child),
        ),
        builder: (context, child) => ClipRect(
          clipBehavior: _run.isCompleted ? Clip.none : Clip.hardEdge,
          child: Align(
            alignment: AlignmentDirectional.topStart,
            heightFactor: math.max(0, _open.value),
            child: Opacity(opacity: _run.value, child: child),
          ),
        ),
      );
}
