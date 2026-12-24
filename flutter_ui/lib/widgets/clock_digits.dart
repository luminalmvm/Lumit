import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

final RegExp _digit = RegExp(r'\d');
final RegExp _separator = RegExp(r'[.,:;/\\|]');

class ClockDigits extends TextInputFormatter {
  final String? Function(String text) whole;

  const ClockDigits(this.whole);

  static int _digitsBefore(String text, int offset) =>
      _digit.allMatches(text.substring(0, offset)).length;

  static TextEditingValue _write(String shape, String digits, int cursor) {
    var i = 0;
    final text = shape.replaceAllMapped(_digit, (_) => digits[i++]);
    var at = 0;
    for (var n = 0; n < cursor; at++) {
      if (_digit.hasMatch(text[at])) n++;
    }
    return TextEditingValue(
        text: text, selection: TextSelection.collapsed(offset: at));
  }

  static String _digitsOf(String text) =>
      _digit.allMatches(text).map((m) => m[0]).join();

  static (String, int) _take(String digits, int from, int to) => (
        '0' * (to - from) + digits.substring(0, from) + digits.substring(to),
        to,
      );

  static TextEditingValue delete(TextEditingValue value,
      {bool forward = false}) {
    final selection = value.selection;
    if (!selection.isValid) return value;
    final digits = _digitsOf(value.text);
    var from = _digitsBefore(value.text, selection.start);
    var to = _digitsBefore(value.text, selection.end);
    if (from == to) {
      final right =
          forward || !digits.substring(0, from).contains(RegExp('[1-9]'));
      if (right) {
        if (to == digits.length) return value;
        to++;
      } else {
        from--;
      }
    }
    final (left, cursor) = _take(digits, from, to);
    return _write(value.text, left, cursor);
  }

  @override
  TextEditingValue formatEditUpdate(
      TextEditingValue oldValue, TextEditingValue newValue) {
    final was = oldValue.text;
    final now = newValue.text;
    if (was == now) return newValue;
    var start = oldValue.selection.isValid ? oldValue.selection.start : 0;
    var end = oldValue.selection.isValid ? oldValue.selection.end : was.length;
    if (start == end && now.length < was.length && newValue.selection.isValid) {
      start = newValue.selection.start.clamp(0, was.length);
      end = (start + was.length - now.length).clamp(0, was.length);
    }
    final added = now.length - (was.length - (end - start));
    var typed = now;
    if (added >= 0 &&
        now.startsWith(was.substring(0, start)) &&
        now.endsWith(was.substring(end))) {
      typed = now.substring(start, start + added);
    } else {
      start = 0;
      end = was.length;
    }

    if (typed.length > 1 && typed.contains(_separator)) {
      final text = whole(typed);
      return text == null
          ? oldValue
          : TextEditingValue(
              text: text,
              selection: TextSelection.collapsed(offset: text.length));
    }
    final add = _digitsOf(typed);
    if (add.isEmpty && typed.isNotEmpty) return oldValue;
    var (digits, cursor) = _take(
        _digitsOf(was), _digitsBefore(was, start), _digitsBefore(was, end));
    for (final digit in add.characters) {
      if (cursor == 0 || digits[0] != '0') break;
      digits = digits.substring(1, cursor) + digit + digits.substring(cursor);
    }
    return _write(was, digits, cursor);
  }
}

class ClockController extends TextEditingController {
  bool clock = false;

  @override
  TextSpan buildTextSpan(
      {required BuildContext context,
      TextStyle? style,
      required bool withComposing}) {
    if (!clock || !selection.isCollapsed) {
      return super.buildTextSpan(
          context: context, style: style, withComposing: withComposing);
    }
    final first = text.indexOf(RegExp('[1-9]'));
    final lead = first < 0 ? text.length : first;
    final faint = style?.color?.withValues(alpha: 0.45);
    return TextSpan(style: style, children: [
      TextSpan(text: text.substring(0, lead), style: TextStyle(color: faint)),
      TextSpan(text: text.substring(lead)),
    ]);
  }
}
