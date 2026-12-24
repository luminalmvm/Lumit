import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart' show StringCharacters;

import 'account.dart';
import 'reviews.dart' show ReviewVersion, reviewFailure;
import 'workspace.dart';

int _int(Object? v) => v is num ? v.toInt() : 0;
int? _intOrNull(Object? v) => v is num ? v.toInt() : null;
String _text(Object? v) => v is String ? v : '';
String? _textOrNull(Object? v) => v is String && v.isNotEmpty ? v : null;

T _pick<T extends Enum>(List<T> all, Object? name, T fallback) {
  for (final value in all) {
    if (value.name == name) return value;
  }
  return fallback;
}

enum PortfolioVisible { draft, public, password }

enum PortfolioLayout { rows, grid, column }

enum PortfolioGround { dark, light, auto }

enum PortfolioType { sans, serif, mono }

enum PortfolioAccent {
  spruce,
  azure,
  amber,
  violet,
  mint,
  teal,
  indigo,
  magenta,
  coral
}

class PortfolioDomain {
  final String name, state, error;
  final ({String type, String host, String value})? record;
  final bool stuck;

  const PortfolioDomain(this.name, this.state, this.error, this.record,
      {this.stuck = false});

  static PortfolioDomain? from(Object? j) {
    if (j is! Map<String, dynamic> || j['name'] is! String) return null;
    final r = j['record'];
    return PortfolioDomain(
      _text(j['name']),
      _text(j['state']),
      _text(j['error']),
      r is Map<String, dynamic>
          ? (
              type: _text(r['type']),
              host: _text(r['host']),
              value: _text(r['value'])
            )
          : null,
      stuck: j['stuck'] == true,
    );
  }

  bool get active => state == 'active';
  bool get failed => state == 'failed';
}

class PortfolioRemoval {
  final String reason, report, note;
  final int at;
  final String? appeal;

  const PortfolioRemoval(this.reason, this.at, this.report, this.note,
      this.appeal);

  static PortfolioRemoval? from(Object? j) => j is Map<String, dynamic>
      ? PortfolioRemoval(_text(j['reason']), _int(j['at']), _text(j['report']),
          _text(j['note']), _textOrNull(j['appeal']))
      : null;

  bool get copyright => reason == 'copyright';
}

class PortfolioPage {
  final int rev;
  final PortfolioVisible visible;
  final String? username, subdomain, address, previewUrl, avatar;
  final String name, headline, about;
  final List<String> links;
  final bool available, captions, search, embeds, domains, banned;
  final PortfolioLayout layout;
  final PortfolioGround ground;
  final PortfolioType type;
  final PortfolioAccent accent;
  final PortfolioDomain? domain;
  final PortfolioRemoval? removed;
  final int? offline;

  const PortfolioPage({
    this.rev = 0,
    this.visible = PortfolioVisible.draft,
    this.username,
    this.subdomain,
    this.address,
    this.previewUrl,
    this.avatar,
    this.name = '',
    this.headline = '',
    this.about = '',
    this.links = const [],
    this.available = false,
    this.captions = true,
    this.search = true,
    this.embeds = true,
    this.domains = false,
    this.banned = false,
    this.layout = PortfolioLayout.rows,
    this.ground = PortfolioGround.dark,
    this.type = PortfolioType.sans,
    this.accent = PortfolioAccent.spruce,
    this.domain,
    this.removed,
    this.offline,
  });

  factory PortfolioPage.from(Map<String, dynamic> j) => PortfolioPage(
        rev: _int(j['rev']),
        visible: _pick(
            PortfolioVisible.values, j['visible'], PortfolioVisible.draft),
        username: _textOrNull(j['username']),
        subdomain: _textOrNull(j['subdomain']),
        address: _textOrNull(j['address']),
        previewUrl: _textOrNull(j['preview_url']),
        avatar: _textOrNull(j['avatar']),
        name: _text(j['name']),
        headline: _text(j['headline']),
        about: _text(j['about']),
        links: [
          if (j['links'] case final List<dynamic> all)
            for (final l in all)
              if (l is String) l,
        ],
        available: j['available'] == true,
        captions: j['captions'] != false,
        search: j['search'] != false,
        embeds: j['embeds'] != false,
        domains: j['domains'] == true,
        banned: j['banned'] == true,
        layout:
            _pick(PortfolioLayout.values, j['layout'], PortfolioLayout.rows),
        ground:
            _pick(PortfolioGround.values, j['ground'], PortfolioGround.dark),
        type: _pick(PortfolioType.values, j['type'], PortfolioType.sans),
        accent:
            _pick(PortfolioAccent.values, j['accent'], PortfolioAccent.spruce),
        domain: PortfolioDomain.from(j['domain']),
        removed: PortfolioRemoval.from(j['removed']),
        offline: _intOrNull(j['offline']),
      );

