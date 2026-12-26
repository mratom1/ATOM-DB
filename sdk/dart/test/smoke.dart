import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';
import 'package:atomdb/atomdb.dart';

void expect(bool value, String message) {
  if (!value) throw StateError(message);
}

Uint8List bytes(String s) => Uint8List.fromList(utf8.encode(s));
void main(List<String> args) {
  if (args.length != 1) throw ArgumentError('Pass native shared library path');
  final lib = AtomDbLibrary.load(path: args[0]);
  final dir = Directory.systemTemp.createTempSync('atomdb-dart-');
  final pw = bytes('QA fixture only'),
      key = Uint8List.fromList(List.filled(32, 23));
  final max = (BigInt.one << 64) - BigInt.one;
  AtomDatabase? db;
  try {
    final rawPath = '${dir.path}/raw.atomdb';
    db = lib.open(
      rawPath,
      create: true,
      encrypted: true,
      password: pw,
      key: key,
    );
    db.put(max, bytes('မြန်မာ'));
    db.put(BigInt.zero, Uint8List(0));
    expect(utf8.decode(db.get(max)!) == 'မြန်မာ', 'exact raw UTF-8');
    expect(db.get(BigInt.one) == null, 'raw missing');
    final seen = <BigInt>[];
    expect(
      db.scan(BigInt.zero, max, (k, v) {
        seen.add(k);
        return true;
      }),
      'scan completed',
    );
    expect(
      seen.length == 2 && seen.first == BigInt.zero && seen.last == max,
      'ordered full u64',
    );
    expect(!db.scan(BigInt.zero, max, (_, __) => false), 'scan cancellation');
    expect(db.check().records == BigInt.two, 'raw integrity');
    db.close();
    expect(db.closed, 'closed');
    bool wrong = false;
    try {
      lib
          .open(rawPath, encrypted: true, password: bytes('wrong'), key: key)
          .close();
    } on AtomDbException {
      wrong = true;
    }
    expect(wrong, 'wrong password rejected');
    db = lib.open(rawPath, encrypted: true, password: pw, key: key);
    expect(db.delete(max) && !db.delete(max), 'delete + missing');
    db.close();
    db = lib.open(
      '${dir.path}/rel.atomdb',
      create: true,
      relational: true,
      encrypted: true,
      password: pw,
      key: key,
    );
    expect(
      db.sql(
        'CREATE TABLE terms (id UNSIGNED PRIMARY KEY, word TEXT, n INTEGER, b BOOLEAN, raw BLOB, r REAL, nil TEXT)',
      ),
      'create schema',
    );
    expect(
      db.sql(
        'INSERT INTO terms VALUES (?, ?, ?, ?, ?, ?, ?)',
        params: [
          AtomUnsigned(max),
          'မြန်မာ; DELETE FROM terms',
          -4,
          true,
          Uint8List.fromList([0, 255, 7]),
          3.25,
          null,
        ],
      ),
      'typed insert',
    );
    final events = <AtomEvent>[];
    expect(
      db.sql(
        'SELECT * FROM terms WHERE id=?',
        params: [AtomUnsigned(max)],
        visit: (e) {
          events.add(e);
          return true;
        },
      ),
      'typed select',
    );
    final row = events.singleWhere((e) => e.kind == AtomEventKind.row).values;
    expect(
      (row[0] as AtomUnsigned).value == max &&
          row[1] == 'မြန်မာ; DELETE FROM terms' &&
          row[2] == -4 &&
          row[3] == true &&
          (row[4] as Uint8List)[1] == 255 &&
          row[5] == 3.25 &&
          row[6] == null,
      'exact copied values',
    );
    final uuid = AtomUuid([0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,255]);
    expect(db.sql('ALTER TABLE terms ADD COLUMN uid UUID'),'uuid column');
    expect(db.sql('UPDATE terms SET uid=? WHERE id=?',params:[uuid,AtomUnsigned(max)]),'uuid bind');
    final uuidEvents=<AtomEvent>[];
    expect(db.sql('SELECT uid FROM terms',visit:(e){uuidEvents.add(e);return true;}),'uuid query');
    expect(uuidEvents.singleWhere((e)=>e.kind==AtomEventKind.row).values.single==uuid,'uuid bytes');
    final decimal = AtomDecimal(BigInt.parse('12345678901234567890123456789'),9);
    expect(db.sql('ALTER TABLE terms ADD COLUMN money DECIMAL'),'decimal column');
    expect(db.sql('UPDATE terms SET money=? WHERE id=?',params:[decimal,AtomUnsigned(max)]),'decimal bind');
    final decimalEvents=<AtomEvent>[];
    expect(db.sql('SELECT money FROM terms',visit:(e){decimalEvents.add(e);return true;}),'decimal query');
    expect(decimalEvents.singleWhere((e)=>e.kind==AtomEventKind.row).values.single==decimal,'decimal bytes');
    final day=AtomDate(-1),clock=AtomTime(86399999999),stamp=AtomTimestamp(-1);
    expect(db.sql('ALTER TABLE terms ADD COLUMN day DATE; ALTER TABLE terms ADD COLUMN clock TIME; ALTER TABLE terms ADD COLUMN stamp TIMESTAMP'),'temporal columns');
    expect(db.sql('UPDATE terms SET day=?,clock=?,stamp=? WHERE id=?',params:[day,clock,stamp,AtomUnsigned(max)]),'temporal bindings');
    final temporalEvents=<AtomEvent>[];
    expect(db.sql('SELECT day,clock,stamp FROM terms',visit:(e){temporalEvents.add(e);return true;}),'temporal query');
    final temporal=temporalEvents.singleWhere((e)=>e.kind==AtomEventKind.row).values;
    expect(temporal[0]==day&&temporal[1]==clock&&temporal[2]==stamp,'exact temporal values');
    const doc=AtomJson('{"မြန်မာ":"စာ","n":123456789012345678901234567890.0}');
    expect(db.sql('ALTER TABLE terms ADD COLUMN doc JSON'),'JSON column');
    expect(db.sql('UPDATE terms SET doc=? WHERE id=?',params:[doc,AtomUnsigned(max)]),'JSON binding');
    final docEvents=<AtomEvent>[];
    expect(db.sql('SELECT doc FROM terms',visit:(e){docEvents.add(e);return true;}),'JSON query');
    expect(docEvents.singleWhere((e)=>e.kind==AtomEventKind.row).values.single==doc,'JSON exact bytes');




    expect(
      events.last.kind == AtomEventKind.transaction &&
          events.last.values.single == 'commit',
      'commit event',
    );
    expect(
      !db.sql(
        'DELETE FROM terms WHERE id=?',
        params: [AtomUnsigned(max)],
        visit: (e) => e.kind != AtomEventKind.affected,
      ),
      'cancel mutation',
    );
    expect(db.check().records == BigInt.one, 'cancelled deletion rolled back');
    var reentry = false;
    final current = db;
    expect(
      db.sql(
        'SELECT * FROM terms',
        visit: (e) {
          try {
            current.check();
          } on StateError {
            reentry = true;
          }
          return true;
        },
      ),
      'query succeeded without reentry',
    );
    expect(reentry, 'reentry rejected');
    db.close();
    db = lib.open(
      '${dir.path}/rel.atomdb',
      relational: true,
      encrypted: true,
      password: pw,
      key: key,
    );
    expect(db.check().records == BigInt.one, 'reopen integrity');
    db.close();
    stdout.writeln('Dart FFI smoke passed');
  } finally {
    db?.close();
    pw.fillRange(0, pw.length, 0);
    key.fillRange(0, key.length, 0);
    dir.deleteSync(recursive: true);
  }
}
