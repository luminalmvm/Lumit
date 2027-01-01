
import 'dart:async' show FutureOr;
import 'dart:math' show max;

import 'package:flutter/material.dart';

import '../../l10n/strings.dart';
import '../../theme/theme.dart';
import '../edge_fade.dart';
import 'base.dart';
import 'buttons.dart';
import 'caret.dart';
import 'menus.dart';
import 'popups.dart';
import 'text_field.dart';

/// The closed face all three bare dropdowns share: the label and the caret.
///
/// Ellipsised rather than allowed to overflow: a dropdown sits in whatever
/// width its caller has, and a label longer than that is a layout error the
/// user sees as striped tape. `Flexible` keeps the button intrinsic-width when
/// there is room, so nothing that fits changes shape.
///
/// [face] replaces the label with a mark of the caller's own — the Viewer
/// bar's channel picker, whose answer is a tinted glyph rather than a word. The
/// caret is the same one either way, so an icon dropdown still reads as a
/// dropdown.
Widget dropdownFace(LumitTheme t, String label,
        {Widget? face, bool plain = false, bool dim = false}) =>
    LayoutBuilder(builder: (context, c) {
      // In a cell too tight for even the caret and its gap (a fold-out value
      // column at its minimum), the caret is the first thing to go — a
      // sliver of the word still says more than striped overflow tape.
      final caretFits = !c.hasBoundedWidth || c.maxWidth >= 20;
      final fill = c.hasTightWidth && face == null;
      return Row(
        mainAxisSize: fill ? MainAxisSize.max : MainAxisSize.min,
        mainAxisAlignment: c.hasTightWidth && !fill
            ? MainAxisAlignment.center
            : MainAxisAlignment.start,
        children: [
          face ??
              Flexible(
                fit: fill ? FlexFit.tight : FlexFit.loose,
                child: Text(label,
                    overflow: TextOverflow.ellipsis,
                    style: dim ? TextStyle(color: t.textMuted) : null),
              ),
          if (caretFits) ...[
            // 6, the gap every `.dd` the mockups compute leaves between its
            // label and its caret.
            const SizedBox(width: 6),
            Caret(colour: plain ? t.textDisabled : t.textMuted),
          ],
        ],
      );
    });

/// The **in-row** dropdown's label size (§12A.6's table): the pickers that sit
/// inside a Timeline row — matte, blend and parent — carry a 10px label, as the
/// approved mockups draw them. Their *height* is a density token
/// (`DensityTokens.inRowPicker`) because it is one of the handful of
/// measurements the Compact setting moves; the label size is not, and never
/// will be — Compact takes room out of rows, never legibility out of words.
const double inRowDropdownTextSize = 10;

/// The closed face of every bare dropdown, in its two sizes.
///
/// **Vertical 1 rather than the button default's 3**, so a label's descenders
/// are not clipped in a property row. The sum is tighter than it looks: a row
/// gives the button 18, the decoration's border insets the child by 1 top and
/// bottom, and body text at 11 carries a line box of about 13.3 — so the
/// padding has 3.4 to spend and 3 does not fit. At 1 the label has 14 to sit in
/// and centres there with room for the tails on p, q and g. Horizontal is the
/// button's own, so nothing moves sideways.
///
/// **Both heights are stated rather than left to the text**: a face that grew
/// out of its own font drifts every time the type does. [dense] is the
/// in-row face — the pickers inside a Timeline row — and the other is every
/// dropdown in a panel row or a bar. Both come from the density tokens, so the
/// Compact setting moves them together.
///
/// **Horizontal 6, not the button's 8**: every `.dd` the mockups compute pads
/// its label by exactly 6 either side, in both sizes.
Widget dropdownButton({
  required LumitTheme t,
  required bool dense,
  required FutureOr<void> Function()? onPressed,
  required Widget face,
}) =>
    _DropdownButton(
        dense: dense, onPressed: onPressed, face: face);

class _DropdownButton extends StatefulWidget {
  final bool dense;
  final FutureOr<void> Function()? onPressed;
  final Widget face;
  const _DropdownButton({
    required this.dense,
    required this.onPressed,
    required this.face,
  });

  @override
  State<_DropdownButton> createState() => _DropdownButtonState();
}

class _DropdownButtonState extends State<_DropdownButton> {
  bool _open = false;