  PortfolioPage copyWith({
    PortfolioVisible? visible,
    String? name,
    String? headline,
    String? about,
    List<String>? links,
    bool? available,
    bool? captions,
    bool? search,
    bool? embeds,
    PortfolioLayout? layout,
    PortfolioGround? ground,
    PortfolioType? type,
    PortfolioAccent? accent,
  }) =>
      PortfolioPage(
        rev: rev,
        visible: visible ?? this.visible,
        username: username,
        subdomain: subdomain,
        address: address,
        previewUrl: previewUrl,
        avatar: avatar,
        name: name ?? this.name,
        headline: headline ?? this.headline,
        about: about ?? this.about,
        links: links ?? this.links,
        available: available ?? this.available,
        captions: captions ?? this.captions,
        search: search ?? this.search,
        embeds: embeds ?? this.embeds,
        domains: domains,
        banned: banned,
        layout: layout ?? this.layout,
        ground: ground ?? this.ground,
        type: type ?? this.type,
        accent: accent ?? this.accent,
        domain: domain,
        removed: removed,
        offline: offline,
      );

  Map<String, Object?> get settings => {
        'visible': visible.name,
        'name': name,
        'headline': headline,
        'about': about,
        'links': links,
        'available': available,
        'captions': captions,
        'search': search,
        'embeds': embeds,
        'layout': layout.name,
        'ground': ground.name,
        'type': type.name,
        'accent': accent.name,
      };

  bool get live => visible != PortfolioVisible.draft;
}

bool portfolioLinkSendable(String link) {
  final uri = Uri.tryParse(link.trim());
  if (uri == null || link.length > 300) return false;
  return (uri.scheme == 'mailto' && uri.path.contains('@')) ||
      ((uri.scheme == 'http' || uri.scheme == 'https') && uri.host.contains('.'));
}

String? portfolioLinkFrom(String typed) {
  final t = typed.trim();
  final link = RegExp(r'^[a-z][a-z0-9+.-]*:', caseSensitive: false).hasMatch(t)
      ? t
      : RegExp(r'^[^@\s/:]+@[^@\s/:]+\.[^@\s/:]+$').hasMatch(t)
          ? 'mailto:$t'
          : 'https://$t';
  return portfolioLinkSendable(link) ? link : null;
}

final _control = RegExp(r'\p{Cc}', unicode: true);
final _controlButNewline = RegExp(r'[^\P{Cc}\n]', unicode: true);

String portfolioText(String text, int max, {bool newlines = false}) {
  final clean = text.replaceAll(newlines ? _controlButNewline : _control, '');
  if (clean.length <= max) return clean;
  final kept = StringBuffer();
  for (final c in clean.characters) {
    if (kept.length + c.length > max) break;
    kept.write(c);
  }
  return kept.toString();
}

class PortfolioPreview {
  final String title;
  final int? expires;
  final bool expired;
  final List<ReviewVersion> versions;
  final Map<int, String> posters;

  const PortfolioPreview({
    required this.title,
    this.expires,
    this.expired = false,
    this.versions = const [],
    this.posters = const {},
  });

  factory PortfolioPreview.from(Map<String, dynamic> j) {
    final versions = <ReviewVersion>[];
    final posters = <int, String>{};
    if (j['versions'] case final List<dynamic> all) {
      for (final v in all) {
        if (v is! Map<String, dynamic>) continue;
        final version = ReviewVersion.from({...v, 'state': 'ready'});
        versions.add(version);
        if (v['poster_url'] case final String url) posters[version.n] = url;
      }
    }
    return PortfolioPreview(
      title: _text(j['title']),
      expires: _intOrNull(j['expires']),
      expired: j['expired'] == true,
      versions: versions,
      posters: posters,
    );
  }
}

