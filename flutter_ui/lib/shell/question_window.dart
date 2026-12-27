// A window that asks one thing: the question in the title strip, a line under
// it only when the answer depends on it, and the answers in the footer. The
// last answer is the filled one, and Enter presses it.

import 'package:flutter/widgets.dart';

import '../widgets/controls.dart';
import 'dialog_frame.dart';

class QuestionWindow extends StatelessWidget {
  final String title;

  final String? body;

  final String summary;
  final String keyPrefix;
  final VoidCallback onClose;
  final List<Widget> actions;
  final Widget? leading;
  final double width;

  final Widget? content;

  /// The answers in a column, for ones too long to sit in a row in every
  /// language.
  final bool stacked;
  final bool wrapTitle;

  const QuestionWindow({
    super.key,
    required this.title,
    this.body,
    this.summary = '',
    required this.keyPrefix,
    required this.onClose,
    required this.actions,
    this.leading,
    this.width = 380,
    this.content,
    this.stacked = false,
    this.wrapTitle = false,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final words = body;
    final question = <Widget>[
      dialogTitleBar(t,
          title: title,
          onClose: onClose,
          keyPrefix: keyPrefix,
          wrapTitle: wrapTitle),
      if (content != null || words != null)
        Padding(
          padding: const EdgeInsets.all(dialogPadding),
          child: content ??
              Text(words!,
                  style: t.body.copyWith(color: t.textSecondary, height: 1.4)),
        ),
    ];
    return DialogFrame(
      width: width,
      children: [
        if (wrapTitle)
          Flexible(
            child: SingleChildScrollView(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: question,
              ),
            ),
          )
        else
          ...question,
        dialogFooter(t,
            keyPrefix: keyPrefix,
            summary: summary,
            leading: leading,
            stacked: stacked,
            actions: actions),
      ],
    );
  }
}

Widget questionPlain(String key, String label, VoidCallback? onPressed) =>
    HouseButton(
      key: ValueKey<String>(key),
      padding: const EdgeInsets.symmetric(horizontal: 12),
      onPressed: onPressed,
      child: Text(label),
    );

Widget questionFilled(String key, String label, VoidCallback? onPressed) =>
    HouseButton(
      key: ValueKey<String>(key),
      primary: true,
      autofocus: true,
      padding: const EdgeInsets.symmetric(horizontal: 16),
      onPressed: onPressed,
      child: Text(label),
    );
