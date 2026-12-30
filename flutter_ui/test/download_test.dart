import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/download.dart';

void main() {
  late Directory scratch;
  late HttpServer server;
  late File into;
  var body = <int>[];
  var tag = '"one"';
  var ranges = true;
  int? hangUpAfter;
  var cuts = 1;
  var down = false;
  var silent = false;
  void Function()? afterCut;
  final asked = <String?>[];
  final ports = <int>{};

  setUp(() async {
    scratch = Directory.systemTemp.createTempSync('lumit-download');
    into = File('${scratch.path}/file');
    body = List.generate(200000, (i) => i * 7 % 251);
    tag = '"one"';
    ranges = true;
    hangUpAfter = null;
    cuts = 1;
    down = false;
    silent = false;
    afterCut = null;
    asked.clear();
    ports.clear();
    server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    server.listen((request) async {
      final response = request.response;
      final range = request.headers.value('range');
      asked.add(range);
      ports.add(request.connectionInfo!.remotePort);
      if (silent) return;
      if (down) {
        response.statusCode = 503;
        await response.close();
        return;
      }
      response.headers.set('etag', tag);
      var from = 0, to = body.length;
      if (range != null && ranges) {
        final ends = range.substring('bytes='.length).split('-');
        from = int.parse(ends[0]);
        if (ends[1].isNotEmpty) to = int.parse(ends[1]) + 1;
        if (from >= body.length) {
          response
            ..statusCode = 416
            ..headers.set('content-range', 'bytes */${body.length}');
          await response.close();
          return;
        }
        response
          ..statusCode = 206
          ..headers.set('content-range', 'bytes $from-${to - 1}/${body.length}');
      }
      response.contentLength = to - from;
      final stop = hangUpAfter;
      if (stop == null || cuts == 0) {
        response.add(body.sublist(from, to));
        await response.close();
        return;
      }
      cuts--;
      final socket = await response.detachSocket();
      socket.add(body.sublist(from, from + stop));
      await socket.close();
      afterCut?.call();
    });
  });
  tearDown(() async {
    await server.close(force: true);
    scratch.deleteSync(recursive: true);
  });

  Uri url() => Uri.parse('http://localhost:${server.port}/file');

  Future<List<(int, int)>> fetch() async {
    final said = <(int, int)>[];
    await downloadAsset(url(), into,
        onProgress: (received, total) => said.add((received, total)),
        cancelled: () => false,
        pause: const Duration(milliseconds: 20),
        stalled: const Duration(milliseconds: 500));
    return said;
  }

  Future<int> cutOff() async {
    hangUpAfter = 80000;
    await expectLater(
        downloadAsset(url(), into,
            onProgress: (_, __) => down = true,
            cancelled: () => false,
            pause: Duration.zero),
        throwsA(isA<IOException>()));
    expect(asked, hasLength(greaterThan(3)));
    expect(downloadStarted(into), isTrue);
    down = false;
    asked.clear();
    return into.lengthSync();
  }

  test('one that is cut off again and again still arrives', () async {
    hangUpAfter = 30000;
    cuts = 5;
    final said = await fetch();
    expect(asked, hasLength(6));
    expect(asked.skip(1), everyElement(startsWith('bytes=')));
    expect(said.last, (body.length, body.length));
    expect(into.readAsBytesSync(), body);
  });

  test('one cut off for good stops after three tries', () async {
    hangUpAfter = 30000;
    afterCut = () => down = true;
    await expectLater(fetch(), throwsA(isA<HttpException>()));
    expect(asked.length, inInclusiveRange(4, 7));
  });

  test('so does one whose server stops answering', () async {
    hangUpAfter = 30000;
    afterCut = () => silent = true;
    await expectLater(fetch(), throwsA(isA<HttpException>()));
    expect(asked, hasLength(4));
  });

  test('a file replaced between two tries is not joined to the old part',
      () async {
    hangUpAfter = 80000;
    afterCut = () {
      tag = '"two"';
      body = List.generate(150000, (i) => i * 3 % 251);
    };
    await fetch();
    expect(asked, hasLength(3));
    expect(asked.last, isNull);
    expect(into.readAsBytesSync(), body);
  });

  test('a server that sends the whole file again is not joined on either',
      () async {
    hangUpAfter = 80000;
    afterCut = () => ranges = false;
    await fetch();
    expect(asked, hasLength(2));
    expect(into.readAsBytesSync(), body);
  });

  test('one that never starts fails at once', () async {
    down = true;
    await expectLater(fetch(), throwsA(isA<HttpException>()));
    expect(asked, hasLength(1));
  });

  test('one that is cut off carries on from there', () async {
    final had = await cutOff();
    expect(had, inInclusiveRange(1, 80000));

    final said = await fetch();
    expect(asked, ['bytes=$had-']);
    expect(said.first.$1, greaterThan(had));
    expect(said.last, (body.length, body.length));
    expect(into.readAsBytesSync(), body);

    asked.clear();
    await fetch();
    expect(asked, ['bytes=${body.length}-'],
        reason: 'one that is all here is not fetched again');
    expect(into.readAsBytesSync(), body);
  });

  test('a file that has changed is fetched whole', () async {
    final had = await cutOff();
    tag = '"two"';
    body = List.generate(150000, (i) => i * 3 % 251);
    await fetch();
    expect(asked, ['bytes=$had-', null]);
    expect(into.readAsBytesSync(), body);
  });

  test('so is one from a server that does not do ranges', () async {
    await cutOff();
    ranges = false;
    await fetch();
    expect(asked, hasLength(1));
    expect(into.readAsBytesSync(), body);
  });

  test('the pieces of a patch share a connection, and one cut off goes on',
      () async {
    final client = HttpClient();
    final sink = into.openWrite();
    var counted = 0;
    Future<void> piece(int from, int length) => downloadRange(
        client, url(), from, length, sink,
        onBytes: (bytes) => counted += bytes, cancelled: () => false);
    for (var at = 0; at < 100000; at += 10000) {
      await piece(at, 10000);
    }
    expect(ports.length, lessThan(5));
    hangUpAfter = 30000;
    await piece(100000, 100000);
    client.close(force: true);
    await sink.close();
    expect(counted, body.length);
    expect(into.readAsBytesSync(), body);
  });
}
