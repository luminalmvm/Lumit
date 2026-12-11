import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../widgets/controls.dart';
import 'keyframe_controls_frb.dart';
import 'timeline_group_row_frb.dart' show setGroupRetime;

class GroupRetimeControls extends StatelessWidget {
  const GroupRetimeControls({super.key, required this.comp, required this.group});

  final CompositionReference comp;
  final BridgeLayerGroup group;

  @override
  Widget build(BuildContext context) {
    final ui = context.read<LumitUiState>();
    final curve = group.retime;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
      child: Row(children: [
        HouseButton(
          small: true,
          frameless: true,
          onPressed: () => setGroupRetime(context, comp, group, curve == null),
          child: Text(l10n.retime),
        ),
        if (curve != null) ...[
          KeyframeControlsFrb(
            scalars: [curve],
            comp: comp,
            rowKey: 'group-retime-${group.id}',
            onSeek: (frame) => ui.playheadFrame.value = frame,
            onWrite: (next) => setGroupRetime(context, comp, group, true, next.single),
          ),
          Expanded(child: ValueListenableBuilder<int>(
            valueListenable: ui.playheadFrame,
            builder: (context, frame, _) {
              void commit(num value) => setGroupRetime(context, comp, group, true,
                  scalarWithValueAt(curve, value.toDouble(), comp, frame));
              return DragValueField(
                value: sampledScalar(curve, timeOfFrame(comp, frame)),
                min: -100000,
                max: 100000,
                decimals: 3,
                suffix: ' s',
                speed: 0.02,
                onChanged: commit,
                onChangeEnd: commit,
              );
            },
          )),
        ],
      ]),
    );
  }
}
