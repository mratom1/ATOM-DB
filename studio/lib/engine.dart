import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';
import 'package:atomdb/atomdb.dart';

/// Worker owns the native library/handle, never share FFI pointers with UI.
class EngineClient {
  EngineClient._(this._worker, this._requests);
  final Isolate _worker;
  final SendPort _requests;
  static Future<EngineClient> start() async {
    final ready = ReceivePort();
    final worker = await Isolate.spawn(_workerMain, ready.sendPort);
    final requests = await ready.first as SendPort;
    ready.close();
    return EngineClient._(worker, requests);
  }

  Future<Map<String, Object?>> call(
    String op, [
    Map<String, Object?> args = const {},
  ]) async {
    final response = ReceivePort();
    _requests.send([op, args, response.sendPort]);
    try {
      final value = Map<String, Object?>.from(await response.first as Map);
      if (value['error'] != null) throw StateError(value['error'] as String);
      return value;
    } finally {
      response.close();
    }
  }

  Future<void> dispose() async {
    try {
      await call('close');
    } finally {
      _worker.kill(priority: Isolate.immediate);
    }
  }
}

Map<String, Object?> cell(Object? v) {
  if (v == null) return {'type': 'NULL', 'value': ''};
  if (v is AtomUnsigned)
    return {'type': 'UNSIGNED', 'value': v.value.toString()};
  if (v is int) return {'type': 'INTEGER', 'value': v.toString()};
  if (v is double) return {'type': 'REAL', 'value': v.toString()};
  if (v is bool) return {'type': 'BOOLEAN', 'value': v.toString()};
  if (v is String) return {'type': 'TEXT', 'value': v};
  if (v is Uint8List)
    return {
      'type': 'BLOB',
      'value': v.map((n) => n.toRadixString(16).padLeft(2, '0')).join(),
    };
  if (v is AtomUuid) return {'type': 'UUID', 'value': v.toString()};
  if (v is AtomDecimal) return {'type': 'DECIMAL', 'value': v.toString()};
  if (v is AtomDate)
    return {
      'type': 'DATE',
      'value': v.toUtcDate().toIso8601String().split('T').first,
    };
  if (v is AtomTime) {
    final n = v.micros;
    String pad(int x) => x.toString().padLeft(2, '0');
    final fractional = (n % 1000000)
        .toString()
        .padLeft(6, '0')
        .replaceFirst(RegExp(r'0+$'), '');
    return {
      'type': 'TIME',
      'value':
          '${pad(n ~/ 3600000000)}:${pad((n ~/ 60000000) % 60)}:${pad((n ~/ 1000000) % 60)}${fractional.isEmpty ? '' : '.$fractional'}',
    };
  }
  if (v is AtomTimestamp)
    return {'type': 'TIMESTAMP', 'value': v.toUtcDateTime().toIso8601String()};
  if (v is AtomJson) return {'type': 'JSON', 'value': v.raw};
  throw StateError('Unknown native value type');
}

Uint8List _hex(String s) {
  if (s.length.isOdd || !RegExp(r'^[0-9A-Fa-f]*$').hasMatch(s))
    throw const FormatException('Expected even-length hexadecimal bytes');
  return Uint8List.fromList(
    List.generate(
      s.length ~/ 2,
      (i) => int.parse(s.substring(i * 2, i * 2 + 2), radix: 16),
    ),
  );
}

DateTime _date(String s) {
  if (!RegExp(r'^\d{4}-\d{2}-\d{2}$').hasMatch(s))
    throw const FormatException('Expected YYYY-MM-DD');
  final d = DateTime.parse('${s}T00:00:00Z');
  if (d.year < 1 || d.year > 9999 || d.toIso8601String().split('T').first != s)
    throw const FormatException('Invalid calendar date');
  return d;
}

