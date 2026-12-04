import 'dart:ui';

class PortfolioInk {
  final Color ink, ink2, ink3, line, line2, fg, fg2, fg3, fg4, accent, onSolid;
  final Color ring, lift;

  const PortfolioInk._({
    required this.ink,
    required this.ink2,
    required this.ink3,
    required this.line,
    required this.line2,
    required this.fg,
    required this.fg2,
    required this.fg3,
    required this.fg4,
    required this.accent,
    required this.onSolid,
    required this.ring,
    required this.lift,
  });

  static const List<Color> accents = [
    Color(0xff478a70),
    Color(0xff4aa3e0),
    Color(0xffe0a33c),
    Color(0xffa06ce0),
    Color(0xff46c98e),
    Color(0xff3cc9c0),
    Color(0xff6673e6),
    Color(0xffd45cb8),
    Color(0xffe0704a),
  ];

  factory PortfolioInk.of({required bool light, required int accent}) {
    final a = accent == 0 && light
        ? const Color(0xff2f7259)
        : accents[accent.clamp(0, accents.length - 1)];
    return light
        ? PortfolioInk._(
            ink: const Color(0xfff6f5f2),
            ink2: const Color(0xffffffff),
            ink3: const Color(0xffefede8),
            line: const Color(0x1a1a1a18),
            line2: const Color(0x301a1a18),
            fg: const Color(0xff1a1a18),
            fg2: const Color(0xff42423f),
            fg3: const Color(0xff6a6a66),
            fg4: const Color(0xff9b9b96),
            accent: a,
            onSolid: const Color(0xffffffff),
            ring: const Color(0x0d000000),
            lift: const Color(0x2e000000),
          )
        : PortfolioInk._(
            ink: const Color(0xff0b0c0e),
            ink2: const Color(0xff131517),
            ink3: const Color(0xff1a1d20),
            line: const Color(0xff26292c),
            line2: const Color(0xff3c4145),
            fg: const Color(0xffeef1f2),
            fg2: const Color(0xffc2c8cb),
            fg3: const Color(0xff8b9296),
            fg4: const Color(0xff5e666b),
            accent: a,
            onSolid: const Color(0xff0b0c0e),
            ring: const Color(0x12ffffff),
            lift: const Color(0xbf000000),
          );
  }

  static const Color glass = Color(0xb8141619);
  static const Color glassInk = Color(0xffeef1f2);
}
