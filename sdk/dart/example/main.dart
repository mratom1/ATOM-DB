import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';
import 'package:atomdb/atomdb.dart';

void main(List<String> args) {
  if (args.length != 2 || Platform.environment['ATOMDB_DEMO_PASSWORD'] == null) {
    throw ArgumentError('Usage: dart run example/main.dart LIBRARY NEW.atomdb (set ATOMDB_DEMO_PASSWORD)');
  }
  final pw = Uint8List.fromList(utf8.encode(Platform.environment['ATOMDB_DEMO_PASSWORD']!));
  final lib = AtomDbLibrary.load(path: args[0]);
  final db = lib.open(args[1], create: true, relational: true, encrypted: true, password: pw);
  try {
    db.sql('CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)');
    db.sql('INSERT INTO notes VALUES (?,?)', params: [AtomUnsigned(BigInt.one), 'မြန်မာ']);
    db.sql('SELECT note FROM notes', visit: (event) {
      if (event.kind == AtomEventKind.row) print(event.values);
      return true;
    });
  } finally {
    db.close();
    pw.fillRange(0,pw.length,0);
  }
}
