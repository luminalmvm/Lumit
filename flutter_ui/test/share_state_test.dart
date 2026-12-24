import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/share.dart';
import 'package:lumit_flutter/state/share.dart';

class _Project implements ProjectReference {
  int told = 0;

  @override
  dynamic noSuchMethod(Invocation call) {
    if (call.memberName == #sharePresence) return told++;
    if (call.memberName == #shareConflicts) return <BridgeShareConflict>[];
    if (call.memberName == #sharePeople) return <BridgeSharePerson>[];
    if (call.memberName == #shareOnlineState) return null;
    if (call.memberName == #shareOnlineVersions) return null;
    return super.noSuchMethod(call);
  }
}

void main() {
  test('coming back to the host says again where this person is', () {
    final project = _Project();
    final share = ShareState()..begin(ShareRole.guest, project);
    expect(project.told, 1);
    share.setAway(true);
    expect(project.told, 1);
    share.setAway(false);
    expect(project.told, 2);
    share.setWritable(false);
    expect(project.told, 2);
  });
}
