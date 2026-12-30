library;

import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:typed_data';
import 'package:ffi/ffi.dart';

const int atomdbAbi = 1;
const int atomdbOk = 0, atomdbNotFound = 1, atomdbCancelled = 8;
const int _create = 1, _relational = 2, _encrypted = 4;
const int _null = 0,
    _integer = 1,
    _unsigned = 2,
    _real = 3,
    _boolean = 4,
    _text = 5,
    _blob = 6,
    _uuid = 7,
    _decimal = 8,
    _date = 9,
    _time = 10,
    _timestamp = 11,
    _json = 12;

/// Exact JSON text; core engine performs strict validation on binding.
final class AtomJson {
  final String raw;
  const AtomJson(this.raw);
  @override bool operator ==(Object other)=>other is AtomJson&&raw==other.raw;
  @override int get hashCode=>raw.hashCode;
}

final class AtomUuid {
  final Uint8List _value;
  AtomUuid(List<int> bytes) : _value = _validated(bytes);
  static Uint8List _validated(List<int> bytes) {
    if (bytes.length != 16 || bytes.any((v) => v < 0 || v > 255)) {
      throw ArgumentError('UUID requires exactly 16 bytes');
    }
    return Uint8List.fromList(bytes);
  }
  Uint8List get bytes => Uint8List.fromList(_value);
  @override
  bool operator ==(Object other) {
    if (other is! AtomUuid) return false;
    for (var i=0;i<16;i++) { if (_value[i]!=other._value[i]) return false; }
    return true;
  }
  @override
  int get hashCode => Object.hashAll(_value);
  @override
  String toString() {
    final s = StringBuffer();
    for (var i=0;i<16;i++) { if (i==4||i==6||i==8||i==10) s.write('-'); s.write(_value[i].toRadixString(16).padLeft(2,'0')); }
    return s.toString();
  }
}

/// Exact signed coefficient and normalized decimal scale, never a double.
final class AtomDecimal {
  final Uint8List _wire;
  AtomDecimal._(this._wire);
  factory AtomDecimal(BigInt coefficient,int scale) {
    if (scale<0||scale>38) throw ArgumentError('DECIMAL scale 0..38');
    final ten=BigInt.from(10);
    while(scale>0 && coefficient.remainder(ten)==BigInt.zero){coefficient=coefficient~/ten;scale--;}
    if(coefficient.abs()>=ten.pow(38))throw ArgumentError('DECIMAL precision exceeds 38');
    final wire=Uint8List(17);
    var bits=coefficient< BigInt.zero?coefficient+(BigInt.one<<128):coefficient;
    for(var i=0;i<16;i++){wire[i]=(bits&BigInt.from(255)).toInt();bits >>= 8;}
    wire[16]=scale;return AtomDecimal._(wire);
  }
  factory AtomDecimal.fromWire(List<int> wire) {
    if(wire.length!=17||wire.any((v)=>v<0||v>255))throw ArgumentError('DECIMAL requires 17 bytes');
    var n=BigInt.zero;
    for(var i=15;i>=0;i--){n=(n<<8)|BigInt.from(wire[i]);}
    if((wire[15]&128)!=0)n-=BigInt.one<<128;
    final value=AtomDecimal(n,wire[16]);
    for(var i=0;i<17;i++){if(value._wire[i]!=wire[i])throw ArgumentError('noncanonical DECIMAL');}
    return value;
  }
  Uint8List get bytes=>Uint8List.fromList(_wire);
  int get scale=>_wire[16];
  BigInt get coefficient {
    var n=BigInt.zero;for(var i=15;i>=0;i--){n=(n<<8)|BigInt.from(_wire[i]);}
    return (_wire[15]&128)!=0?n-(BigInt.one<<128):n;
  }
  @override
  String toString(){
    final n=coefficient;
    final sign=n<BigInt.zero?'-':'';
    final digits=n.abs().toString().padLeft(scale+1,'0');
    if(scale==0)return '$sign$digits';
    final at=digits.length-scale;
    return '$sign${digits.substring(0,at)}.${digits.substring(at)}';
  }
  @override
  bool operator ==(Object other)=>other is AtomDecimal && coefficient==other.coefficient && scale==other.scale;
  @override
  int get hashCode=>Object.hash(coefficient,scale);
}

