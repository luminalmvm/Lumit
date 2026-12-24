import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/portfolio.dart';

class _Unreachable extends AccountState {
  final sent = <String>[];

  _Unreachable() {
    account = const CloudAccount(id: 'a', email: 'a@lumit.test', name: 'A');
  }

  @override
  Future<Map<String, dynamic>> call(String method, String path,
      {Object? body,
      List<int>? bytes,
      String? contentType,
      Map<String, String>? headers}) async {
    sent.add('$method $path');
    throw const CloudError('offline');
  }
}

class _Slow extends AccountState {
  final answer = Completer<void>();
  final sent = <String>[];

  void become(String id) =>
      account = CloudAccount(id: id, email: '$id@lumit.test', name: id);

  _Slow() {
    become('a');
  }

  @override
  Future<Map<String, dynamic>> call(String method, String path,
      {Object? body,
      List<int>? bytes,
      String? contentType,
      Map<String, String>? headers}) async {
    final who = account!.id;
    sent.add('$who $method');
    if (method != 'GET') await answer.future;
    return {
      'page': {'rev': who == 'a' ? 9 : 1, 'name': who},
    };
  }
}

void main() {
  test('edits still on their way stay with the account that made them',
      () async {
    final account = _Slow();
    final portfolio = PortfolioState(account);
    await portfolio.refresh();
    final first = portfolio.setSubdomain('one');
    final second = portfolio.setSubdomain('two');
    await Future<void>.delayed(Duration.zero);
    account.become('b');
    account.answer.complete();
    await first;
    await second;
    await Future<void>.delayed(Duration.zero);
    expect(account.sent.where((s) => s.startsWith('b') && s != 'b GET'),
        isEmpty);
    expect(portfolio.page?.name, 'b');
  });

  test('a page that could not be read is never sent whole', () async {
    final account = _Unreachable();
    final portfolio = PortfolioState(account);
    await portfolio.refresh();
    await portfolio.add('r_1');
    await portfolio.addHeading('Work');
    await portfolio.move(0, 1);
    expect(account.sent.where((s) => s.startsWith('PUT')), isEmpty);
    expect(portfolio.failure, isNotNull);
    expect(portfolio.items, isEmpty);
  });
}
