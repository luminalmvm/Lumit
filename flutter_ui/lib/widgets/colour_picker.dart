// A house HSV colour picker: the red, green
// and blue numbers across the top, then the saturation/value square, the hue
// strip, and a hex field, all kept in sync.
//
// **The numbers are the parameter's own.** A display colour — a theme colour, a
// solid's swatch — is 8-bit, so its channels read 0–255 and a hex is exact. A
// scene-linear colour in a float working depth is not: 0–1 is black to white,
// and a channel is free to go **above** 1 (an HDR tint, a glow overshoot) or
// below 0 (a lift) as far as the parameter's own declared range allows. So the
// picker is told which scale it is editing on, and shows the numbers in it.
//
// Nothing here carries a fixed colour of its own — every swatch is built from
// the numbers the user is choosing, so the theme rule (only theme.dart may hold
// colour constants) still holds.

import 'dart:math' as math;

import 'package:flutter/services.dart' show Clipboard, ClipboardData;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart' show LumitState, LumitUiState;
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart' show iconSize;
import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/palettes.dart';
import '../state/workspace.dart';
import '../theme/theme.dart';
import 'controls.dart';
import 'screen_dropper.dart';

/// A hue/saturation/value triple: `h` in [0, 360), `s` and `v` in [0, 1].
typedef Hsv = (double h, double s, double v);

Color hsvToRgb(double h, double s, double v) {
  final (r, g, b) = hsvToChannels(h, s, v);
  int ch(double f) => (f * 255).round().clamp(0, 255);
  return documentColour(ch(r), ch(g), ch(b), 0xff);
}

/// HSV to red, green and blue in 0-1, unrounded, since near black one byte is
/// a large share of the saturation and the ring would jump off the pointer.
(double, double, double) hsvToChannels(double h, double s, double v) {
  var hue = h % 360;
  if (hue < 0) hue += 360;
  final c = v * s;
  final x = c * (1 - ((hue / 60) % 2 - 1).abs());
  final m = v - c;
  double rr, gg, bb;
  if (hue < 60) {
    rr = c;
    gg = x;
    bb = 0;
  } else if (hue < 120) {
    rr = x;
    gg = c;
    bb = 0;
  } else if (hue < 180) {
    rr = 0;
    gg = c;
    bb = x;
  } else if (hue < 240) {
    rr = 0;
    gg = x;
    bb = c;
  } else if (hue < 300) {
    rr = x;
    gg = 0;
    bb = c;
  } else {
    rr = c;
    gg = 0;
    bb = x;
  }
  return (rr + m, gg + m, bb + m);
}

/// Convert an RGB colour to HSV. For greys (`delta == 0`) the hue is 0 —
/// callers that want to preserve a chosen hue should check `s > 0` first.
Hsv rgbToHsv(Color colour) {
  final r = colour.r, g = colour.g, b = colour.b;
  final maxC = math.max(r, math.max(g, b));
  final minC = math.min(r, math.min(g, b));
  final delta = maxC - minC;
  double h;
  if (delta == 0) {
    h = 0;
  } else if (maxC == r) {
    h = 60 * (((g - b) / delta) % 6);
  } else if (maxC == g) {
    h = 60 * ((b - r) / delta + 2);
  } else {
    h = 60 * ((r - g) / delta + 4);
  }
  if (h < 0) h += 360;
  final s = maxC == 0 ? 0.0 : delta / maxC;
  return (h, s, maxC);
}

final RegExp _hexPattern = RegExp(r'^#?([0-9a-fA-F]{6})$');

/// Parse an RRGGBB hex string (a leading `#` is tolerated) to an opaque
/// colour, or null when the input is not exactly six hex digits.
Color? parseHex(String input) {
  final match = _hexPattern.firstMatch(input.trim());
  if (match == null) return null;
  final value = int.parse(match.group(1)!, radix: 16);
  return documentColour(
      (value >> 16) & 0xff, (value >> 8) & 0xff, value & 0xff, 0xff);
}

/// The numbers in [text] when it holds nothing else, the way Copy value writes
/// them: numbers with commas, spaces or brackets between. Null for any other
/// text, so a path that happens to hold numbers is not taken for them.
List<double>? numbersOnly(String text) {
  final n = <double>[];
  for (final part in text.split(RegExp(r'[\s,;()\[\]]+'))) {
    if (part.isEmpty) continue;
    final v = double.tryParse(part);
    if (v == null || !v.isFinite) return null;
    n.add(v);
  }
  return n.isEmpty ? null : n;
}

/// Format a colour as an upper-case RRGGBB string (no `#`, alpha dropped).
String formatHex(Color colour) {
  int ch(double f) => (f * 255).round().clamp(0, 255);
  String two(int v) => v.toRadixString(16).padLeft(2, '0');
  return '${two(ch(colour.r))}${two(ch(colour.g))}${two(ch(colour.b))}'
      .toUpperCase();
}

/// Scene-linear light as a screen shows it: sRGB's curve, carried on past
/// white and mirrored below black so an over-range channel keeps its place.
double screenOf(double linear) {
  final a = linear.abs();
  final e = a <= 0.0031308 ? a * 12.92 : 1.055 * math.pow(a, 1 / 2.4) - 0.055;
  return linear < 0 ? -e : e;
}

double linearOf(double screen) {
  final a = screen.abs();
  final l =
      a <= 0.04045 ? a / 12.92 : math.pow((a + 0.055) / 1.055, 2.4).toDouble();
  return screen < 0 ? -l : l;
}

/// The clipboard every colour well shares, an Effect controls row's included:
/// a colour copied from one pastes exactly into any other.
abstract final class ColourClipboard {
  /// The last colour copied, exactly, over-range channels and all.
  static PickedColour? _copied;
  static bool _copiedLinear = false;

  /// What it put on the system clipboard, to tell whether it is still there.
  static String? _text;

  /// [linear] is a well holding scene-linear light, whose hex is the colour
  /// as a screen shows it.
  static void copy(PickedColour colour, {bool linear = false}) {
    _copied = colour;
    _copiedLinear = linear;
    _text = '#${formatHex((linear ? colour.onScreen : colour).clipped)}';
    Clipboard.setData(ClipboardData(text: _text!));
  }

