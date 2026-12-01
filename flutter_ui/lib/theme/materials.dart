import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import 'style_sheet.dart';
import 'theme.dart';

enum CurrentMark { underline, chip }

enum SectionMark { rule, pill }

class TimelineLook {
  final Color ground, outside, seam, grid;
  final double trayInset, trayRadius, rowRadius;
  final double barInset, barHeight, barRadius;
  final double barTint, barTintSelected;
  final double barSolid, barSolidSelected, barInk;
  final double barEdge, barRing;
  final double stem;
  final Size head;
  final bool headRound;
  final double markerRadius;

  TimelineLook._(Materials m)
      : this._of(
          m,
          m.t.shape == ThemeShape.lantern,
          m.t.mode == ThemeMode2.dark,
          m.t.density.laneRow,
        );

  TimelineLook._of(Materials m, bool lantern, bool dark, double row)
      : ground = m.laneGround,
        outside = Color.lerp(m.laneGround, m.ground, 0.6)!,
        seam = lantern ? m.inkAt(0) : m.line,
        grid = lantern ? m.inkAt(0) : m.line.withValues(alpha: m.line.a * 0.7),
        trayInset = lantern ? m.pad : 0,
        trayRadius = lantern ? math.max(0, m.rLg - m.pad) : 0,
        rowRadius = lantern ? m.rSm : 0,
        barInset = lantern ? (row - 18) / 2 : 2,
        barHeight = lantern ? 18 : row - 4,
        barRadius = m.rSm,
        barTint = lantern ? (dark ? 0.32 : 0.38) : (dark ? 0.26 : 0.34),
        barTintSelected =
            lantern ? (dark ? 0.50 : 0.56) : (dark ? 0.46 : 0.54),
        barSolid = lantern ? 0 : (dark ? 0.45 : 0.55),
        barSolidSelected = lantern ? 0 : (dark ? 0.53 : 0.78),
        barInk = lantern ? 0.6 : 0.85,
        barEdge = lantern ? 0 : 2,
        barRing = lantern ? 1.5 : 1,
        stem = lantern ? 1.5 : 1,
        head = lantern ? const Size(11, 11) : const Size(9, 10),
        headRound = lantern,
        markerRadius =
            lantern ? ShapeTokens.stadium : math.max(0, m.rSm - 1);
}

class Materials {
  static double pixelRatio = 1;

  late final TimelineLook timeline = TimelineLook._(this);

  late final Color laneGround =
      StyleSheet.current?.root(t, 'lane').background ?? sunk;

  final LumitTheme t;

  final Color ground, sunk, panel, raised, overlay, surround;
  final Color ink, line, lineStrong, wash, fill, press;
  final Color accentLine;
  final Color wellLine, separator;
  final Color knob;

  final double rSm, rMd, rLg, rAction, pad;
  final double edge;

  final List<BoxShadow> cardShadow;
  final List<BoxShadow> raisedShadow;
  final List<BoxShadow> raisedHoverShadow;
  final List<BoxShadow> primaryShadow;
  final List<BoxShadow> popShadow;
  final List<BoxShadow> dialogShadow;
  final List<BoxShadow> tipShadow;
  final List<BoxShadow> knobShadow;

  final CurrentMark currentMark;
  final SectionMark sectionMark;

  Materials._({
    required this.t,
    required this.ground,
    required this.wash,
    required this.fill,
    required this.press,
    required this.accentLine,
    required this.wellLine,
    required this.separator,
    required this.edge,
    required this.cardShadow,
    required this.raisedShadow,
    required this.raisedHoverShadow,
    required this.primaryShadow,
    required this.popShadow,
    required this.dialogShadow,
    required this.currentMark,
    required this.sectionMark,
  })  : sunk = t.surface0,
        panel = t.surface1,
        raised = t.surface2,
        overlay = t.surface3,
        surround = t.viewerSurround,
        ink = t.textPrimary,
        line = t.hairline,
        lineStrong = t.hairlineStrong,
        rSm = t.tokens.rSm,
        rMd = t.tokens.rMd,
        rLg = t.tokens.rLg,
        rAction = t.tokens.rAction,
        pad = t.tokens.pad,
        knob = t.mode == ThemeMode2.dark
            ? t.textPrimary
            : const Color(0xffffffff),
        knobShadow = [
          _drop(1, 2, 0, 0.4),
          BoxShadow(color: _black(0.35), spreadRadius: 0.5 / pixelRatio),
        ],
        tipShadow = [_drop(4, 12, -4, 0.5)];

