List<int> wordMatches(
  String text,
  String find, {
  required bool matchCase,
  required bool wholeWord,
}) {
  if (find.isEmpty) return const [];
  final term = RegExp.escape(find);
  final pattern = wholeWord
      ? '(?<![\\p{L}\\p{M}\\p{N}])$term(?![\\p{L}\\p{M}\\p{N}])'
      : term;
  return RegExp(
    pattern,
    unicode: true,
    caseSensitive: matchCase,
  ).allMatches(text).map((m) => m.start).toList();
}
