import 'dart:async';

import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/portfolio.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'portfolio_popups.dart';
import 'profile_chip.dart' show SyncRing;

String portfolioWhy(String? why) => switch (why) {
      'shape' => l10n.portfolioErrorAddressShape,
      'ends' || 'hyphens' => l10n.portfolioErrorAddressHyphens,
      'reserved' => l10n.portfolioErrorAddressReserved,
      'taken' => l10n.portfolioErrorAddressTaken,
      _ => '',
    };

class PortfolioAddress extends StatefulWidget {
  final PortfolioState portfolio;
  final bool publish;
  final String? password;
  final VoidCallback close;
  final void Function(String words) say;
  final VoidCallback published;
  const PortfolioAddress({
    super.key,
    required this.portfolio,
    required this.publish,
    required this.close,
    required this.say,
    required this.published,
    this.password,
  });

  @override
  State<PortfolioAddress> createState() => _PortfolioAddressState();
}

class _PortfolioAddressState extends State<PortfolioAddress> {
  late final _name = TextEditingController(text: _start);
  final _domain = TextEditingController();
  Timer? _wait;
  Future<void>? _pending;
  PortfolioSubdomain? _answer;
  bool _checking = false, _saving = false, _red = false;
  bool _connecting = false, _dropping = false;
  String? _domainError;
  int _shakes = 0;

  PortfolioState get _p => widget.portfolio;

  String get _start {
    final page = _p.page;
    return page?.subdomain ??
        (page?.username ?? '').replaceAll(RegExp(r'[_.]'), '-');
  }

  @override
  void initState() {
    super.initState();
    _was = _name.text;
    _name.addListener(_typed);
    if (_name.text.isNotEmpty) _pending = _check();
  }

  @override
  void dispose() {
    _wait?.cancel();
    _name.dispose();
    _domain.dispose();
    super.dispose();
  }

  late String _was;

  void _typed() {
    String clean(String text) =>
        text.toLowerCase().replaceAll(RegExp(r'[^a-z0-9-]'), '');
    final fixed = clean(_name.text);
    if (fixed != _name.text) {
      _name.value = TextEditingValue(
          text: fixed,
          selection: TextSelection.collapsed(
              offset: clean(_name.selection.textBefore(_name.text)).length));
      return;
    }
    if (fixed == _was) return;
    _was = fixed;
    _wait?.cancel();
    setState(() {
      _answer = null;
      _red = false;
      _checking = fixed.isNotEmpty;
    });
    _wait = Timer(const Duration(milliseconds: 450), () => _pending = _check());
  }

  Future<void> _check() async {
    final name = _name.text;
    if (name.isEmpty) return;
    setState(() => _checking = true);
    final answer = await _p.checkSubdomain(name);
    if (!mounted || name != _name.text) return;
    setState(() {
      _answer = answer;
      _checking = false;
    });
  }

  Future<void> _take([String? name]) async {
    if (name != null) _name.text = name;
    if (_wait?.isActive ?? false) {
      _wait!.cancel();
      _pending = _check();
    }
    await _pending;
    if (!mounted) return;
    final answer = _answer;
    if (answer == null || _saving) return;
    if (!answer.free) {
      if (answer.failed == null) {
        setState(() {
          _red = true;
          _shakes++;
        });
      }
      return;
    }
    setState(() => _saving = true);
    final page = _p.page;
    String? why;
    if (page?.subdomain != _name.text) why = await _p.setSubdomain(_name.text);
    if (why == null && widget.publish) {
      why = await _p.publish(
          widget.password == null
              ? PortfolioVisible.public
              : PortfolioVisible.password,
          password: widget.password);
    }
    if (!mounted) return;
    setState(() => _saving = false);
    if (why == null) {
      widget.close();
      if (widget.publish) widget.published();
    } else if (why == 'subdomain_taken') {
      _pending = _check();
    } else {
      widget.say(portfolioErrorText(why));
    }
  }