sealed class PortfolioItem {
  const PortfolioItem();

  static PortfolioItem? from(Object? j) => switch (j) {
        {'kind': 'heading'} => PortfolioHeading(_text((j as Map)['text'])),
        {'kind': 'preview', 'review': final String review} => PortfolioPiece(
            review: review,
            version: _intOrNull((j as Map)['version']),
            slug: _text(j['slug']),
            title: _text(j['title']),
            about: _text(j['about']),
            credits: _text(j['credits']),
            featured: j['featured'] == true,
            plays: _int(j['plays']),
            watch: [
              for (final at in const ['25', '50', '75', '100'])
                _int(switch (j['watch']) { final Map w => w[at], _ => null }),
            ],
            removed: PortfolioRemoval.from(j['removed']),
            preview: j['preview'] is Map<String, dynamic>
                ? PortfolioPreview.from(j['preview'] as Map<String, dynamic>)
                : const PortfolioPreview(title: ''),
          ),
        _ => null,
      };

  Map<String, Object?> toJson();
}

class PortfolioHeading extends PortfolioItem {
  final String text;
  const PortfolioHeading(this.text);

  @override
  Map<String, Object?> toJson() => {'kind': 'heading', 'text': text};

  @override
  bool operator ==(Object other) =>
      other is PortfolioHeading && other.text == text;

  @override
  int get hashCode => text.hashCode;
}

class PortfolioPiece extends PortfolioItem {
  final String review;
  final int? version;
  final String slug, title, about, credits;
  final bool featured;
  final int plays;
  final List<int> watch;
  final PortfolioRemoval? removed;
  final PortfolioPreview preview;

  const PortfolioPiece({
    required this.review,
    this.version,
    this.slug = '',
    this.title = '',
    this.about = '',
    this.credits = '',
    this.featured = false,
    this.plays = 0,
    this.watch = const [0, 0, 0, 0],
    this.removed,
    this.preview = const PortfolioPreview(title: ''),
  });

  PortfolioPiece copyWith(
          {Object? version = _same,
          String? title,
          String? about,
          String? credits,
          bool? featured}) =>
      PortfolioPiece(
        review: review,
        version: identical(version, _same) ? this.version : version as int?,
        slug: slug,
        title: title ?? this.title,
        about: about ?? this.about,
        credits: credits ?? this.credits,
        featured: featured ?? this.featured,
        plays: plays,
        watch: watch,
        removed: removed,
        preview: preview,
      );

  String get shownTitle => title.isEmpty ? preview.title : title;

  ReviewVersion? get shown {
    final all = preview.versions;
    if (all.isEmpty) return null;
    return all.firstWhere((v) => v.n == version, orElse: () => all.last);
  }

  String? get poster => switch (shown) {
        final v? => preview.posters[v.n],
        null => null,
      };

  double get aspect {
    final v = shown;
    if (v == null || v.width <= 0 || v.height <= 0) return 16 / 9;
    return v.width / v.height;
  }

  @override
  Map<String, Object?> toJson() => {
        'kind': 'preview',
        'review': review,
        'version': version,
        'title': title,
        'about': about,
        'credits': credits,
        'featured': featured,
      };

  @override
  bool operator ==(Object other) =>
      other is PortfolioPiece &&
      other.review == review &&
      other.version == version &&
      other.title == title &&
      other.about == about &&
      other.credits == credits &&
      other.featured == featured;

  @override
  int get hashCode =>
      Object.hash(review, version, title, about, credits, featured);
}

const Object _same = Object();

const int portfolioPieceTitle = 120,
    portfolioPieceAbout = 600,
    portfolioCredits = 300,
    portfolioHeadingMost = 60;

class PortfolioStats {
  final List<(String, int, int)> days;
  final int views, plays, finished, viewsBefore, playsBefore;
  final List<(String, int)> from, where;

