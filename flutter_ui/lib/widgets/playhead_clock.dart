import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../state/timecode.dart';
import 'time_readout.dart';

TimeReadout playheadClock({
  required Key key,
  required int frame,
  required int startFrame,
  required int lastFrame,
  required int fpsNum,
  required int fpsDen,
  required bool inFrames,
  required TextStyle style,
  required ValueChanged<int> onCommit,
  required String tooltip,
  int? longest,
  bool well = false,
}) =>
    TimeReadout(
      key: key,
      frame: frame,
      format: (f) => inFrames
          ? '${f + startFrame}'
          : timecodeOfRate(f + startFrame, fpsNum, fpsDen),
      widthChars: inFrames
          ? '${startFrame + math.max(0, longest ?? lastFrame)}'.length
          : timecodeChars(fpsNum, fpsDen),
      style: style,
      parse: (text) => switch (inFrames
          ? int.tryParse(text.trim())
          : frameOfTypedTime(text, fpsNum, fpsDen)) {
        final f? => f - startFrame,
        null => null,
      },
      onCommit: onCommit,
      minFrame: 0,
      maxFrame: lastFrame,
      tooltip: tooltip,
      well: well,
      clock: !inFrames,
      commitOnLeave: false,
    );
