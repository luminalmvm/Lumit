import '../widgets/controls.dart' show fixedText;
import 'dart:math' as math;
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show BridgeScalar_Keyframed, BridgeScalar_Static;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import '../l10n/strings.dart';
import 'volume_band_frb.dart';

const double audioClipHeader = 16;

/// A clip's level as its chip says it, signed and in dB: the same words in
/// the Audio timeline and on a Cut sound clip.
String clipGainWords(double gainDb) =>
    '${gainDb > 0 ? '+' : ''}${fixedText(gainDb, 1)} ${l10n.unitSymbolDb}';

/// Where a clip's gain line lies, in the strip's own pixels: [clipGainTopDb] at
/// the top of the box, silence at its foot, on the Volume band's own floor and its linear
/// shape (docs/impl/audio-timeline.md §5). A box is inset two pixels top and
/// bottom, which is the four this takes off [stripHeight] and the two it puts
/// back.
double audioClipGainY(double gainDb, double stripHeight) =>
    volumeBandY(gainDb, math.max(3.0, stripHeight - 4), topDb: clipGainTopDb) + 2;

/// Whether [clip] holds one frame: its source time stands still from end to
/// end, as Freeze frame leaves it.
bool clipHolds(BridgeClip clip) => switch (clip.retime) {
      BridgeScalar_Keyframed(:final field0) when clip.retimed =>
        field0.length > 1 &&
            field0.every((k) => (k.value - field0.first.value).abs() < 1e-9),
      BridgeScalar_Static() => clip.retimed,
      _ => false,
    };