  const PortfolioStats({
    this.days = const [],
    this.views = 0,
    this.plays = 0,
    this.finished = 0,
    this.viewsBefore = 0,
    this.playsBefore = 0,
    this.from = const [],
    this.where = const [],
  });

  factory PortfolioStats.from(Object? j) {
    if (j is! Map<String, dynamic>) return const PortfolioStats();
    List<(String, int)> pairs(Object? all) => [
          if (all case final List<dynamic> list)
            for (final p in list)
              if (p case [final String name, final num n]) (name, n.toInt()),
        ];
    final before = j['before'];
    return PortfolioStats(
      days: [
        if (j['days'] case final List<dynamic> all)
          for (final d in all)
            if (d case [final String day, final num views, final num plays])
              (day, views.toInt(), plays.toInt()),
      ],
      views: _int(j['views']),
      plays: _int(j['plays']),
      finished: _int(j['finished']),
      viewsBefore: before is Map ? _int(before['views']) : 0,
      playsBefore: before is Map ? _int(before['plays']) : 0,
      from: pairs(j['from']),
      where: pairs(j['where']),
    );
  }
}

class PortfolioLimits {
  final int items, links, about, headings;
  const PortfolioLimits(
      {this.items = 60, this.links = 8, this.about = 2000, this.headings = 20});

  factory PortfolioLimits.from(Object? j) => j is Map<String, dynamic>
      ? PortfolioLimits(
          items: _intOrNull(j['items']) ?? 60,
          links: _intOrNull(j['links']) ?? 8,
          about: _intOrNull(j['about']) ?? 2000,
          headings: _intOrNull(j['headings']) ?? 20,
        )
      : const PortfolioLimits();
}

typedef PortfolioSnapshot = ({PortfolioPage page, List<PortfolioItem> items});

typedef PortfolioSubdomain = ({
  bool free,
  String? why,
  List<String> suggest,
  String? failed
});

class PortfolioState extends ChangeNotifier {
  final AccountState account;
  PortfolioState(this.account);

  PortfolioPage? page;
  List<PortfolioItem> items = const [];
  PortfolioStats stats = const PortfolioStats();
  PortfolioLimits limits = const PortfolioLimits();
  int days = 30;
  bool loaded = false;
  String? failure;
  DateTime read = DateTime(0);
  int _rev = 0;
  int _writing = 0;
  bool get saving => _writing > 0;
  Future<void> _line = Future.value();
  final List<PortfolioSnapshot> _undo = [], _redo = [];
  PortfolioSnapshot? _safe;
  String? _who;
  bool _gone = false, _started = false, _telling = false;

  void Function({String? review, bool card})? show;
  void Function(String title, String review, VoidCallback see)? _tell;

  void Function(String title, String review, VoidCallback see)? get tell =>
      _tell;
  set tell(void Function(String title, String review, VoidCallback see)? v) {
    _tell = v;
    if (v != null && _started) _accountChanged();
  }

  bool get canUndo => _undo.isNotEmpty;
  bool get canRedo => _redo.isNotEmpty;

  Iterable<PortfolioPiece> get pieces => items.whereType<PortfolioPiece>();

  bool has(String review) => pieces.any((p) => p.review == review);

  void start() {
    if (_started) return;
    _started = true;
    account.addListener(_accountChanged);
    _accountChanged();
  }

  void _accountChanged() {
    final who = account.account?.id;
    if (who != _who) _forget(who);
    final mark = account.account?.portfolio?.removedAt;
    if (who == null || mark == null || _telling || mark <= _told(who)) return;
    _telling = true;
    unawaited(_sayTakenDown().then((shown) {
      _telling = false;
      if (shown) _keepTold(who, mark);
    }));
  }

  Future<bool> _sayTakenDown() async {
    final read = await refresh();
    final say = tell;
    final page = this.page;
    if (!read || say == null || page == null) return false;
    PortfolioPiece? newest;
    for (final p in pieces) {
      if (p.removed case final r? when r.at >= (newest?.removed?.at ?? 0)) {
        newest = p;
      }
    }
    final pageAt = page.removed?.at ?? 0;
    if (newest != null && (newest.removed?.at ?? 0) >= pageAt) {
      final review = newest.review;
      say(newest.shownTitle, review, () => show?.call(review: review, card: true));
    } else if (page.removed != null) {
      say('', '', () => show?.call());
    }
    return true;
  }

