import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../shell/theme_name_dialog.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../state/comp_time.dart';
import '../state/ui_state.dart';
import 'fx_key_strip.dart';
import 'fx_section.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'animation_lanes.dart';
import 'artwork_edit_target.dart' show artworkClipIdOf;
import 'graph_channels.dart';
import 'graph_maths.dart' show rowKeysOf;
import 'graph_edits.dart';
import 'keyframe_controls_frb.dart';
import 'timeline_extras_frb.dart' show showMenuAt;
import 'timeline_disclosure.dart';
import '../state/timeline_columns.dart' show ValueColumn;

bool changeLanes(LumitUiState ui, String path,
    void Function(List<BridgeAnimationLane>, GraphChannel) update) {
  final channels = currentGraphChannels(ui, [path], laneAxes: true);
  if (channels.isEmpty ||
      channels.any((c) => c.entry.info.switches.locked || c.isPath)) {
    return false;
  }
  final edits = <GraphChannel, BridgeScalar>{};
  for (final c in channels) {
    final lanes = c.stored.lanes.toList();
    update(lanes, c);
    edits[c] = BridgeScalar.layered(c.scalar, lanes);
  }
  return commitChannelEdits(edits);
}

double _laneScale(bool colour, BridgeLaneBlend blend) =>
    colour && blend == BridgeLaneBlend.multiply ? 100 : 1;

bool deletePickedLanes(LumitUiState ui, Iterable<String> paths) {
  final picked = <String, Set<String>>{};
  for (final path in paths) {
    final split = path.lastIndexOf('/lane/');
    if (split < 0) continue;
    (picked[path.substring(0, split)] ??= {})
        .add(path.substring(split + 6).split('/').first);
  }
  var deleted = false;
  for (final MapEntry(key: parent, value: ids) in picked.entries) {
    bool gone(BridgeAnimationLane lane) => ids.contains(lane.id.toString());
    if (!currentGraphChannels(ui, [parent], laneAxes: true)
            .any((c) => c.stored.lanes.any(gone)) ||
        !changeLanes(ui, parent, (lanes, _) => lanes.removeWhere(gone))) {
      continue;
    }
    deleted = true;
    ui.model.refresh();
    if (ids.contains(ui.animationTargets[parent])) {
      ui.requestSelectProperty(parent);
    }
  }
  return deleted;
}

class LaneButton extends StatelessWidget {
  final String path;
  final CompositionReference comp;
  final VoidCallback onChanged;
  final BridgeAnimationLane? lane;
  final Map<String, String> components;
  const LaneButton(
      {super.key,
      required this.path,
      required this.comp,
      required this.onChanged,
      this.components = const {},
      this.lane});

