import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/tracking.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../widgets/controls.dart';
import 'track_point_menu.dart';
import '../theme/theme.dart';
import '../icons/icons.dart' show iconSize;

class ViewerPointBar extends StatelessWidget {
  final LumitUiState uiState;
  final LayerReference layer;
  final List<BridgeTrackedPoint> points;
  final List<BridgeTrackMark> marks;
  final bool picked;

  const ViewerPointBar({
    super.key,
    required this.uiState,
    required this.layer,
    required this.points,
    required this.marks,
    required this.picked,
  });

  Widget _step(String key, String label, String icon, VoidCallback? onPressed) =>
      LumitTooltip(
        message: label,
        child: Semantics(
          label: label,
          button: true,
          child: HouseButton(
            key: ValueKey<String>('viewer-point-$key'),
            small: true,
            frameless: true,
            padding: const EdgeInsets.symmetric(horizontal: 4),
            onPressed: onPressed,
            child: Builder(
              builder: (context) => glyph.LumitIcon(icon,
                  size: iconSize,
                  colour: DefaultTextStyle.of(context).style.color!),
            ),
          ),
        ),
      );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 3),
      decoration: t.m.overlayBox(context),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: uiState.pointTracking.running ? _going(t) : _ready(),
      ),
    );
  }

  List<Widget> _going(LumitTheme t) {
    final run = uiState.pointTracking.run;
    final total = run?.total ?? 0;
    return [
      Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6),
        child: DefaultTextStyle(
          style: t.small.copyWith(color: t.textSecondary),
          child: total == 0
              ? Text(l10n.trackWaiting)
              : Stack(children: [
                  Visibility.maintain(
                    visible: false,
                    child: ExcludeSemantics(
                        child: Text(l10n.trackFollowing(total, total))),
                  ),
                  Text(l10n.trackFollowing(run!.done, total)),
                ]),
        ),
      ),
      HouseButton(
        key: const ValueKey('viewer-point-stop'),
        small: true,
        onPressed: uiState.pointTracking.stop,
        child: Text(l10n.trackStop),
      ),
    ];
  }

  List<Widget> _ready() {
    final tracking = uiState.pointTracking;
    final ids = [for (final point in points) point.id];
    final steps = trackStepsAt(uiState, layer);
    final due = points.any((p) => p.due);
    final waiting = tracking.waitingFor(layer)?.info.name;
    VoidCallback? go(BridgeTrackWay way, bool can) =>
        can ? () => tracking.track(layer, ids, way) : null;
    return [
      _step('backwards', l10n.trackBackwards, LumitIcons.trackBackwards,
          go(BridgeTrackWay.backwards, marks.any((m) => m.before))),
      _step('back-one', l10n.trackBackOne, LumitIcons.previousFrame,
          go(BridgeTrackWay.previous, steps.back)),
      const SizedBox(width: 2),
      HouseButton(
        key: const ValueKey('viewer-point-track'),
        small: true,
        primary: due,
        onPressed: go(BridgeTrackWay.both, true),
        child: Text(
            waiting == null ? l10n.trackPoints : l10n.trackAndAttach(waiting)),
      ),
      const SizedBox(width: 2),
      _step('forward-one', l10n.trackForwardOne, LumitIcons.nextFrame,
          go(BridgeTrackWay.next, steps.on)),
      _step('forwards', l10n.trackForwards, LumitIcons.trackForwards,
          go(BridgeTrackWay.forwards, marks.any((m) => m.after))),
      if (picked && points.every((p) => p.tracked)) ...[
        const SizedBox(width: 4),
        Builder(
          builder: (context) => HouseButton(
            key: const ValueKey('viewer-point-attach'),
            small: true,
            dropdown: true,
            onPressed: () {
              final box = context.findRenderObject();
              if (box is! RenderBox) return;
              showAttachMenu(
                  context,
                  box.localToGlobal(box.size.bottomLeft(Offset.zero)),
                  uiState,
                  layer,
                  ids);
            },
            child: dropdownFace(
                ThemeScope.of(context).theme, l10n.trackAttach),
          ),
        ),
      ],
    ];
  }
}