/// Proleptic Gregorian date in days from 1970-01-01 (not local timezone).
final class AtomDate {
  final int days;
  AtomDate(this.days){if(days< -719162||days>2932896)throw RangeError('DATE outside 0001..9999');}
  DateTime toUtcDate()=>DateTime.utc(1970).add(Duration(days:days));
  @override bool operator ==(Object other)=>other is AtomDate&&days==other.days;
  @override int get hashCode=>days.hashCode;
}
/// Time of day in microseconds, no date, timezone, or leap second.
final class AtomTime {
  final int micros;
  AtomTime(this.micros){if(micros<0||micros>=86400000000)throw RangeError('TIME outside day');}
  @override bool operator ==(Object other)=>other is AtomTime&&micros==other.micros;
  @override int get hashCode=>micros.hashCode;
}
/// UTC instant in epoch microseconds; no implicit local interpretation.
final class AtomTimestamp {
  final int micros;
  AtomTimestamp(this.micros){if(micros< -62135596800000000||micros>253402300799999999)throw RangeError('UTC TIMESTAMP outside 0001..9999');}
  factory AtomTimestamp.fromDateTime(DateTime value)=>AtomTimestamp(value.microsecondsSinceEpoch);
  DateTime toUtcDateTime()=>DateTime.fromMicrosecondsSinceEpoch(micros,isUtc:true);
  @override bool operator ==(Object other)=>other is AtomTimestamp&&micros==other.micros;
  @override int get hashCode=>micros.hashCode;
}

final BigInt _two64 = BigInt.one << 64;
final BigInt _two63 = BigInt.one << 63;

int _u64Bits(BigInt v) {
  if (v < BigInt.zero || v >= _two64) {
    throw RangeError('Unsigned value must be in 0..2^64-1');
  }
  return (v >= _two63 ? v - _two64 : v).toInt();
}

BigInt _u64(int bits) => BigInt.from(bits) + (bits < 0 ? _two64 : BigInt.zero);

final class _Value extends Struct {
  @Uint32()
  external int tag;
  @Uint32()
  external int reserved;
  @Int64()
  external int integer;
  @Uint64()
  external int unsigned;
  @Double()
  external double real;
  external Pointer<Uint8> bytes;
  @Size()
  external int len;
}

final class _Event extends Struct {
  @Uint32()
  external int kind;
  @Uint32()
  external int reserved;
  external Pointer<_Value> values;
  @Size()
  external int count;
  @Uint64()
  external int affected;
}

typedef _RawCb = Int32 Function(Pointer<Void>, Uint64, Pointer<Uint8>, Size);
typedef _SqlCb = Int32 Function(Pointer<Void>, Pointer<_Event>);

final class AtomDbException implements Exception {
  const AtomDbException(this.status, this.message);
  final int status;
  final String message;
  @override
  String toString() => 'AtomDbException($status): $message';
}

/// Explicit unsigned SQL value. BigInt retains the whole 64-bit range.
final class AtomUnsigned {
  AtomUnsigned(this.value) {
    _u64Bits(value);
  }
  final BigInt value;
  @override
  String toString() => value.toString();
}

enum AtomEventKind { columns, row, affected, transaction }

/// All values in a Dart event are copied from native callback memory.
final class AtomEvent {
  const AtomEvent(this.kind, this.values, this.affected);
  final AtomEventKind kind;
  final List<Object?> values;
  final BigInt affected;
}

/// Caller-managed ML-KEM-768 owner credential; clear the mutable private
/// bytes after use. Retain private backups in separately protected custody.
final class AtomPqOwner {
  final Uint8List publicKey, privateKey;
  AtomPqOwner(this.publicKey,this.privateKey) {
    if(publicKey.length!=1184||privateKey.length!=2400) throw ArgumentError('invalid PQ owner key sizes');
  }
  void close()=>privateKey.fillRange(0,privateKey.length,0);
}

