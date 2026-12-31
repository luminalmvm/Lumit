import '../l10n/strings.dart';

List<(String, String, String)> get expressionStarters => [
      ('wiggle', l10n.expressionStarterWiggle, 'wiggle(2, 20)'),
      ('loop', l10n.expressionStarterLoop, 'loopOut("cycle")'),
      (
        'bounce',
        l10n.expressionStarterBounce,
        'var t = time - inPoint;\n'
            'value + 40 * Math.sin(t * 6 * Math.PI) / Math.exp(t * 5)'
      ),
      ('over-time', l10n.expressionStarterOverTime, 'value + time * 30'),
    ];