  static void copyHex(PickedColour colour, {bool linear = false}) =>
      Clipboard.setData(ClipboardData(
          text: '#${formatHex((linear ? colour.onScreen : colour).clipped)}'));

  static Future<String?> read() async =>
      (await Clipboard.getData(Clipboard.kTextPlain))?.text;

  /// What a paste gives from [clip], the system clipboard's text: the colour
  /// copied last while the clipboard still holds it, a hex, or the three or
  /// four numbers Copy value writes. Null for anything else.
  ///
  /// [linear] is a well holding scene-linear light: a hex is a colour as a
  /// screen shows it, so it is carried back to linear for one.
  static PickedColour? from(String? clip, {bool linear = false}) {
    final copied = _copied;
    if (copied != null && (clip == null || clip == _text)) {
      return switch ((_copiedLinear, linear)) {
        (true, false) => copied.onScreen,
        (false, true) => copied.inLinear,
        _ => copied,
      };
    }
    if (clip == null) return null;
    if (parseHex(clip) case final hex?) {
      final c = PickedColour.of(hex);
      return linear ? c.inLinear : c;
    }
    final n = numbersOnly(clip);
    return n == null || n.length < 3 || n.length > 4
        ? null
        : PickedColour(n[0], n[1], n[2]);
  }
}

Future<void> showColourWellMenu(
  BuildContext context,
  Offset at, {
  required PickedColour current,
  required ValueChanged<PickedColour> onPicked,
  PickedColour? resetTo,
  bool linear = false,
  List<(String, String, VoidCallback)> more = const [],
}) async {
  final paste =
      ColourClipboard.from(await ColourClipboard.read(), linear: linear);
  if (!context.mounted) return;
  showLumitPopup<void>(
    context: context,
    position: at,
    builder: (close) {
      Widget row(String id, String label, VoidCallback? run) =>
          commandRow(label, run, () => close(null), id: 'swatch-menu-$id');
      return FloatSurface(
        child: IntrinsicWidth(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (resetTo case final reset?) ...[
                row(
                    'reset',
                    l10n.reset,
                    reset.r == current.r &&
                            reset.g == current.g &&
                            reset.b == current.b
                        ? null
                        : () => onPicked(reset)),
                const MenuDivider(),
              ],
              row('copy', l10n.swatchCopyColour,
                  () => ColourClipboard.copy(current, linear: linear)),
              row('paste', l10n.swatchPasteColour,
                  paste == null ? null : () => onPicked(paste)),
              row('hex', l10n.swatchCopyHex,
                  () => ColourClipboard.copyHex(current, linear: linear)),
              if (more.isNotEmpty) const MenuDivider(),
              for (final (id, label, run) in more) row(id, label, run),
            ],
          ),
        ),
      );
    },
  );
}

/// How the picker's three numbers are shown and edited.
///
/// Not a cosmetic choice: it is the difference between a colour that *is* eight
/// bits and one that is a float, and the second cannot be typed at all on a
/// 0–255 dial.
enum ColourScale {
  /// 0–255 integers — a display colour, where a hex is the same value said
  /// another way. Theme colours and a solid's swatch.
  bytes,

  /// 0–1 for black to white, as decimals, and free to leave that range where
  /// the parameter allows it. What a scene-linear colour is in a float working
  /// depth (fp16 today, docs/06 §3.1): an HDR tint really does sit above 1, and
  /// clamping it at white in the picker is losing the value.
  unit,
}

/// A colour the picker is editing, in the space of whatever it is editing.
///
/// Not a `Color`: that is eight bits a channel and cannot hold 2.4, which a
/// scene-linear HDR tint legitimately is. [clipped] is the same colour as
/// something to *draw* — every swatch on screen is a display colour, whatever
/// the numbers behind it say.
@immutable
class PickedColour {
  final double r, g, b;

  const PickedColour(this.r, this.g, this.b);

  PickedColour.of(Color colour)
      : r = colour.r,
        g = colour.g,
        b = colour.b;

  /// The colour as it can be shown: each channel clamped into 0–1. Anything
  /// outside that is not a colour a screen has.
  Color get clipped => documentColour(
        (r.clamp(0.0, 1.0) * 255).round(),
        (g.clamp(0.0, 1.0) * 255).round(),
        (b.clamp(0.0, 1.0) * 255).round(),
        0xff,
      );

  bool get outOfGamut => r < 0 || g < 0 || b < 0 || r > 1 || g > 1 || b > 1;

  PickedColour get onScreen =>
      PickedColour(screenOf(r), screenOf(g), screenOf(b));

  PickedColour get inLinear =>
      PickedColour(linearOf(r), linearOf(g), linearOf(b));

  /// The brightest channel, or 1 — the factor the square and the strip are read
  /// through, so an over-range colour still has a place on them.
  double get gain {
    final peak = math.max(r, math.max(g, b));
    return peak > 1 ? peak : 1;
  }

  /// Where the square and the strip put this colour: divided down by its own
  /// peak, so an over-range colour still lands somewhere on them. Read from
  /// the channels themselves rather than rounded to bytes: near black a byte
  /// is a large share of a channel, so dragging a number moved the ring and
  /// the hue in jumps.
  Hsv get hsv {
    final peak = gain;
    return rgbToHsv(Color.from(
      alpha: 1,
      red: (r / peak).clamp(0.0, 1.0),
      green: (g / peak).clamp(0.0, 1.0),
      blue: (b / peak).clamp(0.0, 1.0),
    ));
  }

  @override
  bool operator ==(Object other) =>
      other is PickedColour && other.r == r && other.g == g && other.b == b;

  @override
  int get hashCode => Object.hash(r, g, b);

  @override
  String toString() => 'PickedColour($r, $g, $b)';
}