  void _press() {
    final opened = widget.onPressed!();
    if (opened is! Future) return;
    setState(() => _open = true);
    opened.whenComplete(() {
      if (mounted) setState(() => _open = false);
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return SizedBox(
      height: widget.dense ? t.density.inRowPicker : t.density.dropdownFace,
      child: HouseButton(
        padding: EdgeInsets.symmetric(
            horizontal: 6, vertical: widget.dense ? 0 : 1),
        onPressed: widget.onPressed == null ? null : _press,
        dropdown: true,
        snaps: widget.dense,
        open: _open,
        child: widget.dense
            ? DefaultTextStyle.merge(
                style: const TextStyle(fontSize: inRowDropdownTextSize),
                child: widget.face,
              )
            : widget.face,
      ),
    );
  }
}

class BareDropdown<T> extends StatelessWidget {
  final T value;
  final List<T> options;
  final String Function(T) label;

  /// Null disables the control — the closed face still names the value, drawn
  /// in [HouseButton]'s own disabled style, and opens nothing. For a choice
  /// something else is currently making (the Viewer's resolution while
  /// adaptive playback picks the tier itself).
  final ValueChanged<T>? onChanged;

  /// The heading an option sits under, or null for none. Options keep their
  /// given order; a heading is drawn each time the answer changes, so a list
  /// that is already grouped needs nothing else, and one that is not gets no
  /// headings rather than a scrambled list.
  final String? Function(T)? group;

  /// A mark to show instead of the value's name on the closed face. The menu
  /// still lists [label]'s words, so nothing is lost by showing a glyph — see
  /// [dropdownFace].
  final Widget? face;

  /// The in-row face: 16 tall with a 10px label, for a picker that sits inside
  /// a Timeline row rather than in a dialog or a bar (§12A.6).
  final bool dense;

  final bool dim;

  /// Why an option cannot be chosen, or null where it can — the
  /// disabled-not-hidden rule inside a list. The row stays in the menu, drawn
  /// quiet, with the reason on hover; a list that removed it would leave the
  /// reader hunting for a name they know exists.
  final String? Function(T)? disabledReason;

  final String? Function(T)? note;

  final String? Function(T)? aside;

  final Widget? Function(T)? mark;

  final String Function(T)? words;

  final (List<T>, (T,)?) Function(List<String> terms)? find;

  final String? Function(T)? figure;

  final Object? Function(T)? section;

  final bool Function(T)? takes;

  final String Function(T)? spoken;

  /// Called with the option under the pointer while the list is open, so it
  /// can be shown before it's picked. The colour scheme list uses it to draw
  /// the interface in the hovered scheme. Only [onChanged] picks anything.
  ///
  /// The last option stays until the pointer is on another, so crossing a
  /// heading doesn't flick back.
  final ValueChanged<T>? onPreview;

  /// Called when the pointer leaves the list and when the list closes, to
  /// take down whatever [onPreview] put up. It runs before [onChanged].
  final VoidCallback? onPreviewEnd;

  final List<Widget> Function(VoidCallback close)? after;

  final MenuFoot? foot;

  const BareDropdown({
    super.key,
    required this.value,
    required this.options,
    required this.label,
    required this.onChanged,
    this.group,
    this.face,
    this.dense = false,
    this.dim = false,
    this.disabledReason,
    this.note,
    this.aside,
    this.mark,
    this.words,
    this.find,
    this.figure,
    this.section,
    this.takes,
    this.spoken,
    this.onPreview,
    this.onPreviewEnd,
    this.after,
    this.foot,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return dropdownButton(
      t: t,
      dense: dense,
      onPressed: onChanged == null ? null : () => open(context),
      face: dropdownFace(t, label(value), face: face, dim: dim),
    );
  }

  Future<void> open(BuildContext context) async {
    final box = context.findRenderObject()! as RenderBox;
    // A one-item list rather than the value itself. The popup answers null when
    // it is dismissed, so for an option list that *contains* null — "System
    // default" on the Audio page, "Follow the machine" on General — choosing
    // that option and closing the menu were the same answer, and the option
    // could never be picked at all. Boxing keeps the two apart.
    final picked = await showLumitPopup<List<T>>(
      context: context,
      position: box.localToGlobal(Offset(0, box.size.height + 2)),
      keepsTop: _searched,
      scrolls: foot == null,
      builder: (close) => MouseRegion(
        onExit: (_) => onPreviewEnd?.call(),
        child: FloatSurface(
          fromField: words != null,
          // The theme is read here and not passed in, so the headings change
          // with the rows when a list previews themes.
          child: Builder(builder: (context) {
            final t = ThemeScope.of(context).theme;
            final columns = figure == null ? null : _columnsOf(context, t);
            if (!_searched) return _rows(t, options, close, columns);
            return _Found<T>(
              find: find ?? _byWords,
              takes: _takes,
              rows: (shown) => _rows(t, shown, close, columns),
              onPick: (o) => close([o]),
              foot: foot,
              close: () => close(null),
            );
          }),
        ),
      ),
    );
    onPreviewEnd?.call();
    if (picked != null) onChanged!(picked.single);
  }

  bool _parts(T above, T below) {
    final (a, b) = (section?.call(above), section?.call(below));
    return a != null && b != null && a != b;
  }

  bool get _searched => words != null || find != null;

  bool _takes(T option) =>
      (takes?.call(option) ?? true) && disabledReason?.call(option) == null;

  (List<T>, (T,)?) _byWords(List<String> terms) {
    if (terms.isEmpty) return (options, null);
    final shown = [
      for (final option in options)
        if (menuFinds('${label(option)} ${words!(option)}', terms)) option,
    ];
    final hits = shown.where(_takes);
    return (shown, hits.isEmpty ? null : (hits.first,));
  }

  _Columns _columnsOf(BuildContext context, LumitTheme t) {
    double widest(String? Function(T)? words, TextStyle style) {
      final painter = TextPainter(
        textDirection: Directionality.of(context),
        textScaler: MediaQuery.textScalerOf(context),
      );
      var most = 0.0;
      for (final option in options) {
        painter
          ..text = TextSpan(text: words?.call(option) ?? '', style: style)
          ..layout();
        most = max(most, painter.width.ceilToDouble());
      }
      painter.dispose();
      return most;
    }

    return (
      name: widest(label, t.body),
      aside: widest(aside, t.small),
      figure: widest(figure, t.mono.copyWith(fontSize: t.small.fontSize)),
      marks: mark != null && options.any((o) => mark!(o) != null),
    );
  }

  // IntrinsicWidth bounds the stretch: a float in the overlay has
  // unbounded width, and a stretched Column inside one otherwise
  // forces an infinite width (the settings-dropdown crash).
  Widget _rows(
          LumitTheme t, List<T> options, void Function(List<T>?) close,
          [_Columns? columns]) =>
      IntrinsicWidth(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (var i = 0; i < options.length; i++) ...[
              if (group != null &&
                  group!(options[i]) != null &&
                  (i == 0 ||
                      group!(options[i - 1]) != group!(options[i])))
                MenuHeading(group!(options[i])!, top: i == 0 ? 6 : 10),
              if (i > 0 && _parts(options[i - 1], options[i]))
                const MenuDivider(),
              if (disabledReason?.call(options[i]) case final why?)
                LumitTooltip(
                  message: why,
                  child: MenuRow(
                    selected: options[i] == value,
                    enabled: false,
                    onPressed: () {},
                    child: _row(t, options[i], columns),
                  ),
                )
              else
                _noted(
                  note?.call(options[i]),
                  MenuRow(
                    selected: options[i] == value,
                    enabled: _takes(options[i]),
                    stops: !_takes(options[i]),
                    hoverId: _searched ? (options[i],) : null,
                    onPressed: () => close([options[i]]),
                    onEnter: onPreview == null
                        ? null
                        : () => onPreview!(options[i]),
                    child: _row(t, options[i], columns),
                  ),
                ),
            ],
            ...?after?.call(() => close(null)),
          ],
        ),
      );

  Widget _row(LumitTheme t, T option, [_Columns? columns]) {
    final words = aside?.call(option);
    final picture = mark?.call(option);
    if (columns != null) {
      final row = Row(
        children: [
          Expanded(
            child: ConstrainedBox(
              constraints: BoxConstraints(minWidth: columns.name),
              child: Text(label(option),
                  maxLines: 1,
                  style: _takes(option)
                      ? TextStyle(color: t.textPrimary)
                      : null),
            ),
          ),
          Builder(builder: (context) {
            final lit = DefaultTextStyle.of(context).style.color ==
                (_takes(option) ? t.textPrimary : t.textSecondary);
            final quiet = lit ? t.textSecondary : t.textMuted;
            return DefaultTextStyle(
              style: t.small.copyWith(color: quiet),
              maxLines: 1,
              child: Row(children: [
                if (columns.aside > 0) ...[
                  const SizedBox(width: 16),
                  SizedBox(width: columns.aside, child: Text(words ?? '')),
                ],
                if (columns.marks) ...[
                  const SizedBox(width: 10),
                  SizedBox.square(dimension: _markColumn, child: picture),
                ],
                const SizedBox(width: 10),
                SizedBox(
                  width: columns.figure,
                  child: Text(figure!(option) ?? '',
                      textAlign: TextAlign.end,
                      style: t.mono.copyWith(
                          fontSize: t.small.fontSize, color: quiet)),
                ),
              ]),
            );
          }),
        ],
      );
      return spoken == null
          ? row
          : Semantics(
              label: spoken!(option),
              button: true,
              enabled: _takes(option),
              selected: option == value,
              excludeSemantics: true,
              child: row,
            );
    }
    if (words == null && picture == null) return Text(label(option));
    return Row(
      children: [
        Expanded(child: Text(label(option))),
        const SizedBox(width: 16),
        if (words != null)
          Text(words, style: t.small.copyWith(color: t.textMuted)),
        if (words != null && picture != null) const SizedBox(width: 8),
        if (picture != null) picture,
      ],
    );
  }

  static Widget _noted(String? note, Widget row) =>
      note == null ? row : LumitTooltip(message: note, child: row);
}

class _SearchBox extends StatefulWidget {
  final TextEditingController query;
  final String hint;
  final VoidCallback onSubmitted;

