import 'dart:async';

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/ui_state.dart';
import '../widgets/border_beam.dart';
import '../widgets/controls.dart';
import 'pro_window.dart' show showProWindow;
import 'profile_chip.dart';

const double proBarHeight = 50;
const double _proBarRadius = 14;

class ProInviteBar extends StatelessWidget {
  const ProInviteBar({super.key});

  @override
  Widget build(BuildContext context) {
    // The browser build has no accounts.
    if (kIsWeb) return const SizedBox.shrink();
    final account = context.read<LumitUiState>().account;
    return ListenableBuilder(
      listenable: account,
      builder: (context, _) => account.pro
          ? const SizedBox.shrink()
          : const Padding(
              padding: EdgeInsets.only(top: 22),
              child: Center(
                child: FractionallySizedBox(widthFactor: 0.4, child: _Bar()),
              ),
            ),
    );
  }
}

class _Bar extends StatefulWidget {
  const _Bar();

  @override
  State<_Bar> createState() => _BarState();
}

class _BarState extends State<_Bar> {
  bool _hover = false;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hover = true),
      onExit: (_) => setState(() => _hover = false),
      child: GestureDetector(
        key: const ValueKey('pro-invite-bar'),
        behavior: HitTestBehavior.opaque,
        onTap: () => unawaited(showProWindow(context)),
        child: BorderBeam(
          mode: BeamMode.inside,
          radius: _proBarRadius,
          fill: _hover ? t.surface2 : t.surface1,
          edge: _hover ? t.hairlineStrong : t.hairline,
          child: SizedBox(
            height: proBarHeight,
            child: Center(
              child: proSwept(
                Text(
                  l10n.proBuy,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style:
                      t.bodyStrong.copyWith(color: t.textPrimary, fontSize: 13),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
