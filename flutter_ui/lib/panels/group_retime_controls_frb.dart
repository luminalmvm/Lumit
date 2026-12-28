import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeScalar;
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../widgets/controls.dart';
import '../state/timeline_columns.dart';
import 'fx_section.dart';
import 'layer_fold_frb.dart' show GroupSetting;
import 'keyframe_controls_frb.dart';
import 'timeline_group_row_frb.dart' show groupModeLabel, setGroupMode, setGroupRetime;

class GroupHeaderControls extends StatelessWidget {
  const GroupHeaderControls({super.key, required this.comp, required this.group});

  final CompositionReference comp;
  final BridgeLayerGroup group;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final name = t.body.copyWith(color: fxNameRest(context, t));
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 2),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          fxTwoColumnRow(
            context: context,
            name: Text(l10n.groupMode, style: name, overflow: TextOverflow.ellipsis),
            control: BareDropdown<bool>(
              key: ValueKey('group-mode-${group.id}'),
              value: group.passThrough,
              options: const [true, false],
              label: groupModeLabel,
              disabledReason: (mode) =>
                  mode && !group.canPassThrough ? l10n.groupEffectRefused : null,
              onChanged: (mode) {
                if (mode != group.passThrough) setGroupMode(context, comp, group, mode);
              },
            ),
          ),
          const SizedBox(height: 6),
          _retimeRow(context, name),
        ],
      ),
    );
  }

  Widget _retimeRow(BuildContext context, TextStyle name) {
    final ui = context.read<LumitUiState>();
    final curve = group.retime;
    final toggle = HouseCheckbox(
      key: ValueKey('group-retime-${group.id}'),
      value: curve != null,
      onChanged: (on) => setGroupRetime(context, comp, group, on),
    );
    return fxTwoColumnRow(
      context: context,
      name: Text(l10n.retime, style: name, overflow: TextOverflow.ellipsis),
      keyframeControls: curve == null
          ? null
          : KeyframeControlsFrb(
              scalars: [curve],
              comp: onGroupClock(comp, group.id),
              rowKey: 'group-retime-${group.id}',
              fixedColumns: true,
              onSeek: ui.scrubTo,
              onWrite: (next) => setGroupRetime(context, comp, group, true, next.single),
            ),
      control: curve == null
          ? toggle
          : Row(children: [
              toggle,
              const SizedBox(width: 6),
              Expanded(child: ValueListenableBuilder<int>(
                valueListenable: ui.playheadFrame,
                builder: (context, frame, _) {
                  void commit(num value) => setGroupRetime(context, comp, group, true,
                      scalarWithValueAt(curve, value.toDouble(),
                          onGroupClock(comp, group.id), frame));
                  return ValueCell(child: DragValueField(
                    value: sampledScalar(
                        curve, timeOfFrame(onGroupClock(comp, group.id), frame)),
                    min: -100000,
                    max: 100000,
                    decimals: 3,
                    suffix: ' s',
                    speed: 0.02,
                    onChanged: commit,
                    onChangeEnd: commit,
                  ));
                },
              )),
            ]),
    );
  }
}

class GroupSettingRowFrb extends StatelessWidget {
  const GroupSettingRowFrb({
    super.key,
    required this.comp,
    required this.group,
    required this.setting,
    required this.valueColumn,
    required this.onSeek,
  });

  final CompositionReference comp;
  final BridgeLayerGroup group;
  final GroupSetting setting;
  final ValueColumn valueColumn;
  final ValueChanged<int> onSeek;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final label = switch (setting) {
      GroupSetting.mode => l10n.groupMode,
      GroupSetting.retime => l10n.retime,
    };
    final name = Text(t.propertyCase(label),
        style: t.body.copyWith(color: t.textMuted),
        maxLines: 1,
        overflow: TextOverflow.ellipsis);
    final curve = group.retime;
    final keys = setting == GroupSetting.retime && curve != null
        ? KeyframeControlsFrb(
            scalars: [curve],
            comp: onGroupClock(comp, group.id),
            rowKey: 'tl-group-retime-${group.id}',
            onSeek: onSeek,
            navigatorApart: true,
            onWrite: (next) =>
                setGroupRetime(context, comp, group, true, next.single),
          )
        : null;
    final control = switch (setting) {
      GroupSetting.mode => BareDropdown<bool>(
          key: ValueKey('tl-group-mode-${group.id}'),
          dense: true,
          value: group.passThrough,
          options: const [true, false],
          label: groupModeLabel,
          disabledReason: (mode) =>
              mode && !group.canPassThrough ? l10n.groupEffectRefused : null,
          onChanged: (mode) {
            if (mode != group.passThrough) {
              setGroupMode(context, comp, group, mode);
            }
          },
        ),
      GroupSetting.retime => _retime(context, curve),
    };
    return Row(
      children: [
        if (keys != null) ...[keys, const SizedBox(width: 4)]
        else const SizedBox(width: fxKeyframeGutter + 10),
        Expanded(child: name),
        if (keys?.trailingNavigator case final nav?) nav,
        SizedBox(
          width: valueColumn.width,
          child: Align(alignment: AlignmentDirectional.centerStart, child: control),
        ),
        SizedBox(width: valueColumn.rightInset),
      ],
    );
  }

  Widget _retime(BuildContext context, BridgeScalar? curve) {
    final toggle = HouseCheckbox(
      key: ValueKey('tl-group-retime-${group.id}'),
      value: curve != null,
      onChanged: (on) => setGroupRetime(context, comp, group, on),
    );
    if (curve == null) return toggle;
    final ui = context.read<LumitUiState>();
    return Row(children: [
      toggle,
      const SizedBox(width: 6),
      Expanded(
        child: ValueListenableBuilder<int>(
          valueListenable: ui.playheadFrame,
          builder: (context, frame, _) {
            void commit(num value) => setGroupRetime(context, comp, group, true,
                scalarWithValueAt(curve, value.toDouble(),
                          onGroupClock(comp, group.id), frame));
            return ValueCell(child: DragValueField(
              key: ValueKey('tl-group-retime-value-${group.id}'),
              value: sampledScalar(
                        curve, timeOfFrame(onGroupClock(comp, group.id), frame)),
              min: -100000,
              max: 100000,
              decimals: 3,
              suffix: ' s',
              speed: 0.02,
              onChanged: commit,
              onChangeEnd: commit,
            ));
          },
        ),
      ),
    ]);
  }
}
