import 'dart:async';

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/ui_state.dart';
import '../widgets/pro_button.dart';
import 'pro_window.dart' show showProWindow;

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
          : Padding(
              padding: const EdgeInsets.only(top: 22),
              child: Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(minWidth: 208),
                  child: SizedBox(
                    height: 44,
                    child: ProButton(
                      key: const ValueKey('pro-invite-bar'),
                      onPressed: () => unawaited(showProWindow(context)),
                      padding: const EdgeInsets.symmetric(horizontal: 16),
                      child: Center(
                        widthFactor: 1,
                        child: Text(
                          l10n.proBuy,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(fontSize: 13),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
    );
  }
}