  void _menu(BuildContext context, Offset at) {
    final ui = context.read<LumitUiState>();
    final existing = lane;
    final channels = currentGraphChannels(ui, [path]);
    if (channels.isEmpty) return;
    final list = channels.first.stored.lanes;
    final colour = channels.any((c) => colourPartOf(c) != null);
    final i = list.indexWhere((l) => l.id == existing?.id);
    if (existing != null && i < 0) return;
    void change(void Function(List<BridgeAnimationLane>, GraphChannel) update) {
      if (!context.mounted) return;
      if (changeLanes(ui, path, update)) onChanged();
    }

    void update(BridgeAnimationLane Function(BridgeAnimationLane) apply) =>
        change((lanes, c) {
          final index = lanes.indexWhere((l) => l.id == existing?.id);
          if (index >= 0) lanes[index] = apply(lanes[index]);
        });
    void move(int delta) => change((lanes, c) {
          final index = lanes.indexWhere((l) => l.id == existing?.id);
          if (index >= 0 &&
              index + delta >= 0 &&
              index + delta < lanes.length) {
            lanes.insert(index + delta, lanes.removeAt(index));
          }
        });
    showMenuAt<void>(
        context: context,
        position: at,
        rows: (close) {
          Widget action(String label, VoidCallback run,
                  {bool checked = false}) =>
              MenuRow(
                  onPressed: () {
                    close(null);
                    run();
                  },
                  child: MenuLabel(label, ticked: checked));
          return [
            for (final target
                in (components.isEmpty ? {path: ''} : components).entries)
              for (final mode in BridgeLaneBlend.values)
                action(
                    components.isEmpty
                        ? blendName(mode)
                        : '${target.value} · ${blendName(mode)}', () {
                  if (existing != null) {
                    update((l) {
                      final was = _laneScale(colour, l.blend);
                      final now = _laneScale(colour, mode);
                      return l.change(
                          blend: mode,
                          value: was == now
                              ? null
                              : scaledScalar(l.value, now / was));
                    });
                    return;
                  }
                  final id = UuidValue.fromString(const Uuid().v4());
                  if (changeLanes(ui, target.key, (lanes, c) {
                    if (colour && colourPartOf(c) == null) return;
                    final v = colour ? 0.0 : switch (mode) {
                      BridgeLaneBlend.additive => 0.0,
                      BridgeLaneBlend.multiply => 100.0,
                      BridgeLaneBlend.override => sampleScalarWithContext(
                          scalar: c.stored,
                          time: timeOfFrame(c.on, ui.playheadFrame.value),
                          layer: c.entry.layer,
                          held: null,
                          row: c.expressionRow),
                    };
                    lanes.add(BridgeAnimationLane(
                        id: id,
                        name: '',
                        enabled: true,
                        linked: channels.any((axis) => axis.linkedPartner != null || axis.linkedParam != null),
                        blend: mode,
                        value: BridgeScalar.static_(v),
                        weight: BridgeScalar.static_(
                            colour && mode != BridgeLaneBlend.additive
                                ? 50
                                : 100)));
                  })) {
                    onChanged();
                    ui.requestSelectProperty('${target.key}/lane/$id/value');
                  }
                }, checked: existing?.blend == mode),
            if (existing != null) ...[
              const MenuDivider(),
              action(
                  existing.enabled
                      ? l10n.animationDisable
                      : l10n.animationEnable,
                  () => update((l) => l.change(enabled: !l.enabled))),
              action(l10n.renameEllipsis, () async {
                final name = await askThemeName(context,
                    title: l10n.rename,
                    suggested: existing.title,
                    confirm: l10n.rename);
                if (name != null) update((l) => l.change(name: name.trim()));
              }),
              if (i > 0) action(l10n.moveUp, () => move(-1)),
              if (i + 1 < list.length) action(l10n.moveDown, () => move(1)),
              const MenuDivider(),
              action(l10n.delete, () {
                if (changeLanes(
                    ui,
                    path,
                    (lanes, c) =>
                        lanes.removeWhere((l) => l.id == existing.id))) {
                  onChanged();
                  if (ui.animationTargets[path] == existing.id.toString()) {
                    ui.requestSelectProperty(path);
                  }
                }
              }),
            ]
          ];
        });
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
        message: lane == null ? l10n.animationAddLane : blendName(lane!.blend),
        child: HoverMark(
            snaps: true,
            builder: (button, lit) => GestureDetector(
                key: ValueKey('animation-menu-$path-${lane?.id ?? "add"}'),
                behavior: HitTestBehavior.opaque,
                onTapUp: (tap) => _menu(context, tap.globalPosition),
                child: SizedBox(
                    width: 18,
                    child: Center(
                        child: LumitIcon(
                            lane == null
                                ? LumitIcons.addEffect
                                : LumitIcons.more,
                            size: 14,
                            colour: Color.lerp(
                                t.textMuted, t.textPrimary, lit)))))));
  }
}

class AnimationLaneControl extends StatelessWidget {
  final String parent;
  final BridgeAnimationLane lane;
  final bool weight;
  final List<BridgeScalar> scalars;
  final CompositionReference comp;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;
  final ValueChanged<String> select;
  final bool selected;
  final ValueColumn? column;
  final bool? expanded;
  final VoidCallback? onToggle;
  final bool effectControls;
  final String? component;
  final bool colour;
  final bool switchedOff;
  final String? offReason;

  const AnimationLaneControl(
      {super.key,
      required this.parent,
      required this.lane,
      required this.weight,
      required this.scalars,
      required this.comp,
      required this.onSeek,
      required this.onChanged,
      required this.select,
      this.selected = false,
      this.column,
      this.expanded,
      this.onToggle,
      this.component,
      this.colour = false,
      this.switchedOff = false,
      this.offReason,
      this.effectControls = false});