  factory Materials(LumitTheme t) {
    final dark = t.mode == ThemeMode2.dark;
    final lantern = t.shape == ThemeShape.lantern;
    final edge = t.tokens.edge ??
        (lantern ? 1.0 : (1 / pixelRatio).clamp(0.5, 1.0).toDouble());
    Color ink(double a) => t.textPrimary.withValues(alpha: a);
    BoxShadow ring(Color c) => BoxShadow(color: c, spreadRadius: edge);
    List<BoxShadow> cast(Color rim, List<BoxShadow> drops) =>
        [...drops.reversed, ring(rim)];
    final ground = t.tokens.roomed
        ? t.room
        : _shift(t.surface0, dark ? -6 : -20);
    final hsl = HSLColor.fromColor(t.accent);
    final lift = (0.5 - hsl.lightness).clamp(0.0, 0.2);
    final accentLine = dark
        ? hsl
            .withLightness(hsl.lightness + lift)
            .withSaturation(hsl.saturation * (1 - 1.5 * lift))
            .toColor()
        : Color.lerp(t.accent, _black(1), 0.07)!;
    Materials of({
      required double well,
      required Color separator,
      List<BoxShadow> card = const [],
      required List<BoxShadow> raised,
      required List<BoxShadow> raisedHover,
      List<BoxShadow> primary = const [],
      required List<BoxShadow> pop,
      required List<BoxShadow> dialog,
    }) =>
        Materials._(
          t: t,
          ground: ground,
          wash: ink(dark ? 0.045 : 0.04),
          fill: ink(dark ? 0.09 : 0.075),
          press: ink(dark ? 0.13 : 0.12),
          accentLine: accentLine,
          wellLine: ink(well),
          separator: separator,
          edge: edge,
          cardShadow: t.tokens.cardShadow ?? card,
          raisedShadow: raised,
          raisedHoverShadow: raisedHover,
          primaryShadow: primary,
          popShadow: pop,
          dialogShadow: dialog,
          currentMark: lantern ? CurrentMark.chip : CurrentMark.underline,
          sectionMark: lantern ? SectionMark.pill : SectionMark.rule,
        );
    return switch ((lantern, dark)) {
      (false, true) => of(
          well: 0.10,
          separator: t.hairlineStrong,
          raised: cast(ink(0.14), [_drop(1, 2, 0, 0.35)]),
          raisedHover: cast(ink(0.24), [_drop(1, 2, 0, 0.35)]),
          pop: cast(ink(0.16), [_drop(12, 28, -8, 0.6), _drop(2, 6, -2, 0.4)]),
          dialog: cast(ink(0.16), [_drop(24, 48, -12, 0.6)]),
        ),
      (false, false) => of(
          well: 0.14,
          separator: t.hairlineStrong,
          raised:
              cast(ink(0.16), [_drop(1, 1, -1, 0.12), _drop(1, 2, 0, 0.06)]),
          raisedHover:
              cast(ink(0.28), [_drop(1, 1, -1, 0.12), _drop(1, 3, 0, 0.08)]),
          pop:
              cast(ink(0.14), [_drop(12, 28, -8, 0.2), _drop(2, 6, -2, 0.08)]),
          dialog: cast(ink(0.14), [_drop(24, 48, -12, 0.24)]),
        ),
      (true, true) => of(
          well: 0.07,
          separator: t.hairline,
          card: cast(ink(0.06), [_drop(1, 2, 0, 0.5), _drop(12, 28, -12, 0.7)]),
          raised:
              cast(ink(0.08), [_drop(1, 2, 0, 0.45), _drop(2, 6, -2, 0.35)]),
          raisedHover:
              cast(ink(0.14), [_drop(1, 2, 0, 0.45), _drop(4, 10, -2, 0.4)]),
          primary: [_drop(1, 2, 0, 0.4)],
          pop:
              cast(ink(0.10), [_drop(18, 40, -12, 0.7), _drop(4, 12, -4, 0.4)]),
          dialog: cast(ink(0.10), [_drop(24, 56, -12, 0.7)]),
        ),
      (true, false) => of(
          well: 0.09,
          separator: t.hairline,
          card: cast(
              _black(0.05), [_drop(1, 2, 0, 0.06), _drop(10, 24, -12, 0.18)]),
          raised: cast(
              _black(0.07), [_drop(1, 2, 0, 0.08), _drop(2, 8, -2, 0.06)]),
          raisedHover: cast(
              _black(0.11), [_drop(1, 2, 0, 0.08), _drop(4, 10, -2, 0.10)]),
          primary: [_drop(1, 2, 0, 0.18)],
          pop: cast(
              _black(0.06), [_drop(18, 40, -12, 0.22), _drop(4, 12, -4, 0.08)]),
          dialog: cast(_black(0.05), [_drop(24, 56, -12, 0.28)]),
        ),
    };
  }

