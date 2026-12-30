// Fetching something over the network, and checking that what arrived is what
// was published.
//
// # In plain terms
//
// A newer Lumit (`updates.dart`) and an addon (`addons.dart`) both come down
// from the internet, only ever on a click. The steps they share live here: ask a
// URL for text, stream a large file to disk, and check it is what was published
// before anything is done with it. Services are handed them, so tests can fake one.

import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart' as crypto;
import 'package:lumit_flutter/l10n/strings.dart';

/// Asking a URL for text. Injected so a test can answer without a network.
typedef TextFetcher = Future<String> Function(Uri url);

/// Fetching a file. [onProgress] is called with bytes received and the total
/// expected; [cancelled] is asked as it goes and a true answer abandons the
/// download. Injected for the same reason.
typedef AssetDownloader = Future<void> Function(
  Uri url,
  File into, {
  required void Function(int received, int total) onProgress,
  required bool Function() cancelled,
});

const Duration downloadConnectTimeout = Duration(seconds: 10);
const Duration downloadStalled = Duration(seconds: 30);

const String verifyIncomplete = 'incomplete';

const String verifyChecksum = 'checksum';

/// Read [url] as text, asking for [accept] where the server offers more than
/// one shape of answer.
///
/// Nothing is authenticated: everything Lumit reads this way is public, so
/// asking anonymously means Lumit never holds a token.
Future<String> fetchText(Uri url, {String? accept}) async {
  final client = HttpClient()..connectionTimeout = downloadConnectTimeout;
  Future<String> read() async {
    final request = await client.getUrl(url);
    request.headers.set(HttpHeaders.userAgentHeader, 'Lumit');
    if (accept != null) request.headers.set(HttpHeaders.acceptHeader, accept);
    final response = await request.close();
    if (response.statusCode != 200) {
      // Drained rather than dropped: an undrained response holds the socket.
      await response.drain<void>();
      throw HttpException(l10n.updateServerAnswered('${response.statusCode}'),
          uri: url);
    }
    return await response.transform(utf8.decoder).join();
  }

  try {
    return await read().timeout(downloadStalled);
  } finally {
    client.close(force: true);
  }
}

File _tagOf(File into) => File('${into.path}.etag');

bool downloadStarted(File into) =>
    into.existsSync() && _tagOf(into).existsSync();

Future<int> downloadedBytes(File into) async {
  if (!await _tagOf(into).exists()) return 0;
  final info = await into.stat();
  return info.type == FileSystemEntityType.file ? info.size : 0;
}

void discardDownload(File into) {
  for (final file in [into, _tagOf(into)]) {
    try {
      if (file.existsSync()) file.deleteSync();
    } catch (_) {
    }
  }
}

Future<HttpClientResponse> _ask(HttpClient client, Uri url,
    {String? range, Duration stalled = downloadStalled}) {
  Future<HttpClientResponse> answer() async {
    final request = await client.getUrl(url);
    request.headers.set(HttpHeaders.userAgentHeader, 'Lumit');
    request.headers.set(HttpHeaders.acceptEncodingHeader, 'identity');
    if (range != null) request.headers.set(HttpHeaders.rangeHeader, range);
    return request.close();
  }

  return answer().timeout(stalled,
      onTimeout: () => throw HttpException(l10n.updateIncomplete, uri: url));
}

Stream<List<int>> _body(HttpClientResponse response, Uri url,
        [Duration stalled = downloadStalled]) =>
    response.timeout(stalled, onTimeout: (sink) {
      sink.addError(HttpException(l10n.updateIncomplete, uri: url));
      sink.close();
    });

/// Stream a file to disk. Redirects are followed, which is how a release asset
/// reaches its CDN; the file is written as it arrives rather than held in
/// memory, because these are hundreds of megabytes.
///
/// One that is cut off carries on from there, at once or the next time, if the
/// server's tag for the file, kept beside it, is still the same. It gives up
/// after three tries in a row that bring nothing.
Future<void> downloadAsset(
  Uri url,
  File into, {
  required void Function(int received, int total) onProgress,
  required bool Function() cancelled,
  Duration pause = const Duration(seconds: 2),
  Duration stalled = downloadStalled,
}) async {
  var arrived = false;
  var fruitless = 0;
  for (var tries = 1;; tries++) {
    final had = await downloadedBytes(into);
    try {
      return await _download(url, into, stalled,
          onProgress: onProgress, cancelled: cancelled);
    } on IOException catch (e) {
      if (e is FileSystemException || cancelled()) rethrow;
      if (await downloadedBytes(into) > had) {
        arrived = true;
        fruitless = 0;
      } else {
        fruitless++;
      }
      if (!arrived || fruitless == 3 || tries == 50) rethrow;
    }
    await Future<void>.delayed(pause);
  }
}