  Widget _quiet(Widget child) {
    if (!switchedOff) return child;
    final deaf = Inert(inert: true, child: Dimmed(child: child));
    final why = offReason;
    return why == null ? deaf : LumitTooltip(message: why, child: deaf);
  }

  Widget _swatch(BuildContext context, ValueChanged<List<BridgeScalar>> write) {
    final scale = _laneScale(true, lane.blend);
    return ValueListenableBuilder<int>(
        valueListenable: rowPlayhead(context),
        builder: (context, frame, _) {
          final at = timeOfFrame(comp, frame);
          final [r, g, b] = [
            for (final s in scalars.take(3)) sampledScalar(s, at) / scale
          ];
          final now = PickedColour(r, g, b);
          return ColourSwatchButton(
              key: ValueKey(
                  'animation-${lanePath(parent, lane, false)}-colour'),
              colour: now.clipped,
              initial: now,
              linear: true,
              scale: ColourScale.unit,
              max: 64,
              resetTo: const PickedColour(0, 0, 0),
              onPicked: (p) => write([
                    for (final (i, v) in [p.r, p.g, p.b].indexed)
                      scalarWithValueAt(scalars[i], v * scale, comp, frame),
                    ...scalars.skip(3)
                  ]));
        });
  }

  @override
  Widget build(BuildContext context) {
    final ui = context.read<LumitUiState>();
    final t = ThemeScope.of(context).theme;
    final path = lanePath(parent, lane, weight);
    final percent = weight || lane.blend == BridgeLaneBlend.multiply;
    void write(List<BridgeScalar> values) {
      final channels = currentGraphChannels(ui, [path]);
      if (channels.isEmpty) return;
      if (commitChannelEdits({
        for (final (i, c) in channels.indexed)
          c: values[weight ? 0 : i.clamp(0, values.length - 1)]
      })) {
        onChanged();
      }
    }

    final keys = KeyframeControlsFrb(
        scalars: scalars,
        comp: comp,
        onSeek: onSeek,
        rowKey: path,
        onWrite: write,
        navigatorApart: !effectControls,
        fixedColumns: effectControls,
        steps: false);
    final label = weight
        ? l10n.animationWeight
        : component == null
            ? lane.title
            : '$component · ${lane.title}';
    final menu =
        LaneButton(path: parent, comp: comp, lane: lane, onChanged: onChanged);
    final name = Row(children: [
      if (effectControls) const SizedBox(width: 12),
      if (!weight) _LaneMark(parent, [lane]),
      if (expanded case final open?)
        timelineLayerTwirl(t, path, open, onToggle!,
            tooltip: l10n.animationWeight,
            height: effectControls ? fxRowHeight(t) : null)
      else if (weight)
        SizedBox(width: effectControls ? 26 : 14),
      Expanded(
          child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: effectControls ? null : () => select(path),
              child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: Text(label,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: t.body.copyWith(
                          color: !lane.enabled || switchedOff
                              ? t.textDisabled
                              : selected
                                  ? t.textPrimary
                                  : weight
                                      ? t.textMuted
                                      : t.textSecondary,
                          decoration: lane.enabled || weight
                              ? null
                              : TextDecoration.lineThrough))))),
      if (!weight) FxQuiet(child: menu)
    ]);
    final picks = colour && !weight && scalars.length >= 3;
    final fields = <Widget>[
      if (picks) _swatch(context, write)
      else for (final (i, s) in scalars.indexed) ...[
        if (i == 1 && scalars.length <= 3)
          AxisLinkButton(
              linked: lane.linked,
              onToggle: () {
                if (changeLanes(ui, parent, (lanes, _) {
                  final index = lanes.indexWhere((v) => v.id == lane.id);
                  if (index >= 0) lanes[index] = lanes[index].change(linked: !lane.linked);
                })) {
                  onChanged();
                }
              })
        else if (i > 0) const SizedBox(width: 4),
        Flexible(
            fit: effectControls ? FlexFit.loose : FlexFit.tight,
            child: SizedBox(
                width: effectControls ? valueCellWidth : double.infinity,
                child: PlayheadKeyedField(
                    fieldKey: ValueKey('animation-$path-$i'),
                    scalar: s,
                    comp: comp,
                    min: weight ? 0 : -1e9,
                    max: weight ? 100 : 1e9,
                    suffix: percent ? '%' : null,
                    decimals: 2,
                    resetTo: percent
                        ? 100
                        : lane.blend == BridgeLaneBlend.additive
                            ? 0
                            : null,
                    onWrite: (v) => write([
                      for (final (j, other) in scalars.indexed)
                        if (i == j) v
                        else if (lane.linked) linkedPartnerScalar(s, other, v)
                        else other
                    ]))))
      ],
    ];
    if (effectControls) {
      return PropertyPick.rows(ui.selectedProperties, [path]).controls(
        context,
        ui.pickControlProperties,
        fxTwoColumnRow(
            context: context,
            keyframeControls: keys,
            name: name,
            control: Row(mainAxisSize: MainAxisSize.min, children: fields),
            lane: FxKeyLane(rowKey: path, scalars: scalars, onWrite: write)),
      );
    }
    final col = column!;
    return FxRowHoverRegion(child: LayoutBuilder(builder: (context, box) {
      final space = (box.maxWidth - col.rightInset).clamp(0.0, box.maxWidth);
      final width = col.width.clamp(0.0, space * 0.55);
      final area = width +
          col.rightInset.clamp(
              0.0, (box.maxWidth - width - 110).clamp(0.0, box.maxWidth));
      final count = picks ? 1 : scalars.length;
      final linkable = count == 2 || count == 3;
      final boxes = math.min(area,
          count * valueCellWidth + (count - 1) * 4 + (linkable ? 14 : 0));
      final nav = keys.trailingNavigator;
      return Row(children: [
        _quiet(keys),
        Expanded(child: name),
        if (nav != null && space - width > 128) _quiet(nav),
        SizedBox(width: boxes, child: _quiet(Row(children: fields))),
        SizedBox(width: area - boxes),
      ]);
    }));
  }
}