  static Color _black(double a) => Color.fromRGBO(0, 0, 0, a);

  static Color _shift(Color c, int by) => Color.fromARGB(
        0xff,
        ((c.r * 255).round() + by).clamp(0, 255),
        ((c.g * 255).round() + by).clamp(0, 255),
        ((c.b * 255).round() + by).clamp(0, 255),
      );

  static BoxShadow _drop(double y, double blur, double spread, double a) =>
      BoxShadow(
        color: _black(a),
        offset: Offset(0, y),
        blurRadius: math.max(0, (blur / 2 - 0.5) / 0.57735),
        spreadRadius: spread,
      );

  Color inkAt(double a) => ink.withValues(alpha: a);

  Color get drop => ink;

  Color over(Color ground, double a) => Color.alphaBlend(inkAt(a), ground);

  double get trayRadius => math.max(rSm + pad, rAction);

  double get rowRadius => math.max(0, rLg - pad);

  double get markRadius => math.max(0, rSm - pad / 2);

  double get badgeRadius => rAction > rLg ? rAction : math.max(0, rSm - 1);

  double get rowInset => sectionMark == SectionMark.pill ? pad : 0;

  static Set<String> _names(Set<WidgetState> s) => {
        if (s.contains(WidgetState.hovered)) 'hover',
        if (s.contains(WidgetState.pressed)) 'pressed',
        if (s.contains(WidgetState.selected)) 'on',
        if (s.contains(WidgetState.disabled)) 'disabled',
        if (s.contains(WidgetState.focused)) 'focus',
      };

  PartStyle part(
    BuildContext context,
    String name, [
    Set<WidgetState> states = const {},
    Set<String> classes = const {},
  ]) =>
      partStyle(context, t, name, states: _names(states), classes: classes);

  static PartStyle _edgeOf(PartStyle s) => identical(s, PartStyle.none)
      ? s
      : PartStyle(
          borderColour: s.borderColour,
          borderWidth: s.borderWidth,
          radius: s.radius,
        );

  BoxDecoration _ring(Color colour, double width, double radius,
          [PartStyle style = PartStyle.none]) =>
      dress(
        BoxDecoration(
          borderRadius: BorderRadius.circular(radius),
          border: Border.all(color: colour, width: width),
        ),
        _edgeOf(style),
      );

  BoxDecoration focusRing({double? radius, bool inset = false}) =>
      BoxDecoration(
        borderRadius: BorderRadius.circular(radius ?? rAction),
        border: Border.all(
          color: accentLine,
          width: 1.5,
          strokeAlign: inset ? BorderSide.strokeAlignInside : 3,
        ),
      );

  BoxDecoration paneBox(
    BuildContext context, {
    bool card = true,
    PartStyle? style,
  }) =>
      dress(
        BoxDecoration(
          color: panel,
          borderRadius:
              card ? BorderRadius.circular(t.tokens.cardRadius) : null,
          boxShadow: card ? cardShadow : null,
        ),
        (style ?? part(context, 'pane')).fill,
      );