Future<void> _download(
  Uri url,
  File into,
  Duration stalled, {
  required void Function(int received, int total) onProgress,
  required bool Function() cancelled,
}) async {
  final client = HttpClient()..connectionTimeout = downloadConnectTimeout;
  IOSink? sink;
  try {
    var received = await downloadedBytes(into);
    var response = await _ask(client, url,
        range: received > 0 ? 'bytes=$received-' : null, stalled: stalled);
    if (received > 0) {
      final range = response.headers.value(HttpHeaders.contentRangeHeader);
      final same = response.headers.value(HttpHeaders.etagHeader) ==
          _tagOf(into).readAsStringSync();
      if (same && response.statusCode == 416 && range == 'bytes */$received') {
        await response.listen(null).cancel();
        onProgress(received, received);
        return;
      }
      if (!same ||
          response.statusCode != 206 ||
          !(range ?? '').startsWith('bytes $received-')) {
        received = 0;
        if (response.statusCode != 200) {
          await response.listen(null).cancel();
          response = await _ask(client, url, stalled: stalled);
        }
      }
    }
    if (received == 0) {
      if (response.statusCode != 200) {
        await response.listen(null).cancel();
        throw HttpException(
            l10n.updateDownloadAnswered('${response.statusCode}'),
            uri: url);
      }
      discardDownload(into);
      into.writeAsBytesSync(const []);
      final tag = response.headers.value(HttpHeaders.etagHeader);
      if (tag != null && !tag.startsWith('W/')) {
        _tagOf(into).writeAsStringSync(tag);
      }
    }
    final length = response.contentLength;
    final total = length < 0 ? length : received + length;
    sink = into.openWrite(mode: FileMode.append);
    await for (final chunk in _body(response, url, stalled)) {
      if (cancelled()) break;
      sink.add(chunk);
      received += chunk.length;
      onProgress(received, total);
    }
  } finally {
    await sink?.flush();
    await sink?.close();
    client.close(force: true);
  }
}

/// Fetch [length] bytes of [url] from [start] onto the end of [into], for a
/// patched update (`blockmap.dart`). The Range header survives the redirect to
/// the CDN. A server that answers with the whole file instead is an error, and
/// so is a short answer.
///
/// The pieces share a [client]. Its connections to the site and to the CDN may
/// each have been closed since, hence three tries, each from where one stopped.
Future<void> downloadRange(
  HttpClient client,
  Uri url,
  int start,
  int length,
  IOSink into, {
  required void Function(int bytes) onBytes,
  required bool Function() cancelled,
}) async {
  var received = 0;
  for (var tries = 1; received < length; tries++) {
    try {
      final response = await _ask(client, url,
          range: 'bytes=${start + received}-${start + length - 1}');
      if (response.statusCode != 206) {
        await response.listen(null).cancel();
        throw HttpException(
            l10n.updateDownloadAnswered('${response.statusCode}'),
            uri: url);
      }
      await for (final chunk in _body(response, url)) {
        if (cancelled()) return;
        if (received + chunk.length > length) {
          throw HttpException(l10n.updateIncomplete, uri: url);
        }
        received += chunk.length;
        into.add(chunk);
        onBytes(chunk.length);
      }
      if (received < length) {
        throw HttpException(l10n.updateIncomplete, uri: url);
      }
    } on IOException {
      if (tries == 3 || cancelled()) rethrow;
    }
  }
}

/// Check [file] against what it was published as: [size] bytes, and [sha256] as
/// a hex digest with or without a `sha256:` in front of it.
///
/// Returns null when the file is sound, or [verifyIncomplete] or
/// [verifyChecksum] for the caller to turn into its own sentence. This is the
/// gate that stands in front of every downloaded file: an installer is the most
/// dangerous file Lumit ever touches, and a model is the largest, so neither is
/// used until its length and, where one was published, its digest are exactly
/// what was promised. A size of zero or a null digest means nothing was
/// published to check against, and that half of the check is skipped.
///
/// The length is read synchronously on purpose: it keeps the whole sequence
/// free of real asynchronous IO except where a digest genuinely needs
/// streaming, which is what lets a widget test drive it from end to end
/// (`flutter_test` does not run real IO outside `runAsync`).
Future<String?> verifySha256(
  File file, {
  required String? sha256,
  required int size,
}) async {
  final length = file.lengthSync();
  if (size > 0 && length != size) return verifyIncomplete;
  if (sha256 == null) return null;
  final wanted =
      sha256.startsWith('sha256:') ? sha256.substring('sha256:'.length) : sha256;
  final digest = await crypto.sha256.bind(file.openRead()).first;
  if (digest.toString().toLowerCase() != wanted.toLowerCase()) {
    return verifyChecksum;
  }
  return null;
}
