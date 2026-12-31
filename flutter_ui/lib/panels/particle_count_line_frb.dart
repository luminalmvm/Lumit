import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/particles.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../widgets/controls.dart';
import 'status_poller.dart';

class ParticleCountLine extends StatefulWidget {
  const ParticleCountLine(
      {super.key, required this.effectId, required this.frame, this.most});

  final UuidValue effectId;

  final int frame;

  final int? most;

  @override
  State<ParticleCountLine> createState() => _ParticleCountLineState();
}

class _ParticleCountLineState extends State<ParticleCountLine>
    with StatusPoller<BridgeParticleCount?, ParticleCountLine> {
  @override
  BridgeParticleCount? fetchStatus() =>
      particleCount(effect: widget.effectId, frame: widget.frame);

  @override
  VoidCallback get onChanged => () {};

  @override
  bool shouldResample(ParticleCountLine old) =>
      old.effectId != widget.effectId || old.frame != widget.frame;

  @override
  bool isMoving(BridgeParticleCount? status) => true;

  @override
  bool hasLanded(BridgeParticleCount? was, BridgeParticleCount? next) => false;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final status = this.status;
    if (status == null) return const SizedBox.shrink();
    final most = widget.most;
    final line = Text(
      l10n.particleCount(status.particles, status.stepMs.toStringAsFixed(1)),
      key: const ValueKey('fx-particle-count'),
      style: t.small.copyWith(
        color: t.textMuted,
        fontFeatures: const [FontFeature.tabularFigures()],
      ),
      overflow: TextOverflow.ellipsis,
    );
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: most == null || most <= 0
          ? line
          : Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              mainAxisSize: MainAxisSize.min,
              children: [
                line,
                const SizedBox(height: 4),
                HouseProgressBar(
                  key: const ValueKey('fx-particle-count-bar'),
                  fraction: status.particles / most,
                  height: 3,
                ),
              ],
            ),
    );
  }
}
