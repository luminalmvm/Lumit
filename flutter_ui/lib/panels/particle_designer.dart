library;

import 'dart:async';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show setEquals;
import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart' show BridgeColourRgba;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/particle_design.dart';
import 'package:lumit_flutter/src/rust/api/particle_wires.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../shell/dialog_frame.dart';
import '../shell/over_budget_window.dart';
import '../state/effect_target.dart';
import '../state/file_dialogs.dart';
import '../state/preview_throttle.dart';
import '../state/workspace.dart' show writeWhole;
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import '../widgets/curve_editor.dart';
import '../widgets/escape_ladder.dart';
import 'effect_controls_panel_frb.dart' show effectRowsFor;
import 'effect_param_row_frb.dart'
    show
        cachedListParameterGroups,
        cachedListParameters,
        curvePointsOf,
        disabledParams,
        curveValue,
        EffectStackEditor,
        scalarValueAt;
import 'gradient_ramp.dart';
import 'gradient_stops_popover.dart' show rampMixing;
import 'keyframe_controls_frb.dart' show RowPlayhead, scalarWithValueAt;
import 'particle_count_line_frb.dart';
import 'particulate_systems.dart';
import 'preset_save.dart' show askPresetName, presetPathFor;
import 'shader_editor.dart' show InstanceHome;
import 'viewer_gizmo.dart' show LayerBox;
import 'viewer_particle_wires.dart'
    show ParticleWiresHost, ViewerParticleWires, stagedParticleWires;
import 'viewer_stage.dart' show compLayerBoxes;
import 'timeline_extras_frb.dart' show Segment, SegmentOption, showMenuAt;
import 'package:lumit_flutter/state/group_clock.dart';

part 'particle_designer_library.dart';
part 'particle_designer_preview.dart';
part 'particle_designer_side.dart';

typedef _Values = Map<UuidValue, Map<String, BridgeEffectValue>>;
typedef _Links = Map<UuidValue, Set<String>>;
typedef _Step = ({
  _Values values,
  _Links linked,
  List<BridgeEffectInstance>? stack,
});

const Size particleDesignerSize = Size(1320, 820);
const Size _minSize = Size(1000, 640);
const double _leftWidth = 236;
const double _rightWidth = 392;
const Duration _loop = Duration(seconds: 3);

Future<bool> showParticleDesigner({
  required BuildContext context,
  required InstanceHome home,
  required LayerReference layer,
  required CompositionReference comp,
  required UuidValue head,
  required UuidValue system,
  required int frame,
}) async {
  final app = Provider.of<LumitState>(context, listen: false);
  final ui = Provider.of<LumitUiState>(context, listen: false);
  final project = app.project;
  var landed = false;
  bool? used;
  project?.beginUndoGroup();
  try {
    used = await showLumitModal<bool>(
      context: context,
      id: 'particle-designer',
      initialSize: particleDesignerSize,
      minSize: _minSize,
      builder: (close) => ChangeNotifierProvider.value(
        value: app,
        child: ChangeNotifierProvider.value(
          value: ui,
          child: ParticleDesigner(
            layer: layer,
            comp: onClock(comp, layer),
            head: head,
            system: system,
            frame: frame,
            draw: home.draw,
            onLanded: () => landed = true,
            onClose: close,
          ),
        ),
      ),
    );
  } finally {
    used == true ? project?.endUndoGroup() : project?.abandonUndoGroup();
  }
  if (used == true) return true;
  if (landed) {
    app.notifyDocumentChanged();
  } else {
    home.draw?.call(home.read());
  }
  return false;
}

enum _Tab { emitter, particle, motion, look, camera, lens }

String _tabName(_Tab tab) => switch (tab) {
      _Tab.emitter => l10n.particleTabEmitter,
      _Tab.particle => l10n.particleTabParticle,
      _Tab.motion => l10n.particleTabMotion,
      _Tab.look => l10n.particleTabLook,
      _Tab.camera => l10n.particleTabCamera,
      _Tab.lens => l10n.particleTabLens,
    };

