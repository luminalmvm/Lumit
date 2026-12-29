
/// What a value well makes of what was typed into it: a number, or a sum
/// `(1920-100)*0.5` commits 910.
///
/// A sum takes `+ - * /`, brackets and a leading minus. A plain number is read
/// by [num.tryParse], so the forms it knows, such as `1e3`, still read. Anything
/// else, and any division by zero, comes back null: keep the value it has.
num? parseNumberField(String text) {
  final plain = num.tryParse(text.trim());
  if (plain != null) return plain.isFinite ? plain : null;
  return _Arithmetic(text.replaceAll(' ', '')).parse();
}

String pointForComma(String text) {
  if (text.contains('.') || RegExp(r'^\d{1,3}(,\d{3}){2,}$').hasMatch(text)) {
    return text.replaceAll(',', '');
  }
  return ','.allMatches(text).length == 1 ? text.replaceFirst(',', '.') : text;
}

(int, int) fractionOf(num value) {
  var (h, k, h0, k0) = (1, 0, 0, 1);
  var x = value.toDouble();
  while (x.isFinite) {
    final whole = x.floor();
    (h, k, h0, k0) = (whole * h + h0, whole * k + k0, h, k);
    if (k > 1000000 || h > 0xffffffff) break;
    if (h / k == value) return (h, k);
    x = 1 / (x - whole);
  }
  return lowestTerms((value * 1000).round(), 1000);
}

(int, int) lowestTerms(int num, int den) {
  final by = num.gcd(den);
  return by == 0 ? (num, den) : (num ~/ by, den ~/ by);
}

/// A recursive descent over the six symbols a value well needs.
class _Arithmetic {
  _Arithmetic(this._src);
  final String _src;
  int _at = 0;

  num? parse() {
    final value = _sum();
    // Trailing rubbish (`3+4x`) is not a sum with a tail, it is a mistake; and
    // a division by zero arrives here as an infinity or a NaN.
    if (value == null || _at != _src.length || !value.isFinite) return null;
    return value;
  }

  double? _sum() {
    var left = _product();
    while (left != null && _at < _src.length) {
      final op = _src[_at];
      if (op != '+' && op != '-') break;
      _at++;
      final right = _product();
      if (right == null) return null;
      left = op == '+' ? left + right : left - right;
    }
    return left;
  }

  double? _product() {
    var left = _atom();
    while (left != null && _at < _src.length) {
      final op = _src[_at];
      if (op != '*' && op != '/') break;
      _at++;
      final right = _atom();
      if (right == null) return null;
      left = op == '*' ? left * right : left / right;
    }
    return left;
  }

  double? _atom() {
    if (_at >= _src.length) return null;
    final c = _src[_at];
    if (c == '-' || c == '+') {
      _at++;
      final v = _atom();
      return v == null ? null : (c == '-' ? -v : v);
    }
    if (c == '(') {
      _at++;
      final v = _sum();
      if (v == null || _at >= _src.length || _src[_at] != ')') return null;
      _at++;
      return v;
    }
    final start = _at;
    while (_at < _src.length && _isNumberChar(_src.codeUnitAt(_at))) {
      _at++;
    }
    return _at == start ? null : double.tryParse(_src.substring(start, _at));
  }

  /// A digit or the decimal point. `double.tryParse` says whether what they
  /// spell is actually a number — `1.2.3` is not, and comes back null.
  static bool _isNumberChar(int unit) =>
      (unit >= 0x30 && unit <= 0x39) || unit == 0x2e;
}

String fixedText(num value, int places) {
  final text = value.toStringAsFixed(places);
  return double.parse(text) == 0 ? text.replaceFirst('-', '') : text;
}