final class AtomDbLibrary {
  AtomDbLibrary(DynamicLibrary lib)
    : _native = lib,
      _version = lib.lookupFunction<Uint32 Function(), int Function()>(
        'atomdb_abi_version',
      ),
      _error = lib.lookupFunction<
        Size Function(Pointer<Uint8>, Size),
        int Function(Pointer<Uint8>, int)
      >('atomdb_last_error'),
      _open = lib.lookupFunction<
        Int32 Function(
          Pointer<Uint8>,
          Size,
          Uint32,
          Uint32,
          Pointer<Uint8>,
          Size,
          Pointer<Uint8>,
          Size,
          Pointer<Uint64>,
        ),
        int Function(
          Pointer<Uint8>,
          int,
          int,
          int,
          Pointer<Uint8>,
          int,
          Pointer<Uint8>,
          int,
          Pointer<Uint64>,
        )
      >('atomdb_open'),
      _close = lib.lookupFunction<Int32 Function(Uint64), int Function(int)>(
        'atomdb_close',
      ),
      _put = lib.lookupFunction<
        Int32 Function(Uint64, Uint64, Pointer<Uint8>, Size),
        int Function(int, int, Pointer<Uint8>, int)
      >('atomdb_raw_put'),
      _get = lib.lookupFunction<
        Int32 Function(
          Uint64,
          Uint64,
          Pointer<NativeFunction<_RawCb>>,
          Pointer<Void>,
        ),
        int Function(int, int, Pointer<NativeFunction<_RawCb>>, Pointer<Void>)
      >('atomdb_raw_get'),
      _delete = lib.lookupFunction<
        Int32 Function(Uint64, Uint64),
        int Function(int, int)
      >('atomdb_raw_delete'),
      _scan = lib.lookupFunction<
        Int32 Function(
          Uint64,
          Uint64,
          Uint64,
          Pointer<NativeFunction<_RawCb>>,
          Pointer<Void>,
        ),
        int Function(
          int,
          int,
          int,
          Pointer<NativeFunction<_RawCb>>,
          Pointer<Void>,
        )
      >('atomdb_raw_scan'),
      _check = lib.lookupFunction<
        Int32 Function(Uint64, Pointer<Uint64>, Pointer<Uint64>),
        int Function(int, Pointer<Uint64>, Pointer<Uint64>)
      >('atomdb_check'),
      _sql = lib.lookupFunction<
        Int32 Function(
          Uint64,
          Pointer<Uint8>,
          Size,
          Pointer<_Value>,
          Size,
          Uint64,
          Pointer<NativeFunction<_SqlCb>>,
          Pointer<Void>,
        ),
        int Function(
          int,
          Pointer<Uint8>,
          int,
          Pointer<_Value>,
          int,
          int,
          Pointer<NativeFunction<_SqlCb>>,
          Pointer<Void>,
        )
      >('atomdb_sql_with_types') {
    final actual = _version();
    if (actual != atomdbAbi) throw StateError('Unsupported native ABI $actual');
  }

  /// Use an explicit path for a desktop SDK binary. Mobile apps package the
  /// matching shared library; iOS statically links symbols into the process.
  factory AtomDbLibrary.load({String? path}) {
    if (path != null) return AtomDbLibrary(DynamicLibrary.open(path));
    if (Platform.isIOS) return AtomDbLibrary(DynamicLibrary.process());
    final name =
        Platform.isWindows
            ? 'atomdb.dll'
            : Platform.isMacOS
            ? 'libatomdb.dylib'
            : 'libatomdb.so';
    return AtomDbLibrary(DynamicLibrary.open(name));
  }