/// The project's colour shelf as the picker needs it: the colours it holds,
/// and the one way to change them (docs/07 §6.1).
///
/// **The whole list, not an add and a remove**, because that is the engine's
/// op: keeping a colour is the list with one more, forgetting one is the list
/// with one fewer, and each is a single undo step in the project.
///
/// The engine's own swatches rather than plain colours, so the alpha and the
/// optional name a `.lum` carries survive an edit made here — the picker edits
/// neither, and rebuilding the list from colours alone would quietly drop both.
@immutable
class SwatchShelf {
  final List<BridgeSwatch> swatches;
  final ValueChanged<List<BridgeSwatch>> write;

  const SwatchShelf(this.swatches, this.write);

  /// The open project's shelf, or null when no project is open — and then the
  /// picker draws no strip at all.
  ///
  /// Read when the picker opens, which is a click, never a rebuild: a shelf is
  /// a handful of colours, so there is nothing to cache. Anything at all going
  /// wrong across the seam reads as "no shelf", because a picker that will not
  /// open is a worse answer than a picker without its strip.
  static SwatchShelf? open() {
    try {
      final project = LumitBridgeState.getCurrentProject();
      if (project == null) return null;
      return SwatchShelf(
        project.projectSwatches(),
        (swatches) => project.setProjectSwatches(swatches: swatches),
      );
    } catch (_) {
      return null;
    }
  }
}

const double _pickerWidth = 232;
const double _squareHeight = 150;
const double _stripHeight = 16;

/// Open the colour picker near [position], seeded with [initial].
///
/// **The result is not returned — it is applied as it changes.** [onPreview]
/// fires continuously while a drag is in flight (the same live-preview tick an
/// effect row's drag sends) and [onCommit] fires once each time a change
/// settles: a drag released, a number typed, a preset clicked, Apply pressed.
/// So closing the picker — by Apply, by Escape, or by clicking away from it —
/// needs nothing at all: what is applied is already what the picker last
/// settled on. Cancel commits [initial] back.
///
/// [scale] says what the three numbers mean, and [min]/[max] are the
/// parameter's own declared bounds — a colour that may reach 4 in linear light
/// says so, and the fields let it. Both are ignored under [ColourScale.bytes],
/// which is 0–255 by definition.
///
/// [presets] draws an optional row of quick swatches inside the popup. The
/// future completes when the picker closes, for a caller that wants to know.
///
/// [shelf] is the project's own colour shelf, and defaults to the open
/// project's — so no call site has to pass one, and a picker opened with no
/// project open simply has no strip. A test hands one in.
Future<void> showColourPicker({
  required BuildContext context,
  required Offset position,
  required PickedColour initial,
  required ValueChanged<PickedColour> onCommit,
  ValueChanged<PickedColour>? onPreview,
  ColourScale scale = ColourScale.bytes,
  double min = 0,
  double max = 1,
  List<Color> presets = const [],
  SwatchShelf? shelf,
  PaletteChoice? palettes,
  bool linear = false,
  VoidCallback? onStart,
  ValueNotifier<(Object, PickedColour)>? turned,
  bool passes = false,
}) async {
  shelf ??= SwatchShelf.open();
  PickedColour? unsettled;
  ProjectReference? step;
  LumitState? app;
  try {
    app = Provider.of<LumitState>(context, listen: false);
  } catch (_) {}
  void endStep() {
    step?.endUndoGroup();
    step = null;
    if (app?.closeOpenStep == endStep) app?.closeOpenStep = null;
  }

  final settle = onCommit;
  if (onPreview case final preview?) {
    onPreview = (p) {
      unsettled = p;
      preview(p);
    };
    onCommit = (p) {
      unsettled = null;
      settle(p);
    };
  } else {
    PickedColour? written;
    onPreview = (p) {
      written = p;
      if (step == null) {
        try {
          final project = LumitBridgeState.getCurrentProject();
          project?.beginUndoGroup();
          step = project;
          app?.closeOpenStep = endStep;
        } catch (_) {}
      }
      settle(p);
    };
    onCommit = (p) {
      if (p != written) settle(p);
      written = null;
      endStep();
    };
  }
  // A scene-linear colour is chosen as the Viewer shows it: the picker works
  // on the screen's values, and only what it hands back is carried to linear.
  // So a hex typed, or a colour taken with the eyedropper, is the colour seen.
  if (linear) {
    final commit = onCommit, preview = onPreview;
    initial = initial.onScreen;
    onCommit = (p) => commit(p.inLinear);
    onPreview = (p) => preview(p.inLinear);
    min = screenOf(min);
    max = screenOf(max);
  }
  var last = initial, live = false;
  final commit = onCommit, preview = onPreview;
  onCommit = (p) {
    if (!live && p == last) return;
    if (!live) onStart?.call();
    last = p;
    live = false;
    commit(p);
  };
  onPreview = (p) {
    if (!live) onStart?.call();
    live = true;
    preview(p);
  };
  // The workspace keeps the recent colours. A host with no workspace above
  // it, a bare test, has no row of them.
  Workspace? workspace;
  try {
    workspace = Provider.of<LumitUiState>(context, listen: false).workspace;
  } catch (_) {}
  palettes ??= PaletteChoice.open(workspace);
  void turn() {
    final (_, colour) = turned!.value;
    last = linear ? colour.onScreen : colour;
    live = false;
  }

  turned?.addListener(turn);
  await showLumitPopup<PickedColour>(
    context: context,
    position: position,
    passes: passes,
    builder: (close) => FloatSurface(
      // No shadow: the eyedropper reads the screen right beside the picker,
      // and a shadow there would darken the colour it takes.
      shadow: false,
      // An explicit inner width bounds the stretched column — a float in the
      // overlay has unbounded width, which otherwise crashes on layout
      // (the BareDropdown note in controls.dart).
      child: SizedBox(
        width: _pickerWidth,
        child: _ColourPickerBody(
          initial: initial,
          presets: presets,
          shelf: shelf,
          palettes: palettes,
          recents: [
            for (final c in workspace?.recentColours ?? const <List<double>>[])
              PickedColour(c[0], c[1], c[2]),
          ],
          onApplied: (c) => workspace?.rememberColour(c.r, c.g, c.b),
          scale: scale,
          min: min,
          max: max,
          linear: linear,
          turned: turned,
          onPreview: onPreview!,
          onCommit: onCommit,
          onClose: () => close(null),
        ),
      ),
    ),
  );
  turned?.removeListener(turn);
  if (unsettled case final p?) settle(p);
  endStep();
}

