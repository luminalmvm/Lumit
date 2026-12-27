import 'dart:async';
import 'dart:io';

import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../src/rust/api/cache.dart';
import '../state/cache_dir.dart';
import '../state/media_library.dart';
import '../widgets/controls.dart';
import 'pro_window.dart' show writtenBytes;
import 'question_window.dart';
import 'settings_account.dart' show askBefore;

Future<int> _posters({bool clear = false}) async {
  var bytes = 0;
  final folder = assetPosterFolder();
  if (!await folder.exists()) return 0;
  await for (final file in folder.list(followLinks: false)) {
    if (file is! File || !file.path.endsWith('.tile')) continue;
    final size = await file.length();
    if (clear) await file.delete();
    bytes += size;
  }
  return bytes;
}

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

  int _run = 0;

  void _measure() {
    int total = 0;
    bool failed = false;
    final run = ++_run;
    _reading = timelineCacheBytes(clear: false).listen(
      (bytes) => total = bytes,
      onError: (Object _) => failed = true,
      onDone: () async {
        try {
          total += await _posters();
        } catch (_) {
          failed = true;
        }
        if (!mounted || run != _run) return;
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
    _run++;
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
      await _posters(clear: true);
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

class LibraryUsage extends StatefulWidget {
  const LibraryUsage({super.key});

  @override
  State<LibraryUsage> createState() => _LibraryUsageState();
}

class _LibraryUsageState extends State<LibraryUsage> {
  final MediaLibrary _library = MediaLibrary.current;
  List<({String path, int bytes})>? _unused;
  bool _failed = false;

  @override
  void initState() {
    super.initState();
    _library.addListener(_measure);
    _library.ready.then((_) => _measure());
  }

  @override
  void dispose() {
    _library.removeListener(_measure);
    super.dispose();
  }

  Future<void> _measure() async {
    if (!mounted || _library.busy) return;
    List<({String path, int bytes})>? found;
    try {
      found = await _library.unused();
    } catch (_) {
      found = null;
    }
    if (mounted) {
      setState(() {
        _unused = found;
        _failed = found == null;
      });
    }
  }

  Future<void> _clear() async {
    final confirmed = {for (final file in _unused!) file.path};
    if (!await askBefore(
        context, l10n.libraryUnusedAsk(confirmed.length), l10n.clear)) {
      return;
    }
    try {
      await _library.clearUnused(confirmed);
    } catch (_) {
      if (mounted) setState(() => _failed = true);
      return;
    }
    await _measure();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Row(mainAxisSize: MainAxisSize.min, children: [
      Text(
          _failed
              ? l10n.timelineCacheUnavailable
              : _unused == null
                  ? '…'
                  : writtenBytes(_unused!.fold(0, (sum, f) => sum + f.bytes)),
          style: t.small),
      const SizedBox(width: 8),
      HouseButton(
        key: const ValueKey('settings-library-clear'),
        small: true,
        onPressed: _unused?.isNotEmpty == true ? _clear : null,
        child: Text(l10n.clear, style: t.small),
      ),
    ]);
  }
}
