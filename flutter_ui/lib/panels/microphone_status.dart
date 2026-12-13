import 'dart:async';

import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/microphone.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';

Widget microphoneStatus(MicrophoneRecording recording, LumitTheme t,
    {required String keyPrefix}) {
  return ListenableBuilder(
    listenable: recording,
    builder: (context, _) {
      if (!recording.recording && !recording.busy) {
        return const SizedBox.shrink();
      }
      final meter = recording.meter;
      final frames = meter?.frames ?? 0;
      final seconds =
          meter == null || meter.rate == 0 ? 0 : frames ~/ meter.rate;
      final elapsed =
          '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';
      final busy = recording.busy;
      final label = busy
          ? recording.recording
              ? l10n.cutMicSaving
              : l10n.cutMicStarting
          : l10n.cutMicStop;
      return Row(mainAxisSize: MainAxisSize.min, children: [
        if (!busy) ...[
          SizedBox(
              width: 26,
              height: 3,
              child: ColoredBox(
                color: t.hairline,
                child: Align(
                    alignment: Alignment.centerLeft,
                    child: FractionallySizedBox(
                      widthFactor: meter?.level.clamp(0, 1).toDouble() ?? 0,
                      heightFactor: 1,
                      child: ColoredBox(color: t.error),
                    )),
              )),
          const SizedBox(width: 4),
          Text(elapsed, style: t.mono.copyWith(color: t.error)),
        ],
        LumitTooltip(
            message: label,
            child: HouseButton(
              key: ValueKey('$keyPrefix-mic-status'),
              frameless: true,
              padding: const EdgeInsets.symmetric(horizontal: 6),
              onPressed: busy ? null : () => unawaited(recording.stop()),
              child: busy
                  ? Text(label, style: t.small)
                  : glyph.LumitIcon(LumitIcons.stop, colour: t.error),
            )),
      ]);
    },
  );
}