void _asOneEdit(BuildContext context, VoidCallback edit) =>
    context.mounted ? ValueEditScope.through(context, true, edit) : edit();

class ColourPickerTap extends StatefulWidget {
  final PickedColour initial;
  final ValueChanged<PickedColour> onPicked;
  final ValueChanged<PickedColour>? onPreview;
  final ColourScale scale;
  final double min;
  final double max;
  final bool linear;
  final RenderObject? Function()? beside;
  final Object? subject;
  final Widget child;

  const ColourPickerTap({
    super.key,
    required this.initial,
    required this.onPicked,
    this.onPreview,
    this.scale = ColourScale.bytes,
    this.min = 0,
    this.max = 1,
    this.linear = false,
    this.beside,
    this.subject,
    required this.child,
  });

  @override
  State<ColourPickerTap> createState() => ColourPickerTapState();
}

class ColourPickerTapState extends State<ColourPickerTap> {
  late ColourPickerTap _at = widget;
  ValueNotifier<(Object, PickedColour)>? _turned;
  late PickedColour _sent;

  @override
  void didUpdateWidget(ColourPickerTap oldWidget) {
    super.didUpdateWidget(oldWidget);
    final turned = _turned;
    if (turned == null || widget.subject == null) return;
    final now = widget.initial;
    if (widget.subject == oldWidget.subject &&
        [now.r - _sent.r, now.g - _sent.g, now.b - _sent.b]
            .every((d) => d.abs() < 1e-3)) {
      return;
    }
    _sent = now;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_turned == turned) turned.value = (Object(), now);
    });
  }

  Future<void> open() async {
    final box = context.findRenderObject();
    if (box is! RenderBox || _turned != null) return;
    _sent = widget.initial;
    final turned = _turned = ValueNotifier((Object(), _sent));
    await showColourPicker(
      context: context,
      position: _beside() ?? box.localToGlobal(Offset(0, box.size.height + 4)),
      initial: widget.initial,
      scale: widget.scale,
      min: widget.min,
      max: widget.max,
      linear: widget.linear,
      onStart: () => _at = widget,
      turned: turned,
      passes: widget.subject != null,
      onPreview: widget.onPreview == null
          ? null
          : (p) =>
              _asOneEdit(context, () => _at.onPreview!(_sent = p)),
      onCommit: (p) => _asOneEdit(context, () => _at.onPicked(_sent = p)),
    );
    _turned = null;
    turned.dispose();
  }

  Offset? _beside() {
    final box = widget.beside?.call();
    final overlay = Overlay.of(context).context.findRenderObject();
    if (box is! RenderBox || overlay is! RenderBox) return null;
    Offset at(Offset p) => box.localToGlobal(p, ancestor: overlay);
    final wide = _pickerWidth + ThemeScope.of(context).theme.m.pad * 2;
    final from = at(Offset.zero);
    final right = at(Offset(box.size.width, 0)).dx + 4;
    final left = from.dx - 4 - wide;
    final x = right + wide <= overlay.size.width ? right : left;
    if (x < 0) return null;
    final rtl = Directionality.of(context) == TextDirection.rtl;
    return overlay.localToGlobal(Offset(rtl ? x + wide : x, from.dy));
  }

  @override
  Widget build(BuildContext context) => GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () =>
            _turned == null ? open() : closeLumitPopupsOver(context),
        child: widget.child,
      );
}

/// A colour chip that opens the picker above.
///
/// The chip itself, not the row it sits on: a caller supplies the label and the
/// width.
class ColourSwatchButton extends StatelessWidget {
  final Color colour;

  /// Called with each colour chosen. The picker applies as it goes, so this
  /// runs on every change and once more when the choice settles.
  final ValueChanged<PickedColour> onPicked;

  final ColourScale scale;

  /// The exact numbers the picker opens on, where [colour] is only what a
  /// screen can show of them: an over-white light, or a value that has not
  /// been rounded to a byte. Null opens on [colour].
  final PickedColour? initial;

  final double max;

  /// Called on every tick of a drag, to show it before it settles. Null calls
  /// [onPicked] for each.
  final ValueChanged<PickedColour>? onPreview;

  /// The colour its menu's Reset goes back to. Null leaves Reset off the
  /// menu, for a colour with no default of its own.
  final PickedColour? resetTo;

  /// Leave a right press to the row the chip sits in, whose own menu holds
  /// the colour's rows.
  final bool rowMenu;

  /// The colour is scene-linear light: the chip and the picker show it as the
  /// Viewer does ([showColourPicker]'s `linear`), and [colour] is read as
  /// the linear numbers rather than as what to draw.
  final bool linear;

  final Size size;

  final bool linked;

  final GlobalKey<ColourPickerTapState>? picker;
  final RenderObject? Function()? beside;
  final Object? subject;

  const ColourSwatchButton({
    super.key,
    this.picker,
    this.beside,
    this.subject,
    required this.colour,
    required this.onPicked,
    this.scale = ColourScale.bytes,
    this.initial,
    this.max = 1,
    this.onPreview,
    this.resetTo,
    this.rowMenu = false,
    this.linear = false,
    this.size = const Size(28, 18),
    this.linked = false,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final shown = linear
        ? (initial ?? PickedColour.of(colour)).onScreen.clipped
        : colour;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onSecondaryTapDown: rowMenu
          ? null
          : (d) => showColourWellMenu(context, d.globalPosition,
              current: initial ?? PickedColour.of(colour),
              onPicked: (p) => _asOneEdit(context, () => onPicked(p)),
              resetTo: resetTo,
              linear: linear),
      child: ColourPickerTap(
        key: picker,
        beside: beside,
        subject: subject,
        initial: initial ?? PickedColour.of(colour),
        scale: scale,
        max: max,
        linear: linear,
        onPreview: onPreview,
        onPicked: onPicked,
        child: HoverMark(
          swells: true,
          builder: (context, lit) => Container(
            width: size.width,
            height: size.height,
            decoration: BoxDecoration(
              color: shown,
              borderRadius: BorderRadius.circular(t.tokens.rSm),
              border: Border.all(color: swatchEdge(t, lit)),
            ),
            child: linked ? PaletteMark(on: shown) : null,
          ),
        ),
      ),
    );
  }
}