  final DynamicLibrary _native;
  final int Function() _version;
  final int Function(Pointer<Uint8>, int) _error;
  final int Function(
    Pointer<Uint8>,
    int,
    int,
    int,
    Pointer<Uint8>,
    int,
    Pointer<Uint8>,
    int,
    Pointer<Uint64>,
  )
  _open;
  final int Function(int) _close;
  final int Function(int, int, Pointer<Uint8>, int) _put;
  final int Function(int, int, Pointer<NativeFunction<_RawCb>>, Pointer<Void>)
  _get;
  final int Function(int, int) _delete;
  final int Function(
    int,
    int,
    int,
    Pointer<NativeFunction<_RawCb>>,
    Pointer<Void>,
  )
  _scan;
  final int Function(int, Pointer<Uint64>, Pointer<Uint64>) _check;
  final int Function(
    int,
    Pointer<Uint8>,
    int,
    Pointer<_Value>,
    int,
    int,
    Pointer<NativeFunction<_SqlCb>>,
    Pointer<Void>,
  )
  _sql;

  Never _fail(int status) {
    final len = _error(nullptr, 0);
    final size = len > 65536 ? 65536 : (len < 1 ? 1 : len);
    final p = calloc<Uint8>(size);
    try {
      _error(p, size);
      final data = p.asTypedList(size);
      final nul = data.indexOf(0);
      throw AtomDbException(
        status,
        utf8.decode(
          data.sublist(0, nul < 0 ? size : nul),
          allowMalformed: true,
        ),
      );
    } finally {
      calloc.free(p);
    }
  }

  void _ok(int status) {
    if (status != atomdbOk) _fail(status);
  }

  /// Restores an authenticated archive to a new encrypted file.
  /// The native engine rejects existing destinations and verifies integrity.
  void restoreEncrypted(String source,String destination,{
      required Uint8List archivePassword,required Uint8List databasePassword,
      Uint8List? archiveKey,Uint8List? databaseKey}) {
    final restore=_native.lookupFunction<
      Int32 Function(Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint8>,Size),
      int Function(Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint8>,int)
    >('atomdb_restore_encrypted');
    final bytes=<List<int>>[utf8.encode(source),utf8.encode(destination),archivePassword,archiveKey??const [],databasePassword,databaseKey??const []];
    final pointers=<Pointer<Uint8>>[];
    try{
      for(final b in bytes){pointers.add(_copy(b));}
      _ok(restore(pointers[0],bytes[0].length,pointers[1],bytes[1].length,pointers[2],bytes[2].length,pointers[3],bytes[3].length,pointers[4],bytes[4].length,pointers[5],bytes[5].length));
    }finally{for(var i=0;i<pointers.length;i++){_wipeFree(pointers[i],bytes[i].length);}}
  }

  int get pqOwnerCapability=>_native.lookupFunction<Uint32 Function(),int Function()>('atomdb_pq_owner_capability')();
  int get pqCompressionCapability=>_native.lookupFunction<Uint32 Function(),int Function()>('atomdb_pq_compression_capability')();
  AtomPqOwner generatePqOwner() {
    if((pqOwnerCapability&2)==0)throw StateError('mandatory PQ owner capability unavailable');
    final f=_native.lookupFunction<Int32 Function(Pointer<Uint8>,Size,Pointer<Uint8>,Size),int Function(Pointer<Uint8>,int,Pointer<Uint8>,int)>('atomdb_pq_owner_keypair');
    final p=calloc<Uint8>(1184),k=calloc<Uint8>(2400);
    try{_ok(f(p,1184,k,2400));return AtomPqOwner(_bytes(p,1184),_bytes(k,2400));}
    finally{_wipeFree(p,1184);_wipeFree(k,2400);}
  }
  AtomDatabase createPqOnly(String path,Uint8List publicKey,{bool relational=true,int pageSize=4096,bool compression=false}){
    if((pqOwnerCapability&2)==0)throw StateError('mandatory PQ owner capability unavailable');
    if(compression){
      if(!relational)throw ArgumentError('adaptive compression requires relational storage');
      final cap=_native.lookupFunction<Uint32 Function(),int Function()>('atomdb_pq_compression_capability');
      if(cap()!=1)throw StateError('adaptive relational compression unavailable');
    }
    if(publicKey.length!=1184||pageSize<0||pageSize>0xffffffff)throw ArgumentError('invalid PQ arguments');
    final f=_native.lookupFunction<Int32 Function(Pointer<Uint8>,Size,Uint32,Uint32,Pointer<Uint8>,Size,Pointer<Uint64>),int Function(Pointer<Uint8>,int,int,int,Pointer<Uint8>,int,Pointer<Uint64>)>('atomdb_pq_only_create');
    final b=utf8.encode(path),p=_copy(b),k=_copy(publicKey),h=calloc<Uint64>();
    try{_ok(f(p,b.length,compression?2:(relational?1:0),pageSize,k,1184,h));return AtomDatabase._(this,h.value,relational);}
    finally{_wipeFree(p,b.length);_wipeFree(k,1184);calloc.free(h);}
  }
  AtomDatabase openPqOnly(String path,AtomPqOwner owner,Uint8List anchor,{bool relational=true}){
    if((pqOwnerCapability&2)==0)throw StateError('mandatory PQ owner capability unavailable');
    if(anchor.length!=112)throw ArgumentError('exact independently trusted anchor required');
    final f=_native.lookupFunction<Int32 Function(Pointer<Uint8>,Size,Uint32,Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint64>),int Function(Pointer<Uint8>,int,int,Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint64>)>('atomdb_pq_only_open_anchored');
    final b=utf8.encode(path),p=_copy(b),k=_copy(owner.publicKey),q=_copy(owner.privateKey),a=_copy(anchor),h=calloc<Uint64>();
    try{_ok(f(p,b.length,relational?1:0,k,1184,q,2400,a,112,h));return AtomDatabase._(this,h.value,relational);}
    finally{_wipeFree(p,b.length);_wipeFree(k,1184);_wipeFree(q,2400);_wipeFree(a,112);calloc.free(h);}
  }