  File get _toldFile => File('${Workspace.storeFile().parent.path}'
      '${Platform.pathSeparator}portfolio.json');

  int _told(String who) {
    try {
      final j = jsonDecode(_toldFile.readAsStringSync());
      if (j is Map && j[who] is num) return (j[who] as num).toInt();
    } catch (_) {}
    return 0;
  }

  void _keepTold(String who, int at) {
    try {
      Map<String, dynamic> j = {};
      try {
        final was = jsonDecode(_toldFile.readAsStringSync());
        if (was is Map<String, dynamic>) j = was;
      } catch (_) {}
      j[who] = at;
      _toldFile.writeAsStringSync(jsonEncode(j));
    } catch (_) {}
  }

  void _forget(String? who) {
    _who = who;
    page = null;
    items = const [];
    stats = const PortfolioStats();
    loaded = false;
    failure = null;
    _rev = 0;
    _safe = null;
    _undo.clear();
    _redo.clear();
    notifyListeners();
  }

  void clearHistory() {
    _undo.clear();
    _redo.clear();
  }

  String get _q => '?days=$days';

  Future<bool> refresh() async {
    final who = account.account?.id;
    if (who != _who) _forget(who);
    if (who == null) return false;
    try {
      final j = await account.call('GET', '/v1/portfolio$_q');
      if (_gone || account.account?.id != who) return false;
      final rev = switch (j['page']) { {'rev': final num r} => r.toInt(), _ => 0 };
      if (_writing == 0 && rev >= _rev) _adopt(j);
      loaded = true;
      failure = null;
    } on CloudError catch (e) {
      if (_gone) return false;
      failure = reviewFailure(e);
      notifyListeners();
      return false;
    }
    notifyListeners();
    return true;
  }

  void _adopt(Map<String, dynamic> j) {
    if (j['page'] case final Map<String, dynamic> p) {
      page = PortfolioPage.from(p);
      _rev = page!.rev;
      read = DateTime.now();
    }
    items = List.unmodifiable([
      if (j['items'] case final List<dynamic> all)
        for (final i in all)
          if (PortfolioItem.from(i) case final item?) item,
    ]);
    stats = PortfolioStats.from(j['stats']);
    limits = PortfolioLimits.from(j['limits']);
    if (page case final p?) _safe = (page: p, items: items);
  }

  Future<String?> _send(Future<Map<String, dynamic>> Function() call) {
    final who = account.account?.id;
    _writing++;
    notifyListeners();
    final done = Completer<String?>();
    _line = _line.then((_) async {
      String? why;
      Map<String, dynamic>? answer, now;
      try {
        if (account.account?.id != who) throw const CloudError('signed_out');
        answer = await call().timeout(const Duration(seconds: 45));
      } on CloudError catch (e) {
        why = reviewFailure(e);
        if (e.body['now'] case final Map<String, dynamic> body) now = body;
      } catch (_) {
        why = 'unknown';
      } finally {
        _writing--;
      }
      if (!_gone && account.account?.id == who) {
        try {
          if (answer != null) {
            if (answer['page'] case {'rev': final num r}) _rev = r.toInt();
            if (_writing == 0) _adopt(answer);
            failure = null;
          } else {
            failure = why;
            if (now != null) {
              _adopt(now);
            } else if (_writing == 0) {
              if (!await refresh() && _safe != null) {
                page = _safe!.page;
                items = _safe!.items;
              }
              failure = why;
            }
          }
        } catch (_) {
          failure = 'unknown';
        }
        notifyListeners();
      } else if (!_gone && _writing == 0) {
        unawaited(refresh());
      }
      done.complete(why);
    });
    return done.future;
  }

  void _remember() {
    final now = page;
    if (now == null) return;
    _undo.add((page: now, items: items));
    if (_undo.length > 100) _undo.removeAt(0);
    _redo.clear();
  }