Color inkOn(LumitTheme t, Color fill) {
  final lit = t.textPrimary.computeLuminance() > t.surface0.computeLuminance();
  final (light, dark) =
      lit ? (t.textPrimary, t.surface0) : (t.surface0, t.textPrimary);
  return fill.computeLuminance() > 0.3 ? dark : light;
}

class PaletteMark extends StatelessWidget {
  final Color on;
  final LumitTheme? theme;

  const PaletteMark({super.key, required this.on, this.theme});

  @override
  Widget build(BuildContext context) => Center(
        child: LumitIcon(LumitIcons.link,
            size: 12, colour: inkOn(theme ?? ThemeScope.of(context).theme, on)),
      );
}

/// A swatch's edge, lit by [lit] as the pointer comes over it. A swatch is a
/// colour somebody chose and cannot brighten, so its edge does.
Color swatchEdge(LumitTheme t, double lit) =>
    Color.lerp(t.hairlineStrong, t.textPrimary, lit)!;

class _ColourPickerBody extends StatefulWidget {
  final PickedColour initial;
  final List<Color> presets;

  final SwatchShelf? shelf;
  final PaletteChoice? palettes;

  /// The last colours applied through the picker, newest first, and where the
  /// one this picker closes on is sent to join them.
  final List<PickedColour> recents;
  final ValueChanged<PickedColour> onApplied;
  final ColourScale scale;
  final double min, max;

  /// The colour is scene-linear, held here as the screen shows it: the 0–1
  /// numbers still read and take linear light, everything else the screen.
  final bool linear;

  /// A tick of a drag: show it, do not record it.
  final ValueChanged<PickedColour> onPreview;

  /// A change that has settled: one undoable edit.
  final ValueChanged<PickedColour> onCommit;

  final VoidCallback onClose;
  final ValueNotifier<(Object, PickedColour)>? turned;

  const _ColourPickerBody({
    required this.initial,
    required this.presets,
    required this.shelf,
    required this.palettes,
    required this.recents,
    required this.onApplied,
    required this.scale,
    required this.min,
    required this.max,
    required this.linear,
    required this.onPreview,
    required this.onCommit,
    required this.onClose,
    this.turned,
  });

  @override
  State<_ColourPickerBody> createState() => _ColourPickerBodyState();
}