  AtomDatabase open(
    String path, {
    bool create = false,
    bool relational = false,
    bool encrypted = false,
    int pageSize = 0,
    Uint8List? password,
    Uint8List? key,
  }) {
    if (pageSize < 0 || pageSize > 0xffffffff) throw RangeError('page size');
    final pathBytes = utf8.encode(path);
    if (pathBytes.isEmpty ||
        pathBytes.length > 32768 ||
        path.contains('\u0000'))
      throw ArgumentError('invalid path');
    if ((password?.length ?? 0) > 1024 || (key != null && key.length != 32))
      throw ArgumentError('invalid credential length');
    if (encrypted != ((password?.isNotEmpty) ?? false) ||
        (!encrypted && key != null))
      throw ArgumentError('credential mode mismatch');
    final p = _copy(pathBytes),
        pw = _copy(password ?? const []),
        k = _copy(key ?? const []);
    final out = calloc<Uint64>();
    try {
      _ok(
        _open(
          p,
          pathBytes.length,
          (create ? _create : 0) |
              (relational ? _relational : 0) |
              (encrypted ? _encrypted : 0),
          pageSize,
          pw,
          password?.length ?? 0,
          k,
          key?.length ?? 0,
          out,
        ),
      );
      return AtomDatabase._(this, out.value, relational);
    } finally {
      _wipeFree(pw, password?.length ?? 0);
      _wipeFree(k, key?.length ?? 0);
      calloc.free(p);
      calloc.free(out);
    }
  }
}

Pointer<Uint8> _copy(List<int> data) {
  if (data.isEmpty) return nullptr;
  final result = calloc<Uint8>(data.length);
  result.asTypedList(data.length).setAll(0, data);
  return result;
}

void _wipeFree(Pointer<Uint8> p, int length) {
  if (p == nullptr) return;
  p.asTypedList(length).fillRange(0, length, 0);
  calloc.free(p);
}

Uint8List _bytes(Pointer<Uint8> p, int len) =>
    len == 0 ? Uint8List(0) : Uint8List.fromList(p.asTypedList(len));

final class AtomDatabase {
  AtomDatabase._(this._lib, this._handle, this.relational);
  final AtomDbLibrary _lib;
  int _handle;
  final bool relational;
  bool _busy = false;
  bool get closed => _handle == 0;

  T _call<T>(T Function() op) {
    if (closed) throw StateError('database closed');
    if (_busy) throw StateError('database busy; do not re-enter a callback');
    _busy = true;
    try {
      return op();
    } finally {
      _busy = false;
    }
  }