  Future<String?> change(PortfolioPage Function(PortfolioPage) edit) {
    final before = page;
    if (before == null) return Future.value('unknown');
    final after = edit(before);
    final was = before.settings, next = after.settings;
    final changed = {
      for (final key in next.keys)
        if (!_equal(was[key], next[key])) key: next[key],
    };
    if (changed.isEmpty) return Future.value();
    if (changed.keys.any((key) => key != 'visible')) _remember();
    page = after;
    notifyListeners();
    return _send(
        () => account.call('PATCH', '/v1/portfolio$_q', body: changed));
  }

  Future<String?> arrange(List<PortfolioItem> next, {bool remember = true}) {
    if (page == null) {
      failure ??= 'unknown';
      notifyListeners();
      return Future.value(failure);
    }
    if (listEquals(next, items)) return Future.value();
    if (remember) _remember();
    items = List.unmodifiable(next);
    notifyListeners();
    return _send(() => account.call('PUT', '/v1/portfolio/items$_q', body: {
          'base': _rev,
          'items': [for (final i in items) i.toJson()],
        }));
  }

  Future<String?> add(String review) {
    if (page != null) {
      if (has(review)) return Future.value();
      _remember();
      final at = items.firstOrNull is PortfolioHeading ? 1 : 0;
      final known = PortfolioPiece(review: review);
      items = List.unmodifiable([...items]..insert(at, known));
      notifyListeners();
    }
    return _send(() => account.call('POST', '/v1/portfolio/items$_q',
        body: {'review': review, 'version': null}));
  }

  Future<String?> drop(String review) {
    if (page != null) {
      if (!has(review)) return Future.value();
      _remember();
      items = List.unmodifiable([
        for (final i in items)
          if (i is! PortfolioPiece || i.review != review) i,
      ]);
      notifyListeners();
    }
    return _send(() => account.call(
        'DELETE', '/v1/portfolio/items/${Uri.encodeComponent(review)}$_q'));
  }

  Future<String?> edit(String review, Map<String, Object?> change) {
    final at = items.indexWhere((i) => i is PortfolioPiece && i.review == review);
    if (at < 0) return Future.value();
    final was = items[at] as PortfolioPiece;
    final next = was.copyWith(
      title: change['title'] as String?,
      about: change['about'] as String?,
      credits: change['credits'] as String?,
      version: change.containsKey('version') ? change['version'] : was.version,
      featured: change['featured'] as bool?,
    );
    if (next == was) return Future.value();
    _remember();
    items = List.unmodifiable([
      for (final (i, item) in items.indexed)
        if (i == at)
          next
        else if (item is PortfolioPiece && change['featured'] == true)
          item.copyWith(featured: false)
        else
          item,
    ]);
    notifyListeners();
    return _send(() => account.call(
        'PATCH', '/v1/portfolio/items/${Uri.encodeComponent(review)}$_q',
        body: change));
  }

  Future<String?> feature(String review, bool on) =>
      edit(review, {'featured': on});

  Future<String?> move(int from, int to) {
    if (from < 0 || from >= items.length) return Future.value();
    final next = [...items];
    final item = next.removeAt(from);
    final at = to.clamp(0, next.length);
    if (at == from) return Future.value();
    next.insert(at, item);
    return arrange(next);
  }

  Future<String?> setHeading(int index, String text) =>
      index < 0 || index >= items.length || items[index] is! PortfolioHeading
          ? Future.value()
          : arrange([...items]..[index] = PortfolioHeading(text));

  Future<String?> removeAt(int index) => switch (items.elementAtOrNull(index)) {
        PortfolioPiece(:final review) => drop(review),
        PortfolioHeading() => arrange([...items]..removeAt(index)),
        null => Future.value(),
      };

  Future<String?> addHeading(String text, {int? at}) =>
      arrange([...items]..insert(at ?? items.length, PortfolioHeading(text)));

  Future<String?> restore(PortfolioItem item, int at) {
    if (item is PortfolioPiece && has(item.review)) return Future.value();
    return arrange([...items]..insert(at.clamp(0, items.length), item));
  }

  Future<String?> undo() => _turn(_undo, _redo);
  Future<String?> redo() => _turn(_redo, _undo);