  const _SearchBox(this.query, this.hint, this.onSubmitted);

  @override
  State<_SearchBox> createState() => _SearchBoxState();
}

class _SearchBoxState extends State<_SearchBox> {
  final FocusNode _focus = FocusNode();
  final FocusNode? _before = FocusManager.instance.primaryFocus;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _focus.requestFocus();
    });
  }

  @override
  void deactivate() {
    final held = FocusManager.instance.primaryFocus;
    if (held == _focus || held == _focus.enclosingScope) {
      if (_before?.parent != null) _before!.requestFocus();
    }
    super.deactivate();
  }

  @override
  void dispose() {
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Padding(
        padding: const EdgeInsets.fromLTRB(4, 2, 4, 6),
        child: HouseTextField(
          controller: widget.query,
          focusNode: _focus,
          hint: widget.hint,
          onSubmitted: (_) => widget.onSubmitted(),
          onCancelled: () {},
        ),
      );
}

typedef _Columns = ({double name, double aside, double figure, bool marks});

const double _markColumn = 12;

typedef MenuFoot = (String, void Function(List<String> terms));

const String _footId = 'foot';

Iterable<String> _wordsOf(String text) =>
    text.toLowerCase().split(RegExp('[ ,]+')).where((w) => w.isNotEmpty);