class _LaneMark extends StatelessWidget {
  final String property;
  final List<BridgeAnimationLane> lanes;
  const _LaneMark(this.property, this.lanes);

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final targets = context.read<LumitUiState>().animationTargets;
    return ListenableBuilder(
        listenable: targets,
        builder: (context, _) {
          final id = targets[property];
          final active = lanes.where((l) => l.id.toString() == id).firstOrNull;
          return SizedBox(
              width: 8,
              child: active == null
                  ? null
                  : LumitTooltip(
                      message: active.title,
                      child: Center(
                          child: DecoratedBox(
                              decoration: BoxDecoration(
                                  color: t.textPrimary, shape: BoxShape.circle),
                              child: const SizedBox.square(dimension: 4)))));
        });
  }
}

Widget withLaneButton(Widget child, String path, CompositionReference comp,
    VoidCallback onChanged,
    {Map<String, String> components = const {},
    required bool? expanded,
    required List<BridgeScalar> axes,
    required ValueChanged<bool> setExpanded,
    bool adds = true,
    bool effectControls = false}) {
  final add = FxQuiet(
      child: LaneButton(
          path: path,
          comp: comp,
          onChanged: () {
            if (expanded != true) setExpanded(true);
            onChanged();
          },
          components: components));
  var folding = false;
  final row = FxLabelAction(
    leading: expanded == null
        ? null
        : Builder(builder: (context) {
            final theme = ThemeScope.of(context).theme;
            return Row(mainAxisSize: MainAxisSize.min, children: [
              Listener(
                onPointerDown: (_) => folding = true,
                child: timelineLayerTwirl(
                    theme, '$path/lane', expanded, () => setExpanded(!expanded),
                    height: effectControls ? fxRowHeight(theme) : null),
              ),
              if (!expanded)
                if (components.isEmpty)
                  _LaneMark(path, axes.first.lanes)
                else
                  for (final (i, p) in components.keys.indexed)
                    if (axes[i].lanes.isNotEmpty) _LaneMark(p, axes[i].lanes),
            ]);
          }),
    action: adds ? add : const SizedBox.shrink(),
    child: child,
  );
  if (effectControls || expanded == null) return row;
  return Builder(builder: (context) => Listener(
      onPointerDown: (event) {
        final onTwirl = folding;
        folding = false;
        if (onTwirl || event.buttons != 1) return;
        final targets = context.read<LumitUiState>().animationTargets;
        for (final target in components.isEmpty ? [path] : components.keys) {
          targets.focus(target);
        }
      },
      child: row));
}