int _time(String s) {
  final m = RegExp(r'^(\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,6}))?$').firstMatch(s);
  if (m == null) throw const FormatException('Expected HH:MM:SS[.ffffff]');
  final h = int.parse(m[1]!), min = int.parse(m[2]!), sec = int.parse(m[3]!);
  if (h > 23 || min > 59 || sec > 59)
    throw const FormatException('Invalid time');
  return (h * 3600 + min * 60 + sec) * 1000000 +
      int.parse((m[4] ?? '').padRight(6, '0'));
}

Object? parameter(Map<String, Object?> encoded) {
  final type = encoded['type'] as String, s = encoded['value'] as String;
  switch (type) {
    case 'NULL':
      return null;
    case 'UNSIGNED':
      return AtomUnsigned(BigInt.parse(s));
    case 'INTEGER':
      return int.parse(s);
    case 'REAL':
      final v = double.parse(s);
      if (!v.isFinite) throw const FormatException('Finite number required');
      return v;
    case 'BOOLEAN':
      if (s == 'true' || s == '1') return true;
      if (s == 'false' || s == '0') return false;
      throw const FormatException('Expected true or false');
    case 'TEXT':
      return s;
    case 'BLOB':
      return _hex(s);
    case 'UUID':
      return AtomUuid(_hex(s.replaceAll('-', '')));
    case 'DECIMAL':
      final m = RegExp(r'^([+-]?)(\d+)(?:\.(\d+))?$').firstMatch(s);
      if (m == null) throw const FormatException('Invalid decimal');
      return AtomDecimal(
        BigInt.parse('${m[1]}${m[2]}${m[3] ?? ''}'),
        m[3]?.length ?? 0,
      );
    case 'DATE':
      return AtomDate(_date(s).difference(DateTime.utc(1970)).inDays);
    case 'TIME':
      return AtomTime(_time(s));
    case 'TIMESTAMP':
      final m = RegExp(
        r'^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2}:\d{2}(?:\.\d{1,6})?)(Z|[+-]\d{2}:\d{2})$',
      ).firstMatch(s);
      if (m == null)
        throw const FormatException('Expected ISO timestamp with Z or ±HH:MM');
      _date(m[1]!);
      _time(m[2]!);
      final z = m[3]!;
      if (z != 'Z') {
        final hour = int.parse(z.substring(1, 3)),
            mins = int.parse(z.substring(4));
        if (hour > 14 ||
            mins > 59 ||
            (hour == 14 && mins != 0) ||
            z == '-00:00')
          throw const FormatException('Invalid UTC offset');
      }
      return AtomTimestamp.fromDateTime(DateTime.parse(s));
    case 'JSON':
      return AtomJson(s);
    default:
      throw ArgumentError('Unsupported column type: $type');
  }
}