  void close() {
    if (closed) return;
    _call(() {
      _lib._ok(_lib._close(_handle));
      _handle = 0;
    });
  }

  BigInt nativeGeneration()=>_call((){
    final f=_lib._native.lookupFunction<Int32 Function(Uint64,Pointer<Uint64>),int Function(int,Pointer<Uint64>)>('atomdb_relational_generation');
    final out=calloc<Uint64>();try{_lib._ok(f(_handle,out));return _u64(out.value);}finally{calloc.free(out);}
  });
  Uint8List captureRollbackAnchor()=>_call((){
    final f=_lib._native.lookupFunction<Int32 Function(Uint64,Pointer<Uint8>,Size),int Function(int,Pointer<Uint8>,int)>('atomdb_capture_rollback_anchor');
    final a=calloc<Uint8>(112);try{_lib._ok(f(_handle,a,112));return _bytes(a,112);}finally{_wipeFree(a,112);}
  });
  Uint8List freshPqCopy(String destination,AtomPqOwner owner)=>_call((){
    final f=_lib._native.lookupFunction<Int32 Function(Uint64,Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint8>,Size),int Function(int,Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint8>,int)>('atomdb_pq_fresh_copy');
    final b=utf8.encode(destination),p=_copy(b),k=_copy(owner.publicKey),q=_copy(owner.privateKey),a=calloc<Uint8>(112);
    try{_lib._ok(f(_handle,p,b.length,k,1184,q,2400,a,112));return _bytes(a,112);}
    finally{_wipeFree(p,b.length);_wipeFree(k,1184);_wipeFree(q,2400);_wipeFree(a,112);}
  });
  /// Changes owner wrapping, NOT the current DEK.
  BigInt rotatePqOwner(Uint8List publicKey)=>_call((){
    if(publicKey.length!=1184)throw ArgumentError('invalid PQ public key');
    final f=_lib._native.lookupFunction<Int32 Function(Uint64,Pointer<Uint8>,Size,Pointer<Uint64>),int Function(int,Pointer<Uint8>,int,Pointer<Uint64>)>('atomdb_pq_only_rotate');
    final p=_copy(publicKey),out=calloc<Uint64>();try{_lib._ok(f(_handle,p,1184,out));return _u64(out.value);}finally{_wipeFree(p,1184);calloc.free(out);}
  });

  /// Consistent authenticated archive from this relational database.
  void backup(String destination,{required Uint8List password,Uint8List? key}) => _call((){
    if(!relational)throw StateError('Relational database required');
    final backup=_lib._native.lookupFunction<
      Int32 Function(Uint64,Pointer<Uint8>,Size,Pointer<Uint8>,Size,Pointer<Uint8>,Size),
      int Function(int,Pointer<Uint8>,int,Pointer<Uint8>,int,Pointer<Uint8>,int)
    >('atomdb_rel_backup');
    final bytes=<List<int>>[utf8.encode(destination),password,key??const []];
    final pointers=<Pointer<Uint8>>[];
    try{
      for(final b in bytes){pointers.add(_copy(b));}
      _lib._ok(backup(_handle,pointers[0],bytes[0].length,pointers[1],bytes[1].length,pointers[2],bytes[2].length));
    }finally{for(var i=0;i<pointers.length;i++){_wipeFree(pointers[i],bytes[i].length);}}
  });

  void put(BigInt key, Uint8List bytes) => _call(() {
    if (bytes.length > 16 * 1024 * 1024)
      throw ArgumentError('value exceeds 16 MiB');
    final p = _copy(bytes);
    try {
      _lib._ok(_lib._put(_handle, _u64Bits(key), p, bytes.length));
    } finally {
      _wipeFree(p, bytes.length);
    }
  });
  Uint8List? get(BigInt key) => _call(() {
    Uint8List? result;
    Object? failure;
    StackTrace? trace;
    final cb = NativeCallable<_RawCb>.isolateLocal((
      Pointer<Void> _,
      int k,
      Pointer<Uint8> p,
      int n,
    ) {
      try {
        result = _bytes(p, n);
        return 0;
      } catch (e, s) {
        failure = e;
        trace = s;
        return 1;
      }
    }, exceptionalReturn: 1);
    try {
      final status = _lib._get(
        _handle,
        _u64Bits(key),
        cb.nativeFunction,
        nullptr,
      );
      if (failure != null) Error.throwWithStackTrace(failure!, trace!);
      if (status == atomdbNotFound) return null;
      _lib._ok(status);
      return result;
    } finally {
      cb.close();
    }
  });
  bool delete(BigInt key) => _call(() {
    final status = _lib._delete(_handle, _u64Bits(key));
    if (status == atomdbNotFound) return false;
    _lib._ok(status);
    return true;
  });