Widget effectAnimationRows(
    BuildContext context,
    Widget child,
    String path,
    CompositionReference comp,
    List<BridgeScalar> axes,
    ValueChanged<int> onSeek,
    VoidCallback onChanged,
    {Map<String, String> components = const {}, bool colour = false}) {
  final ui = context.read<LumitUiState>();
  final separate = components.isNotEmpty;
  final groups = separate
      ? [
          for (final (i, p) in components.keys.indexed) (p, [axes[i]])
        ]
      : [(path, axes)];
  final folds = ui.folds.paramGroupsOpen;
  final artwork = artworkClipIdOf(path);
  final host = ui.selectedComp;
  final on = artwork == null || host == null
      ? comp
      : onClock(host, ui.model.placement(artwork)?.entry.layer);
  final hasLanes =
      groups.any((g) => g.$2.isNotEmpty && g.$2.first.lanes.isNotEmpty);
  final target = artwork == null ? null
      : ui.artworkTargets.heldClip(host, ui.model, artwork);
  List<BridgeScalar> shown(List<BridgeScalar> axes) =>
      target == null ? axes : [for (final s in axes) target.onProgrammeClock(s)];
  return StatefulBuilder(builder: (context, update) {
    final expanded = folds['$path/lane'] ?? true;
    return Column(mainAxisSize: MainAxisSize.min, children: [
      PropertyPick.rows(ui.selectedProperties, [for (final group in groups) group.$1])
          .controls(context, ui.pickControlProperties, FxLaneSummary(
          keys: hasLanes && !expanded ? childLaneKeys(shown(axes)) : const [],
          child: withLaneButton(child, path, comp, onChanged,
              components: components,
              effectControls: true,
              expanded: hasLanes ? expanded : null,
              axes: axes,
              setExpanded: (open) => update(() {
                    if (open) {
                      folds.remove('$path/lane');
                    } else {
                      folds['$path/lane'] = false;
                    }
                  })))),
      if (hasLanes)
        OpenReveal(
            open: expanded,
            child: !expanded
                ? const SizedBox.shrink()
                : Column(mainAxisSize: MainAxisSize.min, children: [
                    for (final (owner, curves) in [
                      for (final g in groups) (g.$1, shown(g.$2))
                    ])
                      for (final l in curves.first.lanes)
                        StatefulBuilder(
                            key: ValueKey(lanePath(owner, l, false)),
                            builder: (context, setOpen) {
                              final id = lanePath(owner, l, false);
                              final open = folds[id] ?? false;
                              Widget row(bool weight) => AnimationLaneControl(
                                  effectControls: true,
                                  parent: owner,
                                  lane: l,
                                  component: components[owner],
                                  colour: colour,
                                  weight: weight,
                                  expanded: weight ? null : open,
                                  onToggle: () =>
                                      setOpen(() => folds[id] = !open),
                                  scalars: weight
                                      ? [l.weight]
                                      : [
                                          for (final s in curves)
                                            if (s.lane(l.id.toString())
                                                case final lane?)
                                              lane.value
                                        ],
                                  comp: on,
                                  onSeek: artwork == null
                                      ? onSeek
                                      : ui.scrubTo,
                                  onChanged: onChanged,
                                  select: ui.requestSelectProperty);
                              return Column(
                                  mainAxisSize: MainAxisSize.min,
                                  children: [
                                    FxLaneSummary(
                                        keys: open
                                            ? const []
                                            : rowKeysOf([l.weight]),
                                        child: row(false)),
                                    OpenReveal(
                                        open: open,
                                        child: open
                                            ? row(true)
                                            : const SizedBox.shrink()),
                                  ]);
                            })
                  ]))
    ]);
  });
}