  Future<void> _domainCall(Future<String?> Function() call) async {
    setState(() {
      _connecting = true;
      _domainError = null;
    });
    final why = await call();
    if (mounted) {
      setState(() {
        _connecting = false;
        _dropping = false;
        _domainError = why == null ||
                (why == 'domains_unavailable' &&
                    (_p.page?.domain?.stuck ?? false))
            ? null
            : portfolioErrorText(why);
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final page = _p.page;
    final answer = _answer;
    final refused = answer != null && !answer.free;
    final free = answer?.free ?? false;
    final domain = page?.domain;
    final mark = _checking || _saving
        ? const SizedBox(width: 14, height: 14, child: SyncRing())
        : free
            ? const DoneMark(arrives: true, size: 14)
            : const SizedBox(width: 14, height: 14);
    final why = answer?.failed != null
        ? portfolioErrorText(answer!.failed!)
        : refused
            ? portfolioWhy(answer.why)
            : null;
    final busy = _connecting
        ? const SizedBox(width: 12, height: 12, child: SyncRing())
        : null;
    return Padding(
      padding: const EdgeInsets.all(12),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          portfolioLabel(t, l10n.portfolioAddress),
          Row(
            children: [
              Expanded(
                child: Shake(
                  count: _shakes,
                  child: Container(
                    foregroundDecoration:
                        (_red ? t.m.pickRing(error: true) : null) ??
                            const BoxDecoration(),
                    height: dialogControlHeight,
                    child: PortfolioGrab((node) => HouseTextField(
                      key: const ValueKey('portfolio-address-field'),
                      controller: _name,
                      focusNode: node,
                      width: double.infinity,
                      padding: const EdgeInsets.symmetric(horizontal: 8),
                      style: t.mono.copyWith(fontSize: 11, color: t.textPrimary),
                      onSubmitted: (_) => unawaited(_take()),
                    )),
                  ),
                ),
              ),
              const SizedBox(width: 6),
              Text('.lumitlab.com',
                  style: t.mono.copyWith(fontSize: 11, color: t.textMuted)),
              const SizedBox(width: 8),
              mark,
            ],
          ),
          if (why != null) ...[
            const SizedBox(height: 6),
            Text(why,
                key: const ValueKey('portfolio-address-why'),
                style: t.small.copyWith(
                    color: _red || answer?.failed != null
                        ? t.error
                        : t.textSecondary)),
            if (answer!.suggest.isNotEmpty) ...[
              const SizedBox(height: 6),
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  for (final s in answer.suggest)
                    HouseButton(
                      key: ValueKey<String>('portfolio-suggest-$s'),
                      small: true,
                      onPressed: () => unawaited(_take(s)),
                      child: Text(s,
                          style: t.mono
                              .copyWith(fontSize: 10, color: t.textPrimary)),
                    ),
                ],
              ),
            ],
          ],
          const SizedBox(height: 10),
          Align(
            alignment: AlignmentDirectional.centerEnd,
            child: HouseButton(
              key: const ValueKey('portfolio-address-set'),
              small: true,
              primary: true,
              onPressed: _name.text.isEmpty || _saving
                  ? null
                  : () => unawaited(_take()),
              child: Text(
                  widget.publish ? l10n.portfolioPublish : l10n.reviewPasswordSet,
                  style: t.small),
            ),
          ),
          if (page?.domains ?? false) ...[
            const SizedBox(height: 14),
            portfolioLabel(t, l10n.portfolioOwnDomain),
            if (domain == null)
              Row(
                children: [
                  Expanded(
                    child: portfolioWell(t, 'portfolio-domain', _domain,
                        error: _domainError != null,
                        hint: 'www.example.com',
                        onSubmitted: (_) => unawaited(
                            _domainCall(() => _p.connectDomain(_domain.text)))),
                  ),
                  const SizedBox(width: 8),
                  HouseButton(
                    key: const ValueKey('portfolio-domain-connect'),
                    small: true,
                    onPressed: _connecting
                        ? null
                        : () => unawaited(
                            _domainCall(() => _p.connectDomain(_domain.text))),
                    child: busy ?? Text(l10n.portfolioConnect, style: t.small),
                  ),
                ],
              )
            else ...[
              Row(
                children: [
                  Expanded(
                    child: Text(domain.name,
                        style:
                            t.mono.copyWith(fontSize: 11, color: t.textPrimary)),
                  ),
                  if (_dropping) ...[
                    HouseButton(
                      key: const ValueKey('portfolio-domain-remove-yes'),
                      small: true,
                      onPressed: _connecting
                          ? null
                          : () => unawaited(_domainCall(_p.dropDomain)),
                      child: busy ?? Text(l10n.portfolioRemove, style: t.small),
                    ),
                    const SizedBox(width: 6),
                    HouseButton(
                      key: const ValueKey('portfolio-domain-remove-no'),
                      small: true,
                      frameless: true,
                      onPressed: () => setState(() => _dropping = false),
                      child: Text(l10n.cancel, style: t.small),
                    ),
                  ] else
                    HouseButton(
                      key: const ValueKey('portfolio-domain-remove'),
                      small: true,
                      frameless: true,
                      onPressed: () => setState(() => _dropping = true),
                      child: Text(l10n.portfolioRemove, style: t.small),
                    ),
                ],
              ),
              if (!domain.active && domain.record != null) ...[
                const SizedBox(height: 8),
                Container(
                  padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 7),
                  decoration: BoxDecoration(
                      color: t.m.sunk,
                      borderRadius: BorderRadius.circular(t.m.rSm)),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                            '${domain.record!.type}   ${domain.record!.host}   →   ${domain.record!.value}',
                            style: t.mono
                                .copyWith(fontSize: 10, color: t.textPrimary)),
                      ),
                      GestureDetector(
                        key: const ValueKey('portfolio-record-copy'),
                        onTap: () =>
                            unawaited(portfolioCopy(domain.record!.value)),
                        child: glyph.LumitIcon(LumitIcons.copy,
                            size: 12, colour: t.textMuted),
                      ),
                    ],
                  ),
                ),
              ],
              const SizedBox(height: 8),
              Row(
                children: [
                  if (domain.active)
                    const DoneMark(size: 12)
                  else if (domain.failed)
                    glyph.LumitIcon(LumitIcons.missing,
                        size: 12, colour: t.error)
                  else
                    const SizedBox(width: 12, height: 12, child: SyncRing()),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                        domain.active
                            ? l10n.portfolioDomainLive
                            : domain.stuck
                                ? l10n.portfolioDomainStuck
                                : domain.failed
                                    ? (domain.error.isNotEmpty
                                        ? domain.error
                                        : portfolioErrorText('unknown'))
                                    : l10n.portfolioDomainWaiting,
                        key: const ValueKey('portfolio-domain-state'),
                        style: domain.failed
                            ? t.small.copyWith(color: t.error)
                            : t.small),
                  ),
                  if (!domain.active && !domain.stuck)
                    HouseButton(
                      key: const ValueKey('portfolio-domain-check'),
                      small: true,
                      onPressed: _connecting
                          ? null
                          : () => unawaited(_domainCall(_p.checkDomain)),
                      child: busy ?? Text(l10n.portfolioCheckNow, style: t.small),
                    ),
                ],
              ),
            ],
            if (_domainError case final why?)
              Padding(
                padding: const EdgeInsets.only(top: 6),
                child: Text(why,
                    key: const ValueKey('portfolio-domain-error'),
                    style: t.small.copyWith(color: t.error)),
              ),
          ],
        ],
      ),
    );
  }
}

Future<void> showPortfolioAddress(BuildContext context, PortfolioState p,
        Offset at, void Function(String) say, VoidCallback published,
        {bool publish = false, String? password}) =>
    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) => FloatSurface(
        width: 330,
        child: ListenableBuilder(
          listenable: p,
          builder: (context, _) => PortfolioAddress(
              portfolio: p,
              publish: publish,
              password: password,
              close: () => close(null),
              say: say,
              published: published),
        ),
      ),
    );
