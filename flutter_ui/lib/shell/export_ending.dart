import 'dart:math' show max;

import 'package:flutter/widgets.dart';

import '../widgets/controls.dart';
import 'dialog_frame.dart';

class ExportEnding extends StatelessWidget {
  const ExportEnding({
    super.key,
    this.first = '',
    this.second = '',
    this.said,
    this.firsts = const [],
    this.seconds = const [],
    this.above,
    this.tip,
    required this.actions,
  });

  final String first;
  final String second;
  final Widget? said;
  final List<String> firsts;
  final List<String> seconds;
  final Widget? above;
  final String? tip;
  final List<HouseButton> actions;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final strong = t.bodyStrong;
    final quiet = t.small.copyWith(color: t.textMuted);
    Size most(TextStyle style, Iterable<String> texts) {
      final sizes = [for (final text in texts) lineSize(context, text, style)];
      return Size(sizes.fold(0, (w, s) => max(w, s.width)),
          sizes.fold(0, (h, s) => max(h, s.height)));
    }

    final one = most(strong, [...firsts, first]);
    final two = most(quiet, [...seconds, second]);
    final words = ConstrainedBox(
      constraints: BoxConstraints(minHeight: one.height + 2 + two.height),
      child: Align(
        alignment: AlignmentDirectional.centerStart,
        heightFactor: 1,
        child: said ??
            Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(first,
                    key: const ValueKey('export-summary'),
                    style: strong,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis),
                if (second.isNotEmpty) ...[
                  const SizedBox(height: 2),
                  Text(second,
                      key: const ValueKey('export-summary-more'),
                      style: quiet,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis),
                ],
              ],
            ),
      ),
    );
    final widths = [
      for (final action in actions) houseButtonWidth(context, action)
    ];
    final taken = widths.fold(0.0, (sum, w) => sum + w) +
        dialogFooterGap * (widths.length - 1);
    Widget button(HouseButton action) => SizedBox(
        height: dialogFooterButton,
        child: switch (tip) {
          final tip? when action.primary =>
            LumitTooltip(message: tip, child: action),
          _ => action,
        });
    return Container(
      key: const ValueKey('export-footer'),
      decoration:
          BoxDecoration(border: Border(top: BorderSide(color: t.hairline))),
      padding: const EdgeInsets.fromLTRB(
          dialogPadding, dialogFooterPad, dialogPadding, dialogFooterPad),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (above case final above?) ...[above, const SizedBox(height: 10)],
          LayoutBuilder(builder: (context, box) {
            final wide = max(one.width, two.width);
            if (wide + dialogFooterGap + taken <= box.maxWidth) {
              return Row(children: [
                Expanded(child: words),
                for (final action in actions) ...[
                  const SizedBox(width: dialogFooterGap),
                  button(action),
                ],
              ]);
            }
            return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                words,
                const SizedBox(height: dialogFooterStackGap),
                if (taken <= box.maxWidth)
                  Row(children: [
                    for (final (i, action) in actions.indexed) ...[
                      if (i > 0) const SizedBox(width: dialogFooterGap),
                      Expanded(flex: widths[i].ceil(), child: button(action)),
                    ],
                  ])
                else
                  for (final (i, action) in actions.indexed) ...[
                    if (i > 0) const SizedBox(height: dialogFooterStackGap),
                    button(action),
                  ],
              ],
            );
          }),
        ],
      ),
    );
  }
}