bool menuFinds(String words, List<String> terms) => terms
    .every((term) => _wordsOf(words).any((word) => word.startsWith(term)));

class _Found<T> extends StatefulWidget {
  final (List<T>, (T,)?) Function(List<String> terms) find;
  final bool Function(T) takes;
  final Widget Function(List<T>) rows;
  final ValueChanged<T> onPick;
  final MenuFoot? foot;
  final VoidCallback close;

  const _Found({
    required this.find,
    required this.takes,
    required this.rows,
    required this.onPick,
    required this.foot,
    required this.close,
  });

  @override
  State<_Found<T>> createState() => _FoundState<T>();
}

class _FoundState<T> extends State<_Found<T>> {
  final TextEditingController _query = TextEditingController();
  late List<T> _shown = widget.find(const []).$1;
  double? _width;

  @override
  void initState() {
    super.initState();
    _query.addListener(_find);
  }

  @override
  void dispose() {
    _query.dispose();
    super.dispose();
  }

  List<String> get _terms => _wordsOf(_query.text).toList();

  void _pressFoot() {
    final terms = _terms;
    widget.close();
    widget.foot?.$2(terms);
  }

  void _find() {
    final (shown, lit) = widget.find(_terms);
    setState(() {
      _width ??= context.size?.width;
      _shown = shown;
    });
    FloatSurface.litRow(context)?.value =
        lit ?? (shown.isEmpty && widget.foot != null ? _footId : null);
  }

