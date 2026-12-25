import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect_presets.dart'
    show listPresetsFor;
import 'package:lumit_flutter/src/rust/api/graph.dart'
    show BridgeGraphNode, BridgeNodeRef;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/particle_systems.dart';
import 'package:uuid/uuid.dart';

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../widgets/controls.dart';
import 'effect_param_row_frb.dart' show effectLabelOf;
import 'fx_section.dart';
import 'timeline_extras_frb.dart' show DoubleTap, showMenuAt;

const particulateMostSystems = 8;

String systemName(BridgeEffectInstanceInfo system, int index) =>
    system.customName ?? l10n.particulateSystemNumbered(index + 1);

class ParticulateSystems extends StatefulWidget {
  final List<BridgeEffectInstanceInfo> systems;
  final UuidValue selected;
  final LayerReference layer;
  final int Function() atFrame;
  final ValueChanged<UuidValue> onSelect;
  final VoidCallback onChanged;
  final ValueChanged<UuidValue>? onDesign;
  final VoidCallback? onBeforeChange;

  const ParticulateSystems({
    super.key,
    required this.systems,
    required this.selected,
    required this.layer,
    required this.atFrame,
    required this.onSelect,
    required this.onChanged,
    this.onDesign,
    this.onBeforeChange,
  });

  @override
  State<ParticulateSystems> createState() => _ParticulateSystemsState();
}

class _ParticulateSystemsState extends State<ParticulateSystems> {
  UuidValue? _renaming;
  final _taps = <UuidValue, DoubleTap>{};

  UuidValue get _head => widget.systems.first.id;

  void _run(void Function() edit) {
    widget.onBeforeChange?.call();
    try {
      edit();
    } catch (_) {}
    widget.onChanged();
  }

  BridgeEffectInstance? _handle(UuidValue id) {
    for (final e in widget.layer.getEffects()) {
      if (e.id() == id) return e;
    }
    return null;
  }

  void _rename(BridgeEffectInstanceInfo system, String name) {
    setState(() => _renaming = null);
    widget.onBeforeChange?.call();
    final stack = widget.layer.getEffects();
    for (final e in stack) {
      if (e.id() != system.id) continue;
      e.setCustomName(name: name);
      _run(() => widget.layer.setEffects(effects: stack));
      return;
    }
  }

