import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/tools.dart';
import '../widgets/controls.dart';
import '../theme/theme.dart';

class TrackMotionOption extends StatelessWidget {
  const TrackMotionOption({super.key});

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ListenableBuilder(
      listenable: Listenable.merge([
        ui.tools,
        ui.selectedProperties,
        ui.playheadFrame,
        ui.model,
        ui.pointTracking,
      ]),
      builder: (context, _) => _row(ThemeScope.of(context).theme, ui),
    );
  }

  Widget _row(LumitTheme t, LumitUiState ui) {
    final tracking = ui.pointTracking;
    final tools = ui.tools;
    final layer = tracking.pickedOn;
    final points = layer == null ? const [] : tracking.picked(layer);
    final here = {
      if (layer != null)
        for (final mark in tracking.marks(layer)) mark.id,
    };
    final width = points.every((p) => here.contains(p.id)) && layer != null
        ? tracking.picture(layer)?.width ?? 0
        : 0;
    final canChange = points.isEmpty || width > 0;
    final motion = points.isEmpty
        ? tools.trackMotion
        : TrackMotion.values
            .where((m) => points.every(
                (p) => (p.reach - m.reach * width).abs() < 0.01 * p.reach))
            .firstOrNull;
    return Row(
      children: [
        Text(l10n.trackMotion, style: t.small.copyWith(color: t.textSecondary)),
        const SizedBox(width: 5),
        BareDropdown<TrackMotion?>(
          key: const ValueKey<String>('tool-track-motion'),
          value: motion,
          options: TrackMotion.values,
          label: (m) => m?.label ?? l10n.trackMotionCustom,
          onChanged: tracking.running || !canChange
              ? null
              : (m) {
                  if (m == null) return;
                  tools.trackMotion = m;
                  if (layer == null || points.isEmpty) return;
                  tracking.edit(layer, () => layer.setTrackReach(
                      ids: [for (final p in points) p.id],
                      reach: m.reach * width));
                },
        ),
      ],
    );
  }
}
