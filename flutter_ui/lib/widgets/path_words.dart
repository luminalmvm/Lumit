import 'package:flutter/widgets.dart';

final _words = RegExp(r'\S*\s*');
final _folders = RegExp(r'[^/\\]*[/\\]*');

String breakPath(BuildContext context, String text, String? path,
    TextStyle style, double width) {
  final at = path == null || path.isEmpty ? -1 : text.indexOf(path);
  if (at < 0) return text;
  final painter = _painter(context);
  style = DefaultTextStyle.of(context).style.merge(style);
  final rtl = painter.textDirection == TextDirection.rtl;
  final out = StringBuffer();
  var line = '';
  void put(String part, RegExp pieces, {bool isolate = false}) {
    if (isolate) out.write('\u2066');
    for (final match in pieces.allMatches(part)) {
      final piece = match[0]!;
      painter
        ..text = TextSpan(text: (line + piece).trimRight(), style: style)
        ..layout();
      if (line.isNotEmpty && painter.width > width) {
        out.write(isolate ? '\u2069\n\u2066' : '\n');
        line = '';
      }
      out.write(piece);
      line += piece;
    }
    if (isolate) out.write('\u2069');
  }

  put(text.substring(0, at), _words);
  put(path!, _folders, isolate: rtl);
  put(text.substring(at + path.length), _words);
  painter.dispose();
  return out.toString();
}

double wordsHeight(
    BuildContext context, String text, TextStyle style, double width) {
  final painter = _painter(context)
    ..text = TextSpan(
        text: text, style: DefaultTextStyle.of(context).style.merge(style))
    ..layout(maxWidth: width);
  final height = painter.height;
  painter.dispose();
  return height;
}

TextPainter _painter(BuildContext context) => TextPainter(
    textDirection: Directionality.of(context),
    textScaler: MediaQuery.textScalerOf(context));

class PathWords extends StatelessWidget {
  final String text;
  final String? path;
  final TextStyle style;
  const PathWords(this.text, {super.key, this.path, required this.style});

  @override
  Widget build(BuildContext context) => LayoutBuilder(
        builder: (context, box) => Text(
          breakPath(context, text, path, style, box.maxWidth),
          semanticsLabel: text,
          style: style,
        ),
      );
}