class _ColourPickerBodyState extends State<_ColourPickerBody>
    implements TextSelectionGestureDetectorBuilderDelegate {
  final GlobalKey<EditableTextState> _hexKey = GlobalKey();
  @override
  GlobalKey<EditableTextState> get editableTextKey => _hexKey;
  @override
  bool get forcePressEnabled => false;
  @override
  bool get selectionEnabled => true;
  late final _hexGestures = TextFieldGestures(delegate: this, context: context);

  /// The chosen colour, in the scale being edited. Held as three channels
  /// rather than as hue/saturation/value because the channels are what the
  /// parameter stores and what the numbers show — and because a channel above
  /// white has no place on a 0–1 value dial.
  late PickedColour _colour;
  late PickedColour _was = widget.initial;

  /// Where the square and the strip put their rings, carried rather than
  /// worked back out of the channels, so a ring stays exactly where it was
  /// put. The hue is undefined for a grey and the saturation for black, so
  /// rebuilding them would throw the ring to red or to the left-hand corner.
  late Hsv _ring;
  late double _gain;
  late double _max = widget.max;

  late final TextEditingController _hexController;
  final FocusNode _hexFocus = FocusNode();

  /// The shelf as it stands, read once when the picker opened and kept in step
  /// here as colours are kept and forgotten — so the strip redraws without
  /// asking the engine again.
  late List<BridgeSwatch> _shelf;
  late List<KeptPalette> _palettes = widget.palettes?.project ?? const [];
  late String? _palette = widget.palettes?.chosen;

  @override
  void initState() {
    super.initState();
    _shelf = widget.shelf?.swatches ?? const [];
    widget.palettes?.library.then((kept) {
      if (mounted && kept.isNotEmpty) {
        setState(() => _palettes = [..._palettes, ...kept]);
      }
    });
    _colour = widget.initial;
    _ring = _colour.hsv;
    _gain = _colour.gain;
    _hexController = TextEditingController(text: formatHex(_colour.clipped));
    widget.turned?.addListener(_turn);
    _hexFocus.addListener(() {
      if (!_hexFocus.hasFocus) _commitHex();
    });
  }

  @override
  void dispose() {
    // Closed on a colour other than the one it opened with, by Apply, Escape
    // or a click away: that colour was applied, so it joins the recent ones.
    // Cancel puts the first colour back, and so adds nothing.
    if (_colour != _was) widget.onApplied(_colour);
    widget.turned?.removeListener(_turn);
    _hexController.dispose();
    _hexFocus.dispose();
    super.dispose();
  }

  void _turn() {
    final (_, colour) = widget.turned!.value;
    if (_colour != _was) widget.onApplied(_colour);
    _hexTyped = false;
    setState(() {
      _was = _colour = widget.linear ? colour.onScreen : colour;
      _max = [_max, _colour.r, _colour.g, _colour.b].reduce(math.max);
      _gain = _colour.gain;
      _ring = _ringFor(_colour);
      _hexController.text = formatHex(_colour.clipped);
    });
  }

  /// The ring for a colour arriving whole, keeping the carried hue for a grey
  /// and the carried saturation for black.
  Hsv _ringFor(PickedColour colour) {
    final (h, s, v) = colour.hsv;
    return (s > 0 ? h : _ring.$1, v > 0 ? s : _ring.$2, v);
  }

  void _syncHex() {
    if (!_hexFocus.hasFocus) _hexController.text = formatHex(_colour.clipped);
  }

  void _apply(PickedColour next, {required bool settled, required Hsv ring}) {
    final clamped = PickedColour(
      next.r.clamp(widget.min, _max),
      next.g.clamp(widget.min, _max),
      next.b.clamp(widget.min, _max),
    );
    setState(() {
      _ring = ring;
      _colour = clamped;
      _syncHex();
    });
    settled ? widget.onCommit(clamped) : widget.onPreview(clamped);
  }

  /// A colour chosen on the square or the strip, in 0–1, multiplied back up by
  /// whatever the colour was over-range by.
  void _fromHsv(double h, double s, double v, {required bool settled}) {
    final gain = _gain;
    final (r, g, b) = hsvToChannels(h, s, v);
    _apply(
      PickedColour(r * gain, g * gain, b * gain),
      settled: settled,
      ring: (h, s, v),
    );
  }

  void _setSV(Offset local, {required bool settled}) {
    final hsv = _ring;
    _fromHsv(
      hsv.$1,
      (local.dx / _pickerWidth).clamp(0.0, 1.0),
      1 - (local.dy / _squareHeight).clamp(0.0, 1.0),
      settled: settled,
    );
  }

  void _setHue(Offset local, {required bool settled}) {
    final hsv = _ring;
    _fromHsv(
      (local.dx / _pickerWidth).clamp(0.0, 1.0) * 360,
      hsv.$2,
      hsv.$3,
      settled: settled,
    );
  }

  void _setColour(PickedColour colour, {required bool settled}) {
    _gain = colour.gain;
    _apply(colour, settled: settled, ring: _ringFor(colour));
  }

  void _setChannel(int index, double value, {required bool settled}) {
    final v = widget.scale == ColourScale.bytes
        ? value / 255
        : widget.linear
            ? screenOf(value)
            : value;
    _setColour(
      PickedColour(
        index == 0 ? v : _colour.r,
        index == 1 ? v : _colour.g,
        index == 2 ? v : _colour.b,
      ),
      settled: settled,
    );
  }

  /// Live-parse while the user types: update the pick on a valid hex, leaving
  /// the field text alone so the caret does not jump.
  bool _hexTyped = false;

  void _onHexTyped(String text) {
    _hexTyped = true;
    final parsed = parseHex(text);
    if (parsed == null) return;
    setState(() {
      _colour = PickedColour.of(parsed);
      _gain = 1;
      _ring = _ringFor(_colour);
    });
    widget.onPreview(_colour);
  }

  void _commitHex() {
    final typed = _hexTyped;
    final parsed = typed ? parseHex(_hexController.text) : null;
    _hexTyped = false;
    if (parsed != null) {
      _setColour(PickedColour.of(parsed), settled: true);
    } else if (typed) {
      widget.onCommit(_colour);
    }
    _hexController.text = formatHex(_colour.clipped);
  }

  double _shown(double channel) => widget.scale == ColourScale.bytes
      ? (channel * 255).roundToDouble()
      : widget.linear
          ? linearOf(channel)
          : channel;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final bytes = widget.scale == ColourScale.bytes;
    final hsv = _ring;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            _channelField(t, 'R', 0, _colour.r),
            const SizedBox(width: 4),
            _channelField(t, 'G', 1, _colour.g),
            const SizedBox(width: 4),
            _channelField(t, 'B', 2, _colour.b),
          ],
        ),
        const SizedBox(height: 8),
        GestureDetector(
          supportedDevices: dragDevices,
          key: const Key('colour-picker-square'),
          behavior: HitTestBehavior.opaque,
          onTapDown: (d) => _setSV(d.localPosition, settled: false),
          onTapUp: (_) => widget.onCommit(_colour),
          onPanStart: (d) => _setSV(d.localPosition, settled: false),
          onPanUpdate: (d) => _setSV(d.localPosition, settled: false),
          onPanEnd: (_) => widget.onCommit(_colour),
          child: SizedBox(
            width: _pickerWidth,
            height: _squareHeight,
            child: CustomPaint(
              painter: _SvSquarePainter(hue: hsv.$1, s: hsv.$2, v: hsv.$3),
            ),
          ),
        ),
        const SizedBox(height: 8),
        GestureDetector(
          supportedDevices: dragDevices,
          key: const Key('colour-picker-strip'),
          behavior: HitTestBehavior.opaque,
          onTapDown: (d) => _setHue(d.localPosition, settled: false),
          onTapUp: (_) => widget.onCommit(_colour),
          onPanStart: (d) => _setHue(d.localPosition, settled: false),
          onPanUpdate: (d) => _setHue(d.localPosition, settled: false),
          onPanEnd: (_) => widget.onCommit(_colour),
          child: SizedBox(
            width: _pickerWidth,
            height: _stripHeight,
            child: CustomPaint(painter: _HueStripPainter(hue: hsv.$1)),
          ),
        ),
        const SizedBox(height: 8),
        Row(
          children: [
            _beforeAndAfter(t),
            const Spacer(),
            _dropper(t),
            const SizedBox(width: 6),
            _hexField(t),
          ],
        ),
        // A colour outside 0–1 has no screen value and no hex: the swatch and
        // the box above are both standing in for it, and saying so is better
        // than letting them read as the truth.
        if (!bytes && _colour.outOfGamut) ...[
          const SizedBox(height: 4),
          Text(
            l10n.colourOutsideRange,
            key: const Key('colour-picker-clipped'),
            style: t.small.copyWith(color: t.textMuted),
          ),
        ],
        if (widget.presets.isNotEmpty) ...[
          const SizedBox(height: 8),
          _presetRow(t),
        ],
        if (widget.recents.isNotEmpty || widget.shelf != null) ...[
          const SizedBox(height: 8),
          _shelfStrip(t),
        ],
        if (_palettes.isNotEmpty) ..._paletteStrip(t),
        const SizedBox(height: 8),
        Row(
          mainAxisAlignment: MainAxisAlignment.end,
          children: [
            HouseButton(
              key: const Key('colour-picker-cancel'),
              small: true,
              onPressed: () {
                // Put back what the picker opened with: the live changes have
                // already landed, so closing alone would keep them.
                _colour = _was;
                widget.onCommit(_was);
                widget.onClose();
              },
              child: Text(l10n.cancel),
            ),
            const SizedBox(width: 6),
            HouseButton(
              key: const Key('colour-picker-apply'),
              small: true,
              onPressed: () {
                widget.onCommit(_colour);
                widget.onClose();
              },
              child: Text(l10n.apply),
            ),
          ],
        ),
      ],
    );
  }

  Widget _channelField(LumitTheme t, String label, int index, double channel) {
    final bytes = widget.scale == ColourScale.bytes;
    return Expanded(
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(label, style: t.small.copyWith(color: t.textMuted)),
          const SizedBox(width: 3),
          Expanded(
            child: DragValueField(
              key: Key('colour-picker-$label'),
              value: _shown(channel),
              min: bytes ? 0 : _shown(widget.min),
              max: bytes ? 255 : _shown(_max),
              // A byte steps by one; a unit channel by a hundredth, so black to
              // white is a comfortable drag rather than a twitch.
              speed: bytes ? 1 : 0.01,
              decimals: bytes ? 0 : 3,
              fill: t.surface0,
              onChanged: (v) => _setChannel(index, v.toDouble(), settled: true),
              stageLive: false,
              onChangeLive: (v) =>
                  _setChannel(index, v.toDouble(), settled: false),
              onChangeEnd: (v) =>
                  _setChannel(index, v.toDouble(), settled: true),
            ),
          ),
        ],
      ),
    );
  }

  Widget _beforeAndAfter(LumitTheme t) => Container(
        key: const Key('colour-picker-before-after'),
        height: 18,
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(t.tokens.rSm),
          border: Border.all(color: t.hairlineStrong),
        ),
        clipBehavior: Clip.antiAlias,
        child: Row(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            LumitTooltip(
              message: l10n.colourPickerWas,
              child: GestureDetector(
                key: const Key('colour-picker-was'),
                behavior: HitTestBehavior.opaque,
                onTap: () => _setColour(_was, settled: true),
                child: SizedBox(
                  width: 28,
                  child: ColoredBox(color: _was.clipped),
                ),
              ),
            ),
            LumitTooltip(
              message: l10n.colourPickerNow,
              child: SizedBox(
                width: 28,
                child: ColoredBox(color: _colour.clipped),
              ),
            ),
          ],
        ),
      );

  /// The eyedropper: a colour taken off anything in the window — the Viewer,
  /// a panel, a swatch — by a click (widgets/screen_dropper.dart). What is
  /// read is the colour on screen, which is what the picker works in, so it is
  /// taken as it is: a scene-linear colour is carried back to linear light
  /// only on its way out, and shows in the picture as the very colour it was
  /// taken from.
  Widget _dropper(LumitTheme t) => LumitTooltip(
        message: l10n.tipSampleFromViewer,
        child: GestureDetector(
          key: const Key('colour-picker-dropper'),
          behavior: HitTestBehavior.opaque,
          onTap: () async {
            final picked = await pickColourOnScreen(context);
            if (picked == null || !mounted) return;
            _setColour(PickedColour.of(picked), settled: true);
          },
          child: HoverMark(
            swells: true,
            builder: (context, over) => SizedBox(
              width: 18,
              height: 18,
              child: Center(
                child: LumitIcon(
                  LumitIcons.eyedropper,
                  size: iconSize,
                  colour: Color.lerp(t.textSecondary, t.textPrimary, over),
                ),
              ),
            ),
          ),
        ),
      );

  Widget _hexField(LumitTheme t) => Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text('#', style: t.small),
          const SizedBox(width: 2),
          SizedBox(
            width: 72,
            child: _hexGestures.buildGestureDetector(
              child: Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
                decoration: t.m.wellFace(focused: _hexFocus.hasFocus),
                child: EditableText(
                  key: _hexKey,
                  controller: _hexController,
                  focusNode: _hexFocus,
                  style: t.bodyPrimary,
                  cursorColor: t.accent,
                  backgroundCursorColor: t.surface2,
                  selectionColor: t.accent.withValues(alpha: 0.5),
                  // Fold a valid hex into the pick as it is typed, without
                  // reformatting the field mid-entry; focus loss then snaps
                  // it to canonical form and commits.
                  onChanged: _onHexTyped,
                  onSubmitted: (_) => _commitHex(),
                ),
              ),
            ),
          ),
        ],
      );

  /// Keep the shelf and send it, which is one op and one undo step.
  void _writeShelf(List<BridgeSwatch> next) {
    setState(() => _shelf = next);
    widget.shelf?.write(next);
  }

  /// The last eight colours applied anywhere, newest first, the colours kept
  /// for this project, then the plus that keeps the one being edited. A click
  /// applies a colour; a right-click or a long press on a kept one offers to
  /// forget it.
  Widget _shelfStrip(LumitTheme t) => Wrap(
        key: const Key('colour-picker-shelf'),
        spacing: 4,
        runSpacing: 4,
        children: [
          for (final (i, colour) in widget.recents.indexed)
            if (!_shelf.any((s) => PickedColour(s.r, s.g, s.b) == colour))
              LumitTooltip(
                message: l10n.swatchRecent,
                child: _chip(t, Key('colour-picker-recent-$i'), colour),
              ),
          for (var i = 0; i < _shelf.length; i++)
            _chip(
              t,
              Key('colour-picker-shelf-$i'),
              PickedColour(_shelf[i].r, _shelf[i].g, _shelf[i].b),
              onMenu: (at) => _forgetMenu(at, i),
            ),
          if (widget.shelf != null)
            LumitTooltip(
              message: l10n.swatchKeep,
              child: GestureDetector(
                key: const Key('colour-picker-shelf-add'),
                onTap: () => _writeShelf([
                  ..._shelf,
                  BridgeSwatch(
                    r: _colour.r,
                    g: _colour.g,
                    b: _colour.b,
                    a: 1,
                    name: '',
                  ),
                ]),
                child: HoverMark(
                  swells: true,
                  builder: (context, lit) => Container(
                    width: 18,
                    height: 18,
                    alignment: Alignment.center,
                    decoration: BoxDecoration(
                      color: t.surface0,
                      borderRadius: BorderRadius.circular(t.tokens.rSm),
                      border: Border.all(color: swatchEdge(t, lit)),
                    ),
                    // The symbol, like the '#' beside the hex field: a mark, not
                    // a word, so it is not a translated string.
                    child: Text('+',
                        style: t.small.copyWith(
                            color: Color.lerp(t.textMuted, t.textPrimary, lit))),
                  ),
                ),
              ),
            ),
        ],
      );

  /// One colour to click: a kept one on the shelf, which has a menu, or a
  /// recent one, which has none.
  Widget _chip(LumitTheme t, Key key, PickedColour colour,
          {ValueChanged<Offset>? onMenu}) =>
      GestureDetector(
        key: key,
        onTap: () => _setColour(colour, settled: true),
        onSecondaryTapDown:
            onMenu == null ? null : (d) => onMenu(d.globalPosition),
        onLongPressStart:
            onMenu == null ? null : (d) => onMenu(d.globalPosition),
        child: HoverMark(
          swells: true,
          builder: (context, lit) => Container(
            width: 18,
            height: 18,
            decoration: BoxDecoration(
              color: colour.clipped,
              borderRadius: BorderRadius.circular(t.tokens.rSm),
              border: Border.all(color: swatchEdge(t, lit)),
            ),
          ),
        ),
      );

  /// The one thing a kept colour offers: forgetting it. On the ordinary popup
  /// chain, so a click anywhere else takes it down.
  void _forgetMenu(Offset at, int index) {
    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) => FloatSurface(
        child: IntrinsicWidth(
          child: MenuRow(
            key: const Key('colour-picker-shelf-forget'),
            onPressed: () {
              close(null);
              _writeShelf([..._shelf]..removeAt(index));
            },
            child: Text(l10n.swatchForget),
          ),
        ),
      ),
    );
  }

  List<Widget> _paletteStrip(LumitTheme t) {
    final shown = _palettes.firstWhere((p) => p.key == _palette,
        orElse: () => _palettes.first);
    return [
      const SizedBox(height: 8),
      BareDropdown<KeptPalette>(
        key: const Key('colour-picker-palette'),
        value: shown,
        options: _palettes,
        label: (p) => p.name,
        group: (p) => p.inLibrary ? l10n.assetsLibrary : l10n.panelProject,
        onChanged: (p) {
          setState(() => _palette = p.key);
          widget.palettes?.choose(p.key);
        },
      ),
      if (shown.colours.isNotEmpty) ...[
        const SizedBox(height: 4),
        Wrap(spacing: 4, runSpacing: 4, children: [
          for (final (i, c) in shown.colours.indexed)
            LumitTooltip(
              message: c.name.isEmpty
                  ? '#${formatHex(PickedColour(c.r, c.g, c.b).clipped)}'
                  : c.name,
              child: _chip(t, Key('colour-picker-palette-$i'),
                  PickedColour(c.r, c.g, c.b)),
            ),
        ]),
      ],
    ];
  }

  Widget _presetRow(LumitTheme t) => Row(
        children: [
          for (final c in widget.presets)
            Padding(
              padding: const EdgeInsets.only(right: 4),
              child: GestureDetector(
                onTap: () => _setColour(PickedColour.of(c), settled: true),
                child: HoverMark(
                  swells: true,
                  builder: (context, lit) => Container(
                    width: 18,
                    height: 18,
                    decoration: BoxDecoration(
                      color: c,
                      borderRadius:
                          BorderRadius.circular(t.tokens.rSm),
                      border: Border.all(color: swatchEdge(t, lit)),
                    ),
                  ),
                ),
              ),
            ),
        ],
      );
}

