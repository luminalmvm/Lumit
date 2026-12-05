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

class ProInviteBar extends StatelessWidget {
  const ProInviteBar({super.key});

  @override
  Widget build(BuildContext context) {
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

class _Bar extends StatelessWidget {
  const _Bar();

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return BorderBeam(
      mode: BeamMode.inside,
      radius: t.m.rMd,
      child: HouseCard(
        key: const ValueKey('pro-invite-bar'),
        onTap: () => unawaited(showProWindow(context)),
        height: proBarHeight,
        alignment: Alignment.center,
        child: proSwept(
          Text(
            l10n.proBuy,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: t.bodyStrong.copyWith(color: t.textPrimary, fontSize: 13),
          ),
        ),
      ),
    );
  }
}