void _workerMain(SendPort start) {
  final receive = ReceivePort();
  start.send(receive.sendPort);
  AtomDbLibrary? library;
  AtomDatabase? db;
  String? currentPath;
  bool currentEncrypted = false;
  receive.listen((message) {
    final [op, args, reply] = message as List;
    final a = Map<String, Object?>.from(args as Map);
    final port = reply as SendPort;
    try {
      if (op == 'open' || op == 'reauth') {
        // Do not close the current database unless a new open succeeds.
        library ??= AtomDbLibrary.load(path: a['library'] as String?);
        if (op == 'reauth') {
          if (currentPath == null || !currentEncrypted)
            throw StateError('Encrypted owner database required');
          db?.close();
          db = null;
        }
        final password = Uint8List.fromList(
          utf8.encode(a['password'] as String? ?? ''),
        );
        Uint8List? key;
        try {
          if (a['keyPath'] case final String path when path.isNotEmpty) {
            final f = File(path);
            if (f.lengthSync() != 32)
              throw const FormatException(
                'Key file must contain exactly 32 bytes',
              );
            key = f.readAsBytesSync();
          }
          final path = op == 'reauth' ? currentPath! : a['path'] as String;
          final enc = op == 'reauth' ? true : a['encrypted'] == true;
          final next = library!.open(
            path,
            relational: true,
            create: op == 'open' && a['create'] == true,
            encrypted: enc,
            password: password.isEmpty ? null : password,
            key: key,
          );
          db?.close();
          db = next;
          currentPath = path;
          currentEncrypted = enc;
          port.send({'ok': true});
        } finally {
          password.fillRange(0, password.length, 0);
          if (key != null) key.fillRange(0, key.length, 0);
        }
      } else if (op == 'close' || op == 'lock') {
        db?.close();
        db = null;
        if (op == 'close') {
          currentPath = null;
          currentEncrypted = false;
        }
        port.send({'ok': true});
      } else if (op == 'sql') {
        final engine = db ?? (throw StateError('Open a database first'));
        final limit = (a['rowBudget'] as int?) ?? 501;
        final cols = <String>[], result = <List<Map<String, Object?>>>[];
        var bytes = 0;
        var affected = '0';
        var transaction = '';
        var limited = false;
        final params =
            (a['params'] as List? ?? const [])
                .map((v) => parameter(Map<String, Object?>.from(v as Map)))
                .toList();
        final ok = engine.sql(
          a['sql'] as String,
          params: params,
          readOnly: !currentEncrypted || a['readOnly'] == true,
          visit: (event) {
            if (event.kind == AtomEventKind.columns) {
              cols.clear();
              result.clear();
              bytes = 0;
              cols.addAll(event.values.map((v) => v as String));
            }
            if (event.kind == AtomEventKind.row) {
              if (result.length >= limit) {
                limited = true;
                return false;
              }
              final r = event.values.map(cell).toList();
              for (final c in r) {
                bytes += ((c['value'] as String).length * 3) + 64;
              }
              if (bytes > 8 * 1024 * 1024) {
                limited = true;
                return false;
              }
              result.add(r);
            }
            if (event.kind == AtomEventKind.affected)
              affected = event.affected.toString();
            if (event.kind == AtomEventKind.transaction)
              transaction = event.values.single.toString();
            return true;
          },
        );
        if (!ok || limited)
          throw StateError(
            'Result exceeds Studio display budget. Use a smaller LIMIT or select fewer columns. No incomplete result is shown.',
          );
        port.send({
          'columns': cols,
          'rows': result,
          'affected': affected,
          'transaction': transaction,
        });
      } else if (op == 'backup' || op == 'restore') {
        library ??= AtomDbLibrary.load();
        Uint8List? readKey(String name) {
          final path = a[name] as String? ?? '';
          if (path.isEmpty) return null;
          final file = File(path);
          if (file.lengthSync() != 32)
            throw const FormatException('Key file must be exactly 32 bytes');
          return file.readAsBytesSync();
        }

        final archivePw = Uint8List.fromList(
          utf8.encode(a['archivePassword'] as String? ?? ''),
        );
        final dbPw = Uint8List.fromList(
          utf8.encode(a['databasePassword'] as String? ?? ''),
        );
        Uint8List? ak, dk;
        try {
          ak = readKey('archiveKey');
          dk = readKey('databaseKey');
          if (archivePw.isEmpty)
            throw const FormatException('Archive password required');
          if (op == 'backup') {
            (db ?? (throw StateError('Open database first'))).backup(
              a['destination'] as String,
              password: archivePw,
              key: ak,
            );
          } else {
            if (dbPw.isEmpty)
              throw const FormatException('New database password required');
            library!.restoreEncrypted(
              a['archive'] as String,
              a['destination'] as String,
              archivePassword: archivePw,
              databasePassword: dbPw,
              archiveKey: ak,
              databaseKey: dk,
            );
          }
          port.send({'ok': true});
        } finally {
          archivePw.fillRange(0, archivePw.length, 0);
          dbPw.fillRange(0, dbPw.length, 0);
          if (ak != null) ak.fillRange(0, ak.length, 0);
          if (dk != null) dk.fillRange(0, dk.length, 0);
        }
      } else if (op == 'check') {
        final result =
            (db ?? (throw StateError('Open a database first'))).check();
        port.send({
          'tables': result.tables.toString(),
          'records': result.records.toString(),
        });
      } else {
        throw StateError('Unknown engine operation');
      }
    } catch (e) {
      port.send({'error': e.toString()});
    }
  });
}