  @override
  Widget build(BuildContext context) {
    final foot = widget.foot;
    final rows =
        _shown.isEmpty ? MenuHeading(l10n.noMatches) : widget.rows(_shown);
    final list = Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _SearchBox(_query, l10n.search, () {
          final lit = FloatSurface.litRow(context)?.value;
          if (lit is (T,) && widget.takes(lit.$1)) widget.onPick(lit.$1);
          if (lit == _footId) _pressFoot();
        }),
        if (foot == null)
          rows
        else ...[
          Flexible(
            child: EdgeFade(
              axis: Axis.vertical,
              child: SingleChildScrollView(child: rows),
            ),
          ),
          const MenuDivider(),
          MenuRow(
            foot: true,
            hoverId: _footId,
            onPressed: _pressFoot,
            child: Text(foot.$1),
          ),
        ],
      ],
    );
    return SizedBox(width: _width, child: IntrinsicWidth(child: list));
  }
}

/// Options at or above this count get [BareSearchDropdown] instead of the
/// plain [BareDropdown]. A plain dropdown builds every row eagerly inside an
/// `IntrinsicWidth`, which walks all of them twice — fine for the handful of
/// options every parameter has today — and fatal for the original Lens flare
/// library, whose 1299 rows took the app down in layout. The flare is a curated
/// twenty now; the guard stays.
const int searchableOptionThreshold = 40;

/// A dropdown for long option lists: a search field over a **lazily built**
/// list, with the group headings drawn inline.
///
/// The list is a `ListView.builder` inside a bounded box, so only the rows
/// on screen are ever built no matter how many options there are — the
/// difference between a thousand-row list being a feature and a crash.
class BareSearchDropdown extends StatelessWidget {
  final int value;
  final List<String> options;
  final ValueChanged<int> onChanged;

  final String? Function(String)? group;

  /// Placeholder for the search field — what the user is looking for. Null
  /// takes the plain word "Search", which is what most callers want.
  final String? hint;

  /// The font family an option's row is drawn in, or null for the usual one.
  /// The platform finds and keeps each face itself, and only for the rows
  /// on screen.
  final String? Function(int)? familyOf;

  const BareSearchDropdown({
    super.key,
    required this.value,
    required this.options,
    required this.onChanged,
    this.group,
    this.hint,
    this.familyOf,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final label = value >= 0 && value < options.length ? options[value] : '—';
    return HouseButton(
      // Vertical 1 for the reason [dropdownButton] gives.
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 1),
      onPressed: () async {
        final box = context.findRenderObject()! as RenderBox;
        final picked = await showLumitPopup<int>(
          context: context,
          position: box.localToGlobal(Offset(0, box.size.height + 2)),
          builder: (close) => FloatSurface(
            child: _SearchPickerBody(
              value: value,
              options: options,
              group: group,
              hint: hint ?? l10n.search,
              familyOf: familyOf,
              onPick: close,
            ),
          ),
        );
        if (picked != null) onChanged(picked);
      },
      dropdown: true,
      child: dropdownFace(t, label),
    );
  }
}

class _PickerEntry {
  final String? heading;
  final int? optionIndex;
  const _PickerEntry.heading(this.heading) : optionIndex = null;
  const _PickerEntry.option(this.optionIndex) : heading = null;
}

class _SearchPickerBody extends StatefulWidget {
  final int value;
  final List<String> options;
  final String? Function(String)? group;
  final String hint;
  final String? Function(int)? familyOf;
  final void Function(int?) onPick;

  const _SearchPickerBody({
    required this.value,
    required this.options,
    required this.group,
    required this.hint,
    required this.familyOf,
    required this.onPick,
  });

  @override
  State<_SearchPickerBody> createState() => _SearchPickerBodyState();
}

class _SearchPickerBodyState extends State<_SearchPickerBody> {
  final TextEditingController _query = TextEditingController();
  late List<_PickerEntry> _entries = _build('');

  @override
  void dispose() {
    _query.dispose();
    super.dispose();
  }