  BoxDecoration raisedBox(
    BuildContext context,
    Set<WidgetState> states, {
    bool primary = false,
    bool ghost = false,
    bool open = false,
    double? radius,
    PartStyle? style,
  }) {
    final hover = states.contains(WidgetState.hovered);
    final held = states.contains(WidgetState.pressed);
    final on = states.contains(WidgetState.selected);
    final Color colour;
    var shadow = const <BoxShadow>[];
    if (primary) {
      colour = held
          ? over(t.accentHover, 0.13)
          : hover
              ? t.accentHover
              : t.accent;
      shadow = primaryShadow;
    } else if (on) {
      colour = held || hover ? inkAt(0.17) : press;
    } else if (ghost) {
      colour = held
          ? press
          : hover
              ? wash
              : inkAt(0);
    } else {
      colour = over(
          raised,
          held
              ? 0.09
              : hover
                  ? 0.05
                  : 0);
      shadow = open
          ? [
              ...raisedHoverShadow.take(raisedHoverShadow.length - 1),
              BoxShadow(color: inkAt(0.3), spreadRadius: edge),
            ]
          : held || hover
              ? raisedHoverShadow
              : raisedShadow;
    }
    return dress(
      BoxDecoration(
        color: colour,
        borderRadius: BorderRadius.circular(radius ?? rAction),
        boxShadow: shadow,
      ),
      (style ??
              part(context, 'button', states, {if (primary) 'primary'}))
          .fill,
    );
  }

  BoxDecoration currentBox(
    BuildContext context,
    Set<WidgetState> states, {
    PartStyle? style,
  }) =>
      currentMark == CurrentMark.chip
          ? raisedBox(context,
              states.difference(const {WidgetState.selected}),
              style: style)
          : dress(
              BoxDecoration(
                color: states.contains(WidgetState.pressed) ? press : fill,
                borderRadius: BorderRadius.circular(rAction),
              ),
              (style ?? part(context, 'button', states)).fill,
            );

  BoxDecoration currentMarkBox() => currentMark == CurrentMark.chip
      ? BoxDecoration(
          color: raised,
          borderRadius: BorderRadius.circular(rAction),
          boxShadow: raisedShadow,
        )
      : BoxDecoration(
          color: fill,
          borderRadius: BorderRadius.circular(rAction),
          border: Border.all(color: line, width: edge),
        );

  BoxDecoration? raisedEdge(
    Set<WidgetState> states, {
    bool primary = false,
    double? radius,
    PartStyle style = PartStyle.none,
  }) {
    if (states.contains(WidgetState.focused) &&
        !states.contains(WidgetState.disabled)) {
      return focusRing(radius: radius);
    }
    if (states.contains(WidgetState.selected) && !primary) {
      return _ring(lineStrong, edge, radius ?? rAction, style);
    }
    return style.edge(BorderRadius.circular(radius ?? rAction));
  }

  BoxDecoration wellBox(
    BuildContext context,
    Set<WidgetState> states, {
    Color? fill,
    PartStyle? style,
  }) =>
      dress(
        BoxDecoration(
          color: fill ?? sunk,
          borderRadius: BorderRadius.circular(rSm),
        ),
        (style ?? part(context, 'well', states)).fill,
      );

  Decoration wellEdge(
    Set<WidgetState> states, {
    PartStyle style = PartStyle.none,
  }) {
    final (colour, width) = states.contains(WidgetState.error)
        ? (t.error, 1.0)
        : states.contains(WidgetState.focused)
            ? (accentLine, 1.0)
            : states.contains(WidgetState.pressed)
                ? (inkAt(0.34), edge)
                : states.contains(WidgetState.hovered)
                    ? (lineStrong, edge)
                    : (wellLine, edge);
    return insetDecoration(
            style, BorderRadius.circular(style.radius ?? rSm)) ??
        _ring(colour, width, rSm, style);
  }

  BoxDecoration wellFace({bool focused = false}) => BoxDecoration(
        color: sunk,
        borderRadius: BorderRadius.circular(rSm),
        border: Border.all(color: focused ? accentLine : wellLine),
      );

  BoxDecoration trayBox(BuildContext context,
          {double? radius, PartStyle? style}) =>
      dress(
        BoxDecoration(
          color: laneGround,
          borderRadius: BorderRadius.circular(radius ?? trayRadius),
        ),
        (style ?? part(context, 'lane')).fill,
      );

  BoxDecoration trayEdge({double? radius, PartStyle style = PartStyle.none}) =>
      _ring(wellLine, edge, radius ?? trayRadius, style);