class _SvSquarePainter extends CustomPainter {
  final double hue, s, v;
  const _SvSquarePainter({required this.hue, required this.s, required this.v});

  @override
  void paint(Canvas canvas, Size size) {
    final rect = Offset.zero & size;
    final white = documentColour(0xff, 0xff, 0xff, 0xff);
    final pureHue = hsvToRgb(hue, 1, 1);
    final transparent = documentColour(0, 0, 0, 0);
    final black = documentColour(0, 0, 0, 0xff);

    canvas.drawRect(
      rect,
      Paint()
        ..shader = LinearGradient(colors: [white, pureHue]).createShader(rect),
    );
    canvas.drawRect(
      rect,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [transparent, black],
        ).createShader(rect),
    );

    final cx = (s * size.width).clamp(0.0, size.width);
    final cy = ((1 - v) * size.height).clamp(0.0, size.height);
    _drawRing(canvas, Offset(cx, cy));
  }

  @override
  bool shouldRepaint(_SvSquarePainter old) =>
      old.hue != hue || old.s != s || old.v != v;
}

class _HueStripPainter extends CustomPainter {
  final double hue;
  const _HueStripPainter({required this.hue});

  @override
  void paint(Canvas canvas, Size size) {
    final rect = Offset.zero & size;
    final stops = [
      for (var h = 0; h <= 360; h += 60) hsvToRgb(h.toDouble(), 1, 1),
    ];
    canvas.drawRect(
      rect,
      Paint()..shader = LinearGradient(colors: stops).createShader(rect),
    );
    final cx = (hue / 360 * size.width).clamp(0.0, size.width);
    _drawRing(canvas, Offset(cx, size.height / 2));
  }

  @override
  bool shouldRepaint(_HueStripPainter old) => old.hue != hue;
}

void _drawRing(Canvas canvas, Offset centre) {
  final black = documentColour(0, 0, 0, 0xff);
  final white = documentColour(0xff, 0xff, 0xff, 0xff);
  canvas.drawCircle(
    centre,
    5.5,
    Paint()
      ..color = black
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2.5,
  );
  canvas.drawCircle(
    centre,
    5.5,
    Paint()
      ..color = white
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5,
  );
}
