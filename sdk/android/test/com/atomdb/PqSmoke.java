package com.atomdb;
import java.math.BigInteger;
import java.nio.file.*;
import java.util.Arrays;
import static com.atomdb.AtomDatabase.*;
public final class PqSmoke {
 static void expect(boolean x){if(!x)throw new AssertionError();}
 static void reject(Runnable r){try{r.run();}catch(AtomDbException e){return;}throw new AssertionError("operation accepted");}
 public static void main(String[] a)throws Exception{
  final Path file=Path.of(a[0]).resolve("pq.atomdb");String p=file.toString();
  expect(pqOwnerCapability()==3);
  try(PqOwner owner=generatePqOwner();PqOwner next=generatePqOwner()){
   byte[] anchor,newAnchor;
   try(AtomDatabase db="1".equals(System.getenv("ATOMDB_REQUIRE_ADAPTIVE_COMPRESSION"))?createPqOnlyCompressed(p,owner.publicKey):createPqOnly(p,true,owner.publicKey)){
    db.sql("CREATE TABLE t(id UNSIGNED PRIMARY KEY,word TEXT)",null,null);
    BigInteger initial=db.nativeGeneration();
    expect(db.sqlAtomicBatch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",new Value[]{Value.unsigned(BigInteger.ONE),Value.text("မြန်မာ"),Value.unsigned(BigInteger.TWO),Value.text("🔐")},null));
    expect(db.nativeGeneration().equals(initial.add(BigInteger.ONE)));
    reject(()->db.sqlAtomicBatch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",new Value[]{Value.unsigned(BigInteger.valueOf(3)),Value.text("new"),Value.unsigned(BigInteger.ONE),Value.text("duplicate")},null));
    expect(db.nativeGeneration().equals(initial.add(BigInteger.ONE)));anchor=db.captureRollbackAnchor();
   }
   expect(Arrays.equals(Arrays.copyOf(Files.readAllBytes(file),8),"ATOMENC3".getBytes(java.nio.charset.StandardCharsets.US_ASCII)));
   reject(()->AtomDatabase.open(p,false,true,true,0,new byte[]{1},null).close());
   reject(()->openPqOnly(p,true,next,anchor).close());
   try(AtomDatabase db=openPqOnly(p,true,owner,anchor)){expect(db.rotatePqOwner(next.publicKey).equals(BigInteger.ONE));newAnchor=db.captureRollbackAnchor();}
   reject(()->openPqOnly(p,true,owner,newAnchor).close());reject(()->openPqOnly(p,true,next,anchor).close());
   try(AtomDatabase db=openPqOnly(p,true,next,newAnchor)){
    expect(db.check().records.equals(BigInteger.TWO));
    String copy=file.resolveSibling("fresh.atomdb").toString();byte[] before=db.captureRollbackAnchor();
    byte[] fresh=db.freshPqCopy(copy,owner);expect(Arrays.equals(before,db.captureRollbackAnchor()));
    reject(()->db.freshPqCopy(copy,owner));
    try(AtomDatabase reopened=openPqOnly(copy,true,owner,fresh)){expect(reopened.check().records.equals(BigInteger.TWO));}
   }
   System.out.println("JNI PQ-only atomic rollback and anchored owner rotation PASS");
  }
 }
}
