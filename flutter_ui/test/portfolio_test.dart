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

void main() {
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