  BoxDecoration barBox(
    BuildContext context,
    Color label, {
    bool selected = false,
    bool muted = false,
    double strength = 1,
    double? radius,
    PartStyle? style,
  }) =>
      barFace(
        label,
        style ?? barPart(context, selected: selected, muted: muted),
        selected: selected,
        muted: muted,
        strength: strength,
        radius: radius,
      );

  BoxDecoration barFace(
    Color label,
    PartStyle style, {
    bool selected = false,
    bool muted = false,
    double strength = 1,
    double? radius,
  }) =>
      dress(
        BoxDecoration(
          color: barColour(label,
              selected: selected, muted: muted, strength: strength),
          borderRadius: BorderRadius.circular(radius ?? timeline.barRadius),
          border: Border.all(color: label, width: 0, style: BorderStyle.none),
        ),
        style,
      );

  PartStyle barPart(BuildContext context,
          {bool selected = false, bool muted = false}) =>
      partStyle(context, t, 'bar',
          states: {if (selected) 'on', if (muted) 'muted'},
          classes: {if (muted) 'muted'});

  double barTint({bool selected = false, double strength = 1}) =>
      (selected ? timeline.barTintSelected : timeline.barTint) * strength;

  double _barSolid(bool selected, double strength) => strength < 1
      ? 0
      : selected
          ? timeline.barSolidSelected
          : timeline.barSolid;

  Color barColour(Color label,
      {bool selected = false, bool muted = false, double strength = 1}) {
    final solid = _barSolid(selected, strength);
    if (solid > 0) {
      return muted
          ? Color.alphaBlend(inkAt(0.11), laneGround)
          : Color.lerp(laneGround, label.withValues(alpha: 1), solid)!;
    }
    return muted
        ? inkAt(0.055)
        : label.withValues(
            alpha: barTint(selected: selected, strength: strength));
  }

  Color barStrip(Color label,
      {bool selected = false, bool muted = false, double strength = 1}) {
    if (muted) return inkAt(0.04);
    final solid = _barSolid(selected, strength);
    final under =
        solid > 0 ? solid : barTint(selected: selected, strength: strength);
    return label.withValues(alpha: 0.14 / (1 - under));
  }

  Color barRing({bool selected = false}) =>
      selected ? inkAt(0.75) : lineStrong;

  Color barLabel(Color label) => Color.lerp(label, ink, timeline.barInk)!;

  double nodeRadius(BuildContext context) =>
      part(context, 'node').radius ?? rMd;

  BoxDecoration nodeBox(
    BuildContext context, {
    bool flat = false,
    double? radius,
    PartStyle? style,
  }) =>
      dress(
        BoxDecoration(
          color: raised,
          borderRadius: BorderRadius.circular(radius ?? rMd),
          boxShadow: flat ? null : raisedShadow,
        ),
        (style ?? part(context, 'node')).fill,
      );

  BoxDecoration? pickRing({
    bool selected = false,
    bool error = false,
    double? radius,
  }) =>
      error || selected
          ? BoxDecoration(
              borderRadius: BorderRadius.circular(radius ?? rMd),
              border: Border.all(
                color: error ? t.error : inkAt(0.75),
                width: 1.5,
                strokeAlign: BorderSide.strokeAlignOutside,
              ),
            )
          : null;

  static const double glassBlur = 12;

  bool get glassy => !StyleSheet.solid;

  Color get glass => glassy ? overlay.withValues(alpha: 0.72) : overlay;

  Color nodeHead(Color? kind) =>
      kind == null ? inkAt(0) : kind.withValues(alpha: 0.22);

  BoxDecoration overlayBox(
    BuildContext context, {
    bool shadow = true,
    PartStyle? style,
  }) {
    final s = style ?? part(context, 'menu');
    return dress(
      BoxDecoration(
        color: overlay,
        borderRadius: BorderRadius.circular(rLg),
        boxShadow: shadow ? popShadow : null,
      ),
      shadow ? s.fill : s.fill.withoutShadows(),
    );
  }

