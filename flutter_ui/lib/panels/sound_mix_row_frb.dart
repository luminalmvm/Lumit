import 'package:flutter/widgets.dart';

import '../widgets/controls.dart';

const int masterWaveformRows = 2;

class MasterWaveformLane extends StatelessWidget {
  const MasterWaveformLane({
    super.key,
    required this.waveform,
    required this.onMenu,
  });

  final CustomPainter waveform;
  final void Function(Offset) onMenu;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      key: const ValueKey('atl-master-waveform'),
      height: t.density.laneRow * masterWaveformRows,
      decoration: BoxDecoration(
        color: t.surface1,
        border: Border(top: BorderSide(color: t.hairlineStrong)),
      ),
      child: GestureDetector(
        behavior: HitTestBehavior.translucent,
        onSecondaryTapUp: (details) => onMenu(details.globalPosition),
        child: RepaintBoundary(
          child: CustomPaint(painter: waveform, child: const SizedBox.expand()),
        ),
      ),
    );
  }
}