  void _add(BuildContext context) {
    final saved = listPresetsFor(name: 'particulate');
    void add(String? text) => _run(() => widget.layer
        .addSystems(head: _head, text: text, atFrame: widget.atFrame()));
    showMenuAt<void>(
      context: context,
      position: (context.findRenderObject() as RenderBox?)
              ?.localToGlobal(Offset.zero) ??
          Offset.zero,
      rows: (close) => [
        MenuRow(
          key: const ValueKey('fx-system-new'),
          onPressed: () {
            close(null);
            add(null);
          },
          child: Text(l10n.particulateNewSystem),
        ),
        if (saved.isNotEmpty)
          SubmenuRow(
            key: const ValueKey('fx-system-presets'),
            closeParent: () => close(null),
            submenu: (dismiss) => FloatSurface(
              width: 210,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final (i, preset) in saved.indexed)
                    MenuRow(
                      key: ValueKey<String>('fx-system-preset-$i'),
                      onPressed: () async {
                        dismiss();
                        close(null);
                        add(await readEffectPreset(path: preset.path));
                      },
                      child: Text(preset.name),
                    ),
                ],
              ),
            ),
            child: Text(l10n.effectPresets),
          ),
      ],
    );
  }

  Widget _button(BuildContext context, String mark, String tip, String key,
      VoidCallback? onPressed) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
      message: tip,
      child: HouseButton(
        key: ValueKey<String>(key),
        small: true,
        frameless: true,
        padding: const EdgeInsets.all(1),
        onPressed: onPressed,
        child: glyph.LumitIcon(mark,
            size: iconSize,
            colour: onPressed == null ? t.textMuted : t.textSecondary),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final systems = widget.systems;
    final full = systems.length >= particulateMostSystems;
    final picked = ValueNotifier(
        FxSelection(layer: 'systems', effects: [widget.selected]));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          height: fxRowHeight(t),
          child: Row(
            children: [
              const SizedBox(width: fxKeyColumnWidth + 4),
              Expanded(
                child: Text(t.propertyCase(l10n.particulateSystems),
                    style: t.body, overflow: TextOverflow.ellipsis),
              ),
              Builder(
                builder: (button) => _button(
                    button,
                    LumitIcons.addEffect,
                    l10n.particulateAddSystem,
                    'fx-system-add',
                    full ? null : () => _add(button)),
              ),
            ],
          ),
        ),
        for (final (i, s) in systems.indexed)
          FxSection(
            key: ValueKey<String>('fx-system-${s.id}'),
            inList: true,
            title: systemName(s, i),
            open: false,
            onToggle: () {},
            rows: const [],
            enabled: s.enabled,
            leading: fxEnableSwitch(
              id: 'system-${s.id}',
              on: s.enabled,
              onChanged: (on) => _run(() {
                final e = _handle(s.id);
                if (e != null) {
                  widget.layer.setEffectEnabled(effect: e, enabled: on);
                }
              }),
            ),
            pick: FxPick(selection: picked, layer: 'systems', effect: s.id),
            onSelect: () {
              widget.onSelect(s.id);
              if (_taps.putIfAbsent(s.id, DoubleTap.new).tap()) {
                setState(() => _renaming = s.id);
              }
            },
            renaming: _renaming == s.id,
            onRenamed: (name) => _rename(s, name),
            onRenameCancelled: () => setState(() => _renaming = null),
            dragKey: 'system:${s.id}',
            onDropped: (from, after) {
              if (!from.startsWith('system:')) return;
              final id = from.substring('system:'.length);
              final it = systems.indexWhere((e) => '${e.id}' == id);
              if (it < 0) return;
              final slot = i + (after ? 1 : 0);
              final to = slot > it ? slot - 1 : slot;
              _run(() => widget.layer
                  .moveSystem(effect: systems[it].id, to: to));
            },
            onContextMenu: (at) => showMenuAt<void>(
              context: context,
              position: at,
              rows: (close) => [
                if (widget.onDesign case final design?)
                  MenuRow(
                    key: ValueKey<String>('fx-system-design-${s.id}'),
                    onPressed: () {
                      close(null);
                      design(s.id);
                    },
                    child: Text(l10n.particleDesignerOpen),
                  ),
                MenuRow(
                  key: ValueKey<String>('fx-system-rename-${s.id}'),
                  onPressed: () {
                    close(null);
                    setState(() => _renaming = s.id);
                  },
                  child: Text(l10n.rename),
                ),
                MenuRow(
                  key: ValueKey<String>('fx-system-duplicate-${s.id}'),
                  enabled: !full,
                  onPressed: () {
                    close(null);
                    _run(() => widget.layer.duplicateSystem(effect: s.id));
                  },
                  child: Text(l10n.menuDuplicate),
                ),
                MenuRow(
                  key: ValueKey<String>('fx-system-delete-${s.id}'),
                  enabled: systems.length > 1,
                  onPressed: () {
                    close(null);
                    _run(() => widget.layer.removeSystem(effect: s.id));
                  },
                  child: Text(l10n.delete),
                ),
              ],
            ),
            hoverActions: [
              if (systems.length > 1)
                _button(context, LumitIcons.close, l10n.tipRemove,
                    'fx-system-remove-${s.id}',
                    () => _run(() => widget.layer.removeSystem(effect: s.id))),
            ],
          ),
      ],
    );
  }
}

final Set<String> particulateShared = particulateSharedRows().toSet();
final Set<String> particulateAir = particulateAirRows().toSet();

String _systemPath(String head, String? own, int index) =>
    '$head › ${own ?? l10n.particulateSystemNumbered(index + 1)}';

String effectShownName(
    BridgeEffectInstanceInfo fx, List<BridgeEffectInstanceInfo> stack) {
  final own = fx.customName ?? effectLabelOf(fx.name);
  final head = stack.where((e) => e.id == fx.partOf).firstOrNull;
  if (head == null) return own;
  final at = stack.where((e) => e.partOf == head.id).toList().indexOf(fx);
  return _systemPath(
      head.customName ?? effectLabelOf(head.name), fx.customName, at + 1);
}

String? graphSystemTitle(BridgeGraphNode node, List<BridgeGraphNode> nodes) {
  final of = node.partOf;
  if (of == null) return null;
  final head = nodes
      .where((n) => n.node == BridgeNodeRef.effect(of))
      .firstOrNull;
  if (head == null) return null;
  final at = nodes.where((n) => n.partOf == of).toList().indexOf(node);
  return _systemPath(
      head.customName ?? engineLabel(head.label), node.customName, at + 1);
}