  BoxDecoration dialogBox(
    BuildContext context, {
    bool shadow = true,
    PartStyle? style,
  }) {
    final s = style ?? part(context, 'dialog');
    return dress(
      BoxDecoration(
        color: overlay,
        borderRadius: BorderRadius.circular(rLg),
        boxShadow: shadow ? dialogShadow : null,
      ),
      shadow ? s.fill : s.fill.withoutShadows(),
    );
  }

  BoxDecoration tipBox(BuildContext context, {PartStyle? style}) => dress(
        BoxDecoration(
          color: ink,
          borderRadius: BorderRadius.circular(rMd),
          boxShadow: tipShadow,
        ),
        style ?? part(context, 'tooltip'),
      );

  BoxDecoration rowBox(
    BuildContext context,
    Set<WidgetState> states, {
    double? radius,
    bool menu = false,
    PartStyle? style,
  }) {
    final hover = states.contains(WidgetState.hovered);
    final on = states.contains(WidgetState.selected);
    return dress(
      BoxDecoration(
        color: states.contains(WidgetState.pressed) || on && hover
            ? press
            : on || menu && hover
                ? fill
                : hover
                    ? wash
                    : inkAt(0),
        borderRadius: radius == null ? null : BorderRadius.circular(radius),
      ),
      style ?? part(context, 'row', states),
    );
  }

  BoxDecoration markBox(
    BuildContext context,
    Set<WidgetState> states, {
    bool track = false,
    bool round = false,
    PartStyle? style,
  }) {
    final lit = states.contains(WidgetState.hovered);
    return dress(
      BoxDecoration(
        color: states.contains(WidgetState.selected)
            ? inkAt(lit ? 0.86 : 1)
            : track
                ? inkAt(lit ? 0.26 : 0.18)
                : sunk,
        borderRadius: BorderRadius.circular(
            track || round ? ShapeTokens.stadium : markRadius),
      ),
      (style ?? part(context, 'check', states)).fill,
    );
  }

  BoxDecoration? markEdge(
    Set<WidgetState> states, {
    bool track = false,
    bool round = false,
    PartStyle style = PartStyle.none,
  }) {
    final radius = track || round ? ShapeTokens.stadium : markRadius;
    if (states.contains(WidgetState.focused) &&
        !states.contains(WidgetState.disabled)) {
      return focusRing(radius: radius);
    }
    if (track || states.contains(WidgetState.selected)) {
      return style.edge(BorderRadius.circular(radius));
    }
    return _ring(
        inkAt((t.mode == ThemeMode2.dark ? 0.28 : 0.34) +
            (states.contains(WidgetState.hovered) ? 0.14 : 0)),
        1,
        radius,
        style);
  }

  BoxDecoration thumbBox(
    BuildContext context,
    Set<WidgetState> states, {
    double? lit,
    String name = 'scrollbar',
  }) =>
      dress(
        BoxDecoration(
          color: inkAt(states.contains(WidgetState.pressed)
              ? 0.46
              : 0.2 +
                  0.14 *
                      (lit ??
                          (states.contains(WidgetState.hovered) ? 1 : 0))),
          borderRadius: BorderRadius.circular(ShapeTokens.stadium),
        ),
        part(context, name, states),
      );

  BoxDecoration sectionBox(
    BuildContext context, {
    bool picked = false,
    bool quiet = false,
    double lit = 0,
  }) {
    final pill = sectionMark == SectionMark.pill;
    return dress(
      BoxDecoration(
        color: picked
            ? (pill ? press : fill)
            : Color.lerp(pill && !quiet ? wash : inkAt(0),
                pill && !quiet ? fill : wash, lit),
        borderRadius: pill ? BorderRadius.circular(rowRadius) : null,
      ),
      part(context, 'row', {if (picked) WidgetState.selected}),
    );
  }

  BoxDecoration? sectionRule() => sectionMark == SectionMark.pill
      ? null
      : BoxDecoration(
          border: Border(top: BorderSide(color: line, width: edge)));

  double get keyCorner => (rSm - 4).clamp(0.0, 1.5).toDouble();

  BoxDecoration badgeBox(BuildContext context, {Color? hue}) => dress(
        BoxDecoration(
          color: (hue ?? ink).withValues(alpha: 0.15),
          borderRadius: BorderRadius.circular(badgeRadius),
        ),
        part(context, 'badge'),
      );
}
