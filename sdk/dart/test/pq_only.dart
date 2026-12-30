import 'dart:io';
import 'dart:typed_data';
import 'package:atomdb/atomdb.dart';
void expect(bool b){if(!b)throw StateError('assertion failed');}
void reject(void Function() f){try{f();}on AtomDbException{return;}throw StateError('unexpected success');}
void main(List<String> args){
 final lib=AtomDbLibrary.load(path:args.single);
 expect(lib.pqOwnerCapability==3);
 final d=Directory.systemTemp.createTempSync('atomdb-dart-pq-');
 final owner=lib.generatePqOwner(),next=lib.generatePqOwner();
 final p='${d.path}/db.atomdb';AtomDatabase? db;
 try{
  db=lib.createPqOnly(p,owner.publicKey,compression:Platform.environment['ATOMDB_REQUIRE_ADAPTIVE_COMPRESSION']=='1');
  db.sql('CREATE TABLE t(id UNSIGNED PRIMARY KEY,word TEXT)');
  final g=db.nativeGeneration();
  db.sql('INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)',params:[AtomUnsigned(BigInt.one),'မြန်မာ',AtomUnsigned(BigInt.two),'🔐'],atomicBatch:true);
  expect(db.nativeGeneration()==g+BigInt.one);
  reject(()=>db!.sql('INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)',params:[AtomUnsigned(BigInt.from(3)),'new',AtomUnsigned(BigInt.one),'duplicate'],atomicBatch:true));
  expect(db.nativeGeneration()==g+BigInt.one);
  final a=db.captureRollbackAnchor();db.close();db=null;
  expect(String.fromCharCodes(File(p).readAsBytesSync().sublist(0,8))=='ATOMENC3');
  reject(()=>lib.open(p,relational:true,encrypted:true,password:Uint8List.fromList([1])).close());
  reject(()=>lib.openPqOnly(p,next,a).close());
  db=lib.openPqOnly(p,owner,a);
  expect(db.rotatePqOwner(next.publicKey)==BigInt.one);
  final b=db.captureRollbackAnchor();db.close();db=null;
  reject(()=>lib.openPqOnly(p,owner,b).close());
  reject(()=>lib.openPqOnly(p,next,a).close());
  db=lib.openPqOnly(p,next,b);expect(db.check().records==BigInt.two);
  final copy='${d.path}/fresh.atomdb',before=db.captureRollbackAnchor(),fresh=db.freshPqCopy(copy,owner);
  final after=db.captureRollbackAnchor();expect(before.length==after.length);
  for(var n=0;n<before.length;n++){expect(before[n]==after[n]);}
  reject(()=>db!.freshPqCopy(copy,owner));
  final reopened=lib.openPqOnly(copy,owner,fresh);try{expect(reopened.check().records==BigInt.two);}finally{reopened.close();}
  print('Dart FFI native PQ-only atomic rollback, rotation, no downgrade PASS');
 }finally{db?.close();owner.close();next.close();d.deleteSync(recursive:true);}
}