class ParticleDesigner extends StatefulWidget {
  final LayerReference layer;
  final CompositionReference comp;
  final UuidValue head;
  final UuidValue system;
  final int frame;
  final void Function(List<BridgeEffectInstance> staged)? draw;
  final VoidCallback onLanded;
  final void Function(bool? used) onClose;

  const ParticleDesigner({
    super.key,
    required this.layer,
    required this.comp,
    required this.head,
    required this.system,
    required this.frame,
    this.draw,
    required this.onLanded,
    required this.onClose,
  });

  @override
  State<ParticleDesigner> createState() => _ParticleDesignerState();
}

class _ParticleDesignerState extends State<ParticleDesigner>
    with SingleTickerProviderStateMixin {
  List<BridgeEffectInstanceInfo> _systems = const [];
  _Values _doc = {};
  _Values _values = {};
  _Links _docLinked = {};
  _Links _linked = {};
  List<BridgeEffectInstance>? _before;
  late UuidValue _system = widget.system;
  _Tab _tab = _Tab.emitter;
  final Set<_Tab> _locked = {};

  _Step? _wireBefore;
  List<_Step> _undo = [];
  List<_Step> _redo = [];
  String? _coalesce;
  DateTime _coalesceAt = DateTime.now();

  _Values? _other;
  _Links _otherLinked = {};
  List<_Step> _otherUndo = [];
  List<_Step> _otherRedo = [];
  bool _onB = false;

  final PreviewThrottle _viewer = PreviewThrottle();

  ui.Image? _image;
  ui.Image? _otherImage;
  BridgeRenderedFrame? _still;
  double _amount = 1;
  bool _busy = false;
  bool _dirty = false;
  int _edge = 0;
  Size _comp = const Size(1920, 1080);
  double _fps = 30;
  late final int _start = widget.frame;
  int _length = 90;
  late int _frame = widget.frame;
  late final ValueNotifier<int> _rowFrame = ValueNotifier(widget.frame);
  bool _playing = false;
  bool _solo = false;
  bool _dragging = false;
  bool _dropped = false;
  late final Ticker _ticker = createTicker(_tick);
  bool _overShown = false;
  double _split = 0.5;
  int _otherAt = -1;
  int _asked = 0;
  int _playFrom = 0;
  List<Map<String, BridgeEffectValue>>? _variants;
  List<ui.Image?>? _tiles;
  int _seed = 1;
  int _tileRun = 0;
  LayerBox? _box;
  int _boxAt = -1;
  int _layerLabel = 0;
  BridgeParticleWires? _wires;
  late final VoidCallback _escape;
  final FocusNode _keys = FocusNode(debugLabel: 'particle-designer');

  List<BridgeParticlePreset> _presets = const [];
  final Map<String, ui.Image?> _pictures = {};
  final Set<String> _openShelves = {};
  final Set<String> _openGroups = {};

  late UuidValue _head = widget.head;

  void _redraw(VoidCallback fn) => setState(fn);

  @override
  void initState() {
    super.initState();
    _read();
    _readComp();
    unawaited(_readLibrary());
    _escape = EscapeLadder.register(EscapeRung.popup, () {
      if (_dragging) {
        _dropDrag();
        return true;
      }
      if (_tiles == null) return false;
      _closeTiles();
      return true;
    });
  }

  void _dropDrag() {
    _dropped = true;
    if (_wireBefore != null) return _cancelWire();
    _putBack();
  }

  void _dragOver(PointerEvent _) => scheduleMicrotask(() => _dropped = false);

  @override
  void dispose() {
    _escape();
    _keys.dispose();
    _ticker.dispose();
    _rowFrame.dispose();
    _image?.dispose();
    _otherImage?.dispose();
    for (final tile in _tiles ?? const <ui.Image?>[]) {
      tile?.dispose();
    }
    for (final picture in _pictures.values) {
      picture?.dispose();
    }
    _viewer.cancel();
    scheduleMicrotask(() => stagedParticleWires.value = const {});
    super.dispose();
  }

  void _read() {
    final stack = [for (final h in widget.layer.getEffects()) h.getInfo()];
    final held = {for (final s in _systems) s.id};
    final anchor = stack.where((e) => e.id == _head).firstOrNull ??
        stack.where((e) => held.contains(e.id)).firstOrNull;
    if (anchor != null) _head = anchor.partOf ?? anchor.id;
    final systems = [
      for (final e in stack)
        if (e.id == _head || e.partOf == _head) e,
    ];
    final doc = <UuidValue, Map<String, BridgeEffectValue>>{
      for (final s in systems) s.id: {for (final v in s.values) v.id: v.value},
    };
    _systems = systems;
    _doc = doc;
    _values = _copy(doc);
    _docLinked = {for (final s in systems) s.id: s.linkedPairs.toSet()};
    _linked = _links(_docLinked);
    if (!doc.containsKey(_system)) _system = _head;
  }

  _Values _copy(_Values from) => {
        for (final e in from.entries) e.key: Map.of(e.value),
      };

  _Links _links(_Links from) => {
        for (final e in from.entries) e.key: Set.of(e.value),
      };

  _Step _now({List<BridgeEffectInstance>? stack}) =>
      (values: _copy(_values), linked: _links(_linked), stack: stack);

  void _push(_Step step) {
    _undo.add(step);
    _redo.clear();
    if (_undo.length > 200) _undo.removeAt(0);
  }

  void _refresh() {
    final infos = {
      for (final h in _stack())
        if (_doc.containsKey(h.id())) h.id(): h.getInfo(),
    };
    _systems = [for (final s in _systems) infos[s.id] ?? s];
  }

  bool _differs(_Values values) {
    for (final e in _linked.entries) {
      final doc = _docLinked[e.key];
      if (doc != null && !setEquals(doc, e.value)) return true;
    }
    for (final e in values.entries) {
      final doc = _doc[e.key];
      if (doc == null) continue;
      for (final v in e.value.entries) {
        if (doc[v.key] != v.value) return true;
      }
    }
    return false;
  }

  List<BridgeEffectInstance> _stack([_Values? values]) {
    final want = values ?? _values;
    final stack = widget.layer.getEffects();
    for (final h in stack) {
      final mine = want[h.id()];
      if (mine == null) continue;
      final doc = _doc[h.id()] ?? const {};
      for (final v in mine.entries) {
        if (doc[v.key] == v.value) continue;
        try {
          h.setValue(id: v.key, value: v.value);
        } catch (_) {}
      }
      final linked = _linked[h.id()];
      final was = _docLinked[h.id()];
      if (linked == null || was == null) continue;
      for (final stem in {...linked, ...was}) {
        if (linked.contains(stem) == was.contains(stem)) continue;
        h.setPairLinked(stem: stem, linked: linked.contains(stem));
      }
    }
    return stack;
  }

  BridgeEffectInstanceInfo? get _info =>
      _systems.where((s) => s.id == _system).firstOrNull;

  void _edit(void Function() fn, {String? coalesce, bool joined = false}) {
    if (_dropped) return;
    _closeTiles();
    final now = DateTime.now();
    if (!joined &&
        (coalesce == null ||
            coalesce != _coalesce ||
            now.difference(_coalesceAt) > const Duration(seconds: 1))) {
      _push(_now());
    }
    _coalesce = coalesce;
    _coalesceAt = now;
    setState(fn);
    _changed();
  }

  void _set(UuidValue system, String param, BridgeEffectValue value,
      {bool live = false}) {
    if (!_dragging && _values[system]?[param] == value) return;
    if (live) EffectStackEditor.onAbandon = _putBack;
    _edit(() {
      _dragging = live;
      _values[system]?[param] = value;
    }, coalesce: '$system/$param', joined: _joins(system));
  }

  bool _joins(UuidValue system) =>
      _dragging && (_coalesce?.startsWith('$system/') ?? false);

  void _putBack() {
    if (!mounted || !_dragging) return;
    setState(() {
      _dragging = false;
      _coalesce = null;
      if (_undo.isEmpty) return;
      final before = _undo.removeLast();
      _values = before.values;
      _linked = before.linked;
    });
    _changed();
  }

  void _changed() {
    _requestPreview();
    final draw = widget.draw;
    if (draw != null) {
      _viewer.request(() {
        draw(_stack());
        _stageWires();
      });
    }
  }

  void _stageWires() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final picked = ui.pickedEffects.value;
    final layer = widget.layer.internallayerId;
    final owner = widget.layer.graphTarget.path;
    final frame = ui.playheadFrame.value;
    final wires = <String, BridgeParticleWires>{};
    for (final s in _systems) {
      if (picked.layer != owner || !picked.effects.contains(s.id)) continue;
      try {
        final w = widget.layer
            .getParticleWires(effect: s.id, atFrame: frame, staged: _stack());
        if (w != null) wires['$layer/${s.id}'] = w;
      } catch (_) {}
    }
    stagedParticleWires.value = wires;
  }

  void _step(List<_Step> from, List<_Step> to) {
    if (from.isEmpty) return;
    _closeTiles();
    final step = from.removeLast();
    _coalesce = null;
    final stack = step.stack;
    if (stack == null) {
      to.add(_now());
      setState(() {
        _values = _copy(step.values);
        _linked = _links(step.linked);
      });
      _refresh();
      _changed();
      return;
    }
    _commit();
    final current = [for (final s in _systems) s.id];
    to.add(_now(stack: _group()));
    try {
      widget.layer.restoreSystems(current: current, systems: stack);
    } catch (_) {}
    _standOnEmitter();
    widget.onLanded();
    _reread();
  }

  List<BridgeEffectInstance> _group() {
    final ids = {for (final s in _systems) s.id};
    return [
      for (final h in widget.layer.getEffects())
        if (ids.contains(h.id())) h,
    ];
  }

  void _standOnEmitter() {
    try {
      if (widget.layer.standOnEmitter(atFrame: _start)) widget.onLanded();
    } catch (_) {}
  }

  void _commit() {
    if (!_differs(_values)) return;
    try {
      widget.layer.setEffects(effects: _stack());
      widget.onLanded();
    } catch (_) {}
    _read();
  }

  void _beforeChange() {
    _closeTiles();
    _commit();
    _before = _group();
  }

  void _afterChange() {
    final before = _before;
    _before = null;
    if (before != null) _push(_now(stack: before));
    widget.onLanded();
    _reread();
  }

  void _structural(void Function() op) {
    _beforeChange();
    try {
      op();
    } catch (_) {}
    _afterChange();
  }

  void _reread() {
    setState(() {
      _read();
      _other = null;
      _onB = false;
      _otherAt = -1;
    });
    _changed();
  }

  BridgeEffectInstance? _handle(UuidValue id) {
    for (final h in _stack()) {
      if (h.id() == id) return h;
    }
    return null;
  }

  void _togglePair(UuidValue system, String stem) {
    final on = _linked[system]?.contains(stem) ?? false;
    _edit(() {
      final linked = _linked[system];
      if (linked == null) return;
      on ? linked.remove(stem) : linked.add(stem);
    });
    _refresh();
  }

  void _swapColours(UuidValue system, String first) {
    final h = _handle(system);
    if (h == null) return;
    try {
      h.swapColours(id: first);
    } catch (_) {
      return;
    }
    final swapped = {for (final v in h.getInfo().values) v.id: v.value};
    _edit(() => _values[system] = swapped);
  }

  void _close(bool? used) {
    _viewer.cancel();
    _ticker.stop();
    widget.onClose(used);
  }

  void _use() {
    _commit();
    _close(true);
  }

  void _flip(bool toB) {
    final other = _other;
    if (other == null || toB == _onB) return;
    _closeTiles();
    _coalesce = null;
    setState(() {
      _other = _copy(_values);
      _values = other;
      final linked = _linked, undo = _undo, redo = _redo;
      _linked = _otherLinked;
      _undo = _otherUndo;
      _redo = _otherRedo;
      _otherLinked = linked;
      _otherUndo = undo;
      _otherRedo = redo;
      _onB = toB;
      final shown = _image, kept = _otherImage;
      if (shown != null && kept != null) {
        _image = kept;
        _otherImage = shown;
      } else {
        _otherAt = -1;
      }
    });
    _changed();
  }

  void _setCompare(bool on) {
    setState(() {
      _other = on ? _copy(_values) : null;
      _otherLinked = _links(_linked);
      _otherUndo = [..._undo];
      _otherRedo = [..._redo];
      _onB = on;
      _otherAt = -1;
    });
    _changed();
  }

  KeyEventResult _key(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent) return KeyEventResult.ignored;
    if (typingInField) {
      return KeyEventResult.ignored;
    }
    final keys = HardwareKeyboard.instance;
    final ctrl = keys.isControlPressed || keys.isMetaPressed;
    final k = event.logicalKey;
    if (ctrl && k == LogicalKeyboardKey.keyZ) {
      keys.isShiftPressed ? _step(_redo, _undo) : _step(_undo, _redo);
      return KeyEventResult.handled;
    }
    if (ctrl && k == LogicalKeyboardKey.keyY) {
      _step(_redo, _undo);
      return KeyEventResult.handled;
    }
    if (k == LogicalKeyboardKey.space) {
      _setPlaying(!_playing);
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final head = _systems.where((s) => s.id == _head).firstOrNull;
    return Focus(
      focusNode: _keys,
      autofocus: true,
      onKeyEvent: _key,
      child: Listener(
        onPointerDown: (_) {
          if (!_keys.hasFocus) _keys.requestFocus();
        },
        onPointerUp: _dragOver,
        onPointerCancel: _dragOver,
        child: DialogFrame(
          children: [
            dialogTitleBar(t,
                title: l10n.particleDesignerTitle,
                subject: head?.customName ?? '',
                onClose: () => _close(null),
                keyPrefix: 'particle-designer'),
            Expanded(
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  SizedBox(width: _leftWidth, child: _leftPane(t)),
                  Container(width: 1, color: t.hairline),
                  Expanded(child: _middle(t)),
                  Container(width: 1, color: t.hairline),
                  SizedBox(
                      width: _rightWidth,
                      child: RowPlayhead(
                          frame: _rowFrame, child: _tabsPane(t))),
                ],
              ),
            ),
            dialogFooter(
              t,
              keyPrefix: 'particle-designer',
              leading: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  dialogPlainAction(t,
                      key: const ValueKey('particle-designer-import'),
                      label: l10n.particleImport,
                      onPressed: _import),
                  const SizedBox(width: dialogFooterGap),
                  dialogPlainAction(t,
                      key: const ValueKey('particle-designer-export'),
                      label: l10n.particleExport,
                      onPressed: _export),
                ],
              ),
              actions: [
                dialogPlainAction(t,
                    key: const ValueKey('particle-designer-cancel'),
                    label: l10n.cancel,
                    onPressed: () => _close(null)),
                dialogPlainAction(t,
                    key: const ValueKey('particle-designer-save'),
                    label: l10n.save,
                    onPressed: _save),
                dialogFilledAction(t,
                    key: const ValueKey('particle-designer-use'),
                    label: l10n.particleUse,
                    onPressed: _use),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _leftPane(LumitTheme t) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(6, 6, 6, 6),
            child: _systems.isEmpty
                ? const SizedBox.shrink()
                : ParticulateSystems(
                    key: const ValueKey('particle-designer-systems'),
                    systems: _systems,
                    selected: _system,
                    layer: widget.layer,
                    atFrame: () => _start,
                    onSelect: (id) {
                      _closeTiles();
                      setState(() {
                        _system = id;
                        _readWires();
                      });
                    },
                    onBeforeChange: _beforeChange,
                    onChanged: _afterChange,
                  ),
          ),
          Container(height: 1, color: t.hairline),
          Expanded(child: _libraryPane(t)),
        ],
      );
}