  Future<String?> _turn(
      List<PortfolioSnapshot> from, List<PortfolioSnapshot> to) async {
    final now = page;
    if (from.isEmpty || now == null) return null;
    final back = from.removeLast();
    to.add((page: now, items: items));
    final was = now.settings, then = back.page.settings;
    final patch = {
      for (final key in then.keys)
        if (key != 'visible' && !_equal(was[key], then[key])) key: then[key],
    };
    final b = back.page;
    page = now.copyWith(
      name: b.name,
      headline: b.headline,
      about: b.about,
      links: b.links,
      available: b.available,
      captions: b.captions,
      search: b.search,
      embeds: b.embeds,
      layout: b.layout,
      ground: b.ground,
      type: b.type,
      accent: b.accent,
    );
    notifyListeners();
    final why = await Future.wait([
      if (patch.isNotEmpty)
        _send(() => account.call('PATCH', '/v1/portfolio$_q', body: patch)),
      if (!listEquals(back.items, items))
        arrange(back.items, remember: false),
    ]);
    return why.nonNulls.firstOrNull;
  }

  static bool _equal(Object? a, Object? b) =>
      a is List && b is List ? listEquals(a, b) : a == b;

  Future<String?> setSubdomain(String name) => _send(() => account.call(
      'PATCH', '/v1/portfolio$_q',
      body: {'subdomain': name.trim().toLowerCase()}));

  Future<PortfolioSubdomain> checkSubdomain(String name) async {
    try {
      final j = await account.call('GET',
          '/v1/portfolio/subdomain?name=${Uri.encodeQueryComponent(name.trim().toLowerCase())}');
      return (
        free: j['free'] == true,
        why: _textOrNull(j['why']),
        suggest: [
          if (j['suggest'] case final List<dynamic> all)
            for (final s in all)
              if (s is String) s,
        ],
        failed: null,
      );
    } on CloudError catch (e) {
      return (
        free: false,
        why: null,
        suggest: const <String>[],
        failed: reviewFailure(e)
      );
    }
  }

  Future<String?> publish(PortfolioVisible visible, {String? password}) {
    final now = page;
    if (now == null) return Future.value('unknown');
    page = now.copyWith(visible: visible);
    notifyListeners();
    return _send(() => account.call('PATCH', '/v1/portfolio$_q', body: {
          'visible': visible.name,
          if (password != null) 'password': password,
        }));
  }

  Future<String?> setAvatar(Uint8List? png) => _send(() => png == null
      ? account.call('DELETE', '/v1/portfolio/avatar$_q')
      : account.call('PUT', '/v1/portfolio/avatar$_q',
          bytes: png, contentType: 'image/png'));

  Future<Uint8List?> avatarBytes() async {
    final url = page?.avatar;
    if (url == null) return null;
    final client = HttpClient();
    try {
      final r = await (await client.getUrl(Uri.parse(url))).close();
      return r.statusCode == 200
          ? await consolidateHttpClientResponseBytes(r)
          : null;
    } catch (_) {
      return null;
    } finally {
      client.close();
    }
  }

  Future<bool> countDays(int n) {
    days = n;
    notifyListeners();
    return refresh();
  }

  Future<String?> connectDomain(String name) => _send(() => account.call(
      'PUT', '/v1/portfolio/domain$_q',
      body: {'name': name.trim().toLowerCase()}));

  Future<String?> checkDomain() => _send(
      () => account.call('POST', '/v1/portfolio/domain/check$_q'));

  Future<String?> dropDomain() =>
      _send(() => account.call('DELETE', '/v1/portfolio/domain$_q'));

  Future<String?> appeal(String report, String text,
          {({String name, String address, String phone})? counter}) =>
      _send(() => account.call('POST', '/v1/portfolio/appeals$_q', body: {
            'report': report,
            'text': text,
            if (counter != null)
              'counter': {
                'name': counter.name,
                'address': counter.address,
                'phone': counter.phone,
                'agree': true,
              },
          }));

  @override
  void dispose() {
    _gone = true;
    if (_started) account.removeListener(_accountChanged);
    super.dispose();
  }
}
