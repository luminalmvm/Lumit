import 'dart:async';

import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../src/rust/api/cache.dart';
import '../widgets/controls.dart';
import 'pro_window.dart' show writtenBytes;
import 'question_window.dart';

class TimelineCacheUsage extends StatefulWidget {
  const TimelineCacheUsage({super.key});

  @override
  State<TimelineCacheUsage> createState() => _TimelineCacheUsageState();
}

class _TimelineCacheUsageState extends State<TimelineCacheUsage> {
  StreamSubscription<int>? _reading;
  Timer? _refresh;
  int? _bytes;
  bool _busy = false;
  bool _readFailed = false;
  bool _clearFailed = false;

  @override
  void initState() {
    super.initState();
    _measure();
  }

  void _measure() {
    int total = 0;
    bool failed = false;
    _reading = timelineCacheBytes(clear: false).listen(
      (bytes) => total = bytes,
      onError: (Object _) => failed = true,
      onDone: () {
        if (!mounted) return;
        if (failed != _readFailed || (!failed && total != _bytes)) {
          setState(() {
            _readFailed = failed;
            if (!failed) _bytes = total;
          });
        }
        _refresh = Timer(const Duration(seconds: 5), _measure);
      },
    );
  }

  Future<void> _clear() async {
    setState(() => _busy = true);
    final confirmed = await showLumitModal<bool>(
      context: context,
      builder: (close) => QuestionWindow(
        title: l10n.clear,
        body: l10n.clearWaveformsAndStripsQuestion,
        keyPrefix: 'timeline-cache-clear',
        onClose: () => close(false),
        actions: [
          questionPlain(
              'timeline-cache-cancel', l10n.cancel, () => close(false)),
          questionFilled(
              'timeline-cache-confirm', l10n.clear, () => close(true)),
        ],
      ),
    );
    if (!mounted) return;
    if (confirmed != true) {
      setState(() => _busy = false);
      return;
    }
    _refresh?.cancel();
    await _reading?.cancel();
    if (!mounted) return;
    final before = _bytes ?? 0;
    bool failed = false;
    try {
      await for (final cleared in timelineCacheBytes(clear: true)) {
        if (!mounted) return;
        setState(() {
          _clearFailed = false;
          _bytes = (before - cleared).clamp(0, before);
        });
      }
    } catch (_) {
      failed = true;
    }
    if (!mounted) return;
    setState(() {
      _clearFailed = failed;
      _readFailed = false;
      _busy = false;
    });
    _measure();
  }

  @override
  void dispose() {
    _reading?.cancel();
    _refresh?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (_clearFailed) Text(l10n.timelineCacheClearFailed, style: t.small),
        if (_clearFailed) const SizedBox(width: 8),
        Text(
          _readFailed
              ? l10n.timelineCacheUnavailable
              : _bytes == null
                  ? '…'
                  : writtenBytes(_bytes!),
          style: t.small,
        ),
        const SizedBox(width: 8),
        HouseButton(
          key: const ValueKey('settings-timeline-cache-clear'),
          small: true,
          onPressed:
              !_busy && ((_bytes ?? 0) > 0 || _readFailed) ? _clear : null,
          child: Text(l10n.clear, style: t.small),
        ),
      ],
    );
  }
}