  /// Inclusive range. Return false from visit for cooperative cancellation.
  /// Returns true if completed, false if stopped.
  bool scan(BigInt low, BigInt high, bool Function(BigInt, Uint8List) visit) =>
      _call(() {
        Object? failure;
        StackTrace? trace;
        final cb = NativeCallable<_RawCb>.isolateLocal((
          Pointer<Void> _,
          int k,
          Pointer<Uint8> p,
          int n,
        ) {
          try {
            return visit(_u64(k), _bytes(p, n)) ? 0 : 1;
          } catch (e, s) {
            failure = e;
            trace = s;
            return 1;
          }
        }, exceptionalReturn: 1);
        try {
          final status = _lib._scan(
            _handle,
            _u64Bits(low),
            _u64Bits(high),
            cb.nativeFunction,
            nullptr,
          );
          if (failure != null) Error.throwWithStackTrace(failure!, trace!);
          if (status == atomdbCancelled) return false;
          _lib._ok(status);
          return true;
        } finally {
          cb.close();
        }
      });

  ({BigInt tables, BigInt records}) check() => _call(() {
    final t = calloc<Uint64>(), r = calloc<Uint64>();
    try {
      _lib._ok(_lib._check(_handle, t, r));
      return (tables: _u64(t.value), records: _u64(r.value));
    } finally {
      calloc.free(t);
      calloc.free(r);
    }
  });

