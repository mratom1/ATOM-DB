import 'package:flutter/material.dart';
import 'dart:io';
import 'package:atomdb/atomdb.dart';
import 'dart:typed_data';
import 'package:flutter_test/flutter_test.dart';
import 'package:atom_db_studio/engine.dart';
import 'package:atom_db_studio/main.dart';

void main() {
  testWidgets('Studio home shows real open/create workflow', (tester) async {
    await tester.pumpWidget(const AtomStudio());
    expect(find.text('ATOM DB Studio'), findsOneWidget);
    expect(find.text('Create database'), findsOneWidget);
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    await tester.pump();
    expect(tester.takeException(), isNull);
    tester.view.resetPhysicalSize();
    tester.view.resetDevicePixelRatio();
  });
  final native = Platform.environment['ATOMDB_NATIVE_LIBRARY'];
  test(
    'native Studio worker CRUD, ownership reauthentication, read-only and backup restore',
    () async {
      final d = Directory.systemTemp.createTempSync('atom_studio_qa_');
      final client = await EngineClient.start();
      try {
        final source = '${d.path}/owner.atomdb';
        final keyFile = File('${d.path}/owner.key')
          ..writeAsBytesSync(Uint8List.fromList(List.generate(32, (i) => i)));
        await client.call('open', {
          'path': source,
          'create': true,
          'encrypted': true,
          'password': 'fixture',
          'keyPath': keyFile.path,
          'library': native,
        });
        await client.call('sql', {
          'sql':
              'CREATE TABLE notes(id UNSIGNED PRIMARY KEY AUTOINCREMENT,body TEXT NOT NULL);',
        });
        await client.call('sql', {
          'sql': 'INSERT INTO notes(body) VALUES(?)',
          'params': [
            {'type': 'TEXT', 'value': 'မြန်မာ'},
          ],
        });
        final rows = await client.call('sql', {
          'sql': 'SELECT id,body FROM notes ORDER BY id',
          'readOnly': true,
        });
        expect(((rows['rows'] as List).single as List)[1]['value'], 'မြန်မာ');
        final listing = await client.call('sql', {
          'sql': 'SHOW TABLES',
          'readOnly': true,
        });
        expect(((listing['rows'] as List).single as List)[1]['value'], 'notes');
        await expectLater(
          client.call('reauth', {'password': 'wrong', 'keyPath': keyFile.path}),
          throwsStateError,
        );
        await expectLater(
          client.call('sql', {'sql': 'SELECT id FROM notes'}),
          throwsStateError,
        );
        await client.call('reauth', {
          'password': 'fixture',
          'keyPath': keyFile.path,
        });
        await client.call('sql', {
          'sql': 'UPDATE notes SET body=? WHERE id=?',
          'params': [
            {'type': 'TEXT', 'value': 'updated'},
            {'type': 'UNSIGNED', 'value': '1'},
          ],
        });
        await client.call('backup', {
          'destination': '${d.path}/archive.atomenc',
          'archivePassword': 'archive',
        });
        await client.call('restore', {
          'archive': '${d.path}/archive.atomenc',
          'destination': '${d.path}/restored.atomdb',
          'archivePassword': 'archive',
          'databasePassword': 'restored',
        });
        await client.call('open', {
          'path': '${d.path}/restored.atomdb',
          'create': false,
          'encrypted': true,
          'password': 'restored',
        });
        expect((await client.call('check'))['records'], '1');
        final result = await client.call('sql', {
          'sql': 'SELECT body FROM notes',
          'readOnly': true,
        });
        expect(
          ((result['rows'] as List).single as List)[0]['value'],
          'updated',
        );
        await expectLater(
          client.call('sql', {
            'sql': "SELECT id FROM notes; DELETE FROM notes WHERE id=1",
            'readOnly': true,
          }),
          throwsStateError,
        );
        expect((await client.call('check'))['records'], '1');
      } finally {
        await client.dispose();
        d.deleteSync(recursive: true);
      }
    },
    skip:
        native == null
            ? 'Set ATOMDB_NATIVE_LIBRARY to the built matching native library'
            : false,
  );
  test(
    'plaintext is truly read-only in the Studio worker',
    () async {
      final d = Directory.systemTemp.createTempSync('atom_plain_qa_');
      final p = '${d.path}/plain.atomdb';
      final lib = AtomDbLibrary.load(path: native);
      final db = lib.open(p, create: true, relational: true);
      try {
        db.sql(
          "CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'original')",
        );
      } finally {
        db.close();
      }
      final client = await EngineClient.start();
      try {
        await client.call('open', {
          'path': p,
          'create': false,
          'encrypted': false,
          'library': native,
        });
        final rows = await client.call('sql', {'sql': 'SELECT v FROM t'});
        expect(((rows['rows'] as List).single as List)[0]['value'], 'original');
        await expectLater(
          client.call('sql', {'sql': "UPDATE t SET v='tamper' WHERE id=1"}),
          throwsStateError,
        );
        await expectLater(
          client.call('sql', {'sql': "SELECT id FROM t; DROP TABLE t"}),
          throwsStateError,
        );
        final after = await client.call('sql', {'sql': 'SELECT v FROM t'});
        expect(
          ((after['rows'] as List).single as List)[0]['value'],
          'original',
        );
      } finally {
        await client.dispose();
        d.deleteSync(recursive: true);
      }
    },
    skip: native == null ? 'Set native library path' : false,
  );
}