  /// The visible rows for a query: every option whose label contains it
  /// (case-insensitively, all terms), with a heading each time the group
  /// changes. Flattened so the list builder stays lazy.
  List<_PickerEntry> _build(String query) {
    final terms =
        query.toLowerCase().split(' ').where((w) => w.isNotEmpty).toList();
    final out = <_PickerEntry>[];
    String? lastGroup;
    for (var i = 0; i < widget.options.length; i++) {
      final label = widget.options[i];
      final lower = label.toLowerCase();
      if (terms.any((w) => !lower.contains(w))) continue;
      final g = widget.group?.call(label);
      if (g != null && g != lastGroup) {
        out.add(_PickerEntry.heading(g));
        lastGroup = g;
      }
      out.add(_PickerEntry.option(i));
    }
    return out;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // A fixed box: the popup's own scroll view would otherwise give the
    // list unbounded height, and an unbounded ListView cannot be lazy.
    return SizedBox(
      width: 300,
      height: 380,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _SearchBox(_query, widget.hint, () {
            final lit = FloatSurface.litRow(context)?.value;
            if (lit is int) widget.onPick(lit);
          }),
          Expanded(
            child: _entries.isEmpty
                ? Center(
                    child: Text(
                      l10n.noMatches,
                      style: t.small.copyWith(color: t.textMuted),
                    ),
                  )
                : EdgeFade(
                    axis: Axis.vertical,
                    child: ListView.builder(
                      primary: false,
                      itemCount: _entries.length,
                      itemBuilder: (context, i) {
                        final e = _entries[i];
                        final heading = e.heading;
                        if (heading != null) {
                          return MenuHeading(heading, top: i == 0 ? 2 : 8);
                        }
                        final idx = e.optionIndex!;
                        return MenuRow(
                          selected: idx == widget.value,
                          hoverId: idx,
                          onPressed: () => widget.onPick(idx),
                          child: Text(
                            widget.options[idx],
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                                fontFamily: widget.familyOf?.call(idx)),
                          ),
                        );
                      },
                    ),
                  ),
          ),
        ],
      ),
    );
  }

  @override
  void initState() {
    super.initState();
    _query.addListener(() {
      setState(() => _entries = _build(_query.text));
      final first = _entries.where((e) => e.optionIndex != null).firstOrNull;
      FloatSurface.litRow(context)?.value =
          _query.text.isEmpty ? null : first?.optionIndex;
    });
  }
}

/// A [BareDropdown] whose option list is built only when the menu opens.
///
/// For pickers whose options are bridge reads (the Timeline's parent picker):
/// the resting button then costs nothing per rebuild, and the reads happen
/// once per click instead of once per rebuild.
class BareLazyDropdown<T> extends StatelessWidget {
  final String label;

  /// The value chosen, which the list marks. Two options can share a name,
  /// two masks called Mask 1 for instance, so the mark goes by value. Left
  /// out, it goes by [label].
  final Object? value;

  /// The options, as (value, label) pairs — called when the menu opens.
  final List<(T, String)> Function() options;
  final ValueChanged<T> onChanged;

  /// The in-row face: 16 tall with a 10px label, for a picker that sits inside
  /// a Timeline row rather than in a dialog or a bar (§12A.6).
  final bool dense;
  final bool dim;

  const BareLazyDropdown({
    super.key,
    required this.label,
    this.value = _byLabel,
    required this.options,
    required this.onChanged,
    this.dense = false,
    this.dim = false,
  });

  static const Object _byLabel = Object();

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return dropdownButton(
      t: t,
      dense: dense,
      onPressed: () async {
        final box = context.findRenderObject()! as RenderBox;
        final built = options();
        final picked = await showLumitPopup<(T,)>(
          context: context,
          position: box.localToGlobal(Offset(0, box.size.height + 2)),
          builder: (close) => FloatSurface(
            child: IntrinsicWidth(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final (value, optionLabel) in built)
                    MenuRow(
                      selected: identical(this.value, _byLabel)
                          ? optionLabel == label
                          : value == this.value,
                      // Wrapped in a record so a null value survives the
                      // popup's null-means-dismissed contract.
                      onPressed: () => close((value,)),
                      child: Text(optionLabel),
                    ),
                ],
              ),
            ),
          ),
        );
        if (picked != null) onChanged(picked.$1);
      },
      face: dropdownFace(t, label,dim:dim),
    );
  }
}