  /// Parameters: null, int (signed 64-bit), AtomUnsigned (whole u64), double,
  /// bool, String, Uint8List. Event callback is synchronous; false before
  /// final transaction event cancels and rolls back. Returns false on cancel.
  /// Prior events are provisional until the transaction commits.
  bool sql(
    String sql, {
    List<Object?> params = const [],
    bool Function(AtomEvent)? visit,
    bool readOnly = false,
    bool atomicBatch = false,
  }) => _call(() {
    if(atomicBatch&&(readOnly||!relational))throw ArgumentError("atomic batch requires writable relational owner");
    final text = utf8.encode(sql);
    if (text.length > 1024 * 1024 || params.length > 100000)
      throw ArgumentError('SQL bounds exceeded');
    final p = _copy(text),
        args = calloc<_Value>(params.isEmpty ? 1 : params.length);
    final owned = <({Pointer<Uint8> pointer, int len})>[];
    NativeCallable<_SqlCb>? cb;
    Object? failure;
    StackTrace? trace;
    try {
      int total = 0;
      for (var i = 0; i < params.length; i++) {
        final a = (args + i).ref;
        final value = params[i];
        a.reserved = 0;
        List<int>? data;
        if (value == null) {
          a.tag = _null;
        } else if (value is AtomUnsigned) {
          a.tag = _unsigned;
          a.unsigned = _u64Bits(value.value);
        } else if (value is int) {
          a.tag = _integer;
          a.integer = value;
        } else if (value is double && value.isFinite) {
          a.tag = _real;
          a.real = value;
        } else if (value is bool) {
          a.tag = _boolean;
          a.unsigned = value ? 1 : 0;
        } else if (value is String) {
          a.tag = _text;
          data = utf8.encode(value);
        } else if (value is AtomJson) {
          a.tag = _json; data = utf8.encode(value.raw);
        } else if (value is AtomDate) {
          a.tag = _date; a.integer = value.days;
        } else if (value is AtomTime) {
          a.tag = _time; a.unsigned = value.micros;
        } else if (value is AtomTimestamp) {
          a.tag = _timestamp; a.integer = value.micros;
        } else if (value is AtomDecimal) {
          a.tag = _decimal;
          data = value.bytes;
        } else if (value is AtomUuid) {
          a.tag = _uuid;
          data = value.bytes;
        } else if (value is Uint8List) {
          a.tag = _blob;
          data = value;
        } else {
          throw ArgumentError('unsupported SQL parameter type');
        }
        total += data?.length ?? 8;
        if (total > 16 * 1024 * 1024)
          throw ArgumentError('binding bytes exceed 16 MiB');
        if (data != null) {
          a.bytes = _copy(data);
          a.len = data.length;
          owned.add((pointer: a.bytes, len: a.len));
        }
      }
      if (visit != null) {
        cb = NativeCallable<_SqlCb>.isolateLocal((
          Pointer<Void> _,
          Pointer<_Event> pointer,
        ) {
          try {
            final e = pointer.ref;
            if (e.kind < 1 || e.kind > 4)
              throw StateError('unknown native event');
            final values = <Object?>[];
            for (var i = 0; i < e.count; i++) {
              final v = (e.values + i).ref;
              values.add(switch (v.tag) {
                _null => null,
                _integer => v.integer,
                _unsigned => AtomUnsigned(_u64(v.unsigned)),
                _real => v.real,
                _boolean => v.unsigned != 0,
                _text => utf8.decode(_bytes(v.bytes, v.len)),
                _blob => _bytes(v.bytes, v.len),
                _uuid => AtomUuid(_bytes(v.bytes, v.len)),
                _decimal => AtomDecimal.fromWire(_bytes(v.bytes, v.len)),
                _date => AtomDate(v.integer),
                _time => AtomTime(v.unsigned),
                _timestamp => AtomTimestamp(v.integer),
                _json => AtomJson(utf8.decode(_bytes(v.bytes,v.len))),
                _ => throw StateError('unknown native value tag'),
              });
            }
            return visit(
                  AtomEvent(
                    AtomEventKind.values[e.kind - 1],
                    List.unmodifiable(values),
                    _u64(e.affected),
                  ),
                )
                ? 0
                : 1;
          } catch (e, s) {
            failure = e;
            trace = s;
            return 1;
          }
        }, exceptionalReturn: 1);
      }
      final execute = atomicBatch ? _lib._native.lookupFunction<
              Int32 Function(Uint64,Pointer<Uint8>,Size,Pointer<_Value>,Size,Uint64,Pointer<NativeFunction<_SqlCb>>,Pointer<Void>),
              int Function(int,Pointer<Uint8>,int,Pointer<_Value>,int,int,Pointer<NativeFunction<_SqlCb>>,Pointer<Void>)
            >('atomdb_sql_batch_with_types') : readOnly
          ? _lib._native.lookupFunction<
              Int32 Function(Uint64,Pointer<Uint8>,Size,Pointer<_Value>,Size,Uint64,Pointer<NativeFunction<_SqlCb>>,Pointer<Void>),
              int Function(int,Pointer<Uint8>,int,Pointer<_Value>,int,int,Pointer<NativeFunction<_SqlCb>>,Pointer<Void>)
            >('atomdb_sql_read_only')
          : _lib._sql;
      final status = execute(
        _handle,
        p,
        text.length,
        args,
        params.length,
        0x1fff,
        cb?.nativeFunction ?? nullptr,
        nullptr,
      );
      if (failure != null) {
        // A final callback exception may occur after commit. Never falsely
        // report rollback; report native status explicitly with error.
        if (status == atomdbOk)
          throw StateError(
            'SQL resolved successfully before callback exception: $failure',
          );
        Error.throwWithStackTrace(failure!, trace!);
      }
      if (status == atomdbCancelled) return false;
      _lib._ok(status);
      return true;
    } finally {
      cb?.close();
      for (final b in owned) {
        _wipeFree(b.pointer, b.len);
      }
      calloc.free(args);
      _wipeFree(p, text.length);
    }
  });
}
