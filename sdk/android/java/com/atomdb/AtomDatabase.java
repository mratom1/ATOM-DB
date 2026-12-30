package com.atomdb;

import java.math.BigInteger;
import java.math.BigDecimal;
import java.nio.ByteBuffer;
import java.nio.CharBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;


/** Synchronous native ATOM DB embedded binding. Close explicitly. */
public final class AtomDatabase implements AutoCloseable {
    public static final String PRODUCT_VERSION = "0.4.1";
    public static final int NULL=0, INTEGER=1, UNSIGNED=2, REAL=3, BOOLEAN=4, TEXT=5, BLOB=6, UUID=7, DECIMAL=8, DATE=9, TIME=10, TIMESTAMP=11, JSON=12;
    public static final int COLUMNS=1, ROW=2, AFFECTED=3, TRANSACTION=4;
    private static final BigInteger U64_MAX=BigInteger.ONE.shiftLeft(64).subtract(BigInteger.ONE);
    static {
        System.loadLibrary("atomdb");
        System.loadLibrary("atomdb_jni");
        if(nativeAbi()!=1) throw new LinkageError("unsupported ATOM DB ABI");
    }
    public static final class AtomDbException extends RuntimeException {
        private static final long serialVersionUID=1L;
        public final int status;
        public AtomDbException(int status,String message){super(message);this.status=status;}
        public AtomDbException(int status,byte[] message){this(status,new String(message,StandardCharsets.UTF_8));}
    }
    public static final class Value {
        public final int tag;
        public final long bits;
        public final double real;
        public final byte[] bytes;
        // Native callback constructor. Byte[] is copied from native.
        public Value(int tag,long bits,double real,byte[] bytes){
            this.tag=tag;this.bits=bits;this.real=real;this.bytes=bytes;
        }
        public static Value nil(){return new Value(NULL,0,0,null);}
        public static Value integer(long n){return new Value(INTEGER,n,0,null);}
        public static Value unsigned(BigInteger n){return new Value(UNSIGNED,bits(n),0,null);}
        public static Value real(double n){if(Double.isNaN(n)||Double.isInfinite(n))throw new IllegalArgumentException("nonfinite real");return new Value(REAL,0,n,null);}
        public static Value bool(boolean n){return new Value(BOOLEAN,n?1:0,0,null);}
        public static Value text(String s){return new Value(TEXT,0,0,utf8(s));}
        public static Value json(String raw){return new Value(JSON,0,0,utf8(raw));}
        public String asJson(){if(tag!=JSON)throw new IllegalStateException("not JSON");return decode(bytes);}
        public static Value blob(byte[] b){return new Value(BLOB,0,0,b.clone());}
        public static Value uuid(byte[] b){if(b==null||b.length!=16)throw new IllegalArgumentException("UUID requires 16 bytes");return new Value(UUID,0,0,b.clone());}
        public byte[] asUuid(){if(tag!=UUID||bytes==null||bytes.length!=16)throw new IllegalStateException("not UUID");return bytes.clone();}
        public static Value decimal(BigDecimal input){
            BigDecimal d=input.stripTrailingZeros();
            long digits=(long)d.precision()-Math.min(0,d.scale());
            if(d.scale()>38||digits>38)throw new IllegalArgumentException("DECIMAL precision or scale exceeds 38");
            if(d.scale()<0)d=d.setScale(0);
            byte[] big=d.unscaledValue().toByteArray();
            byte[] little=new byte[17];byte sign=(byte)(d.signum()<0?255:0);
            java.util.Arrays.fill(little,0,16,sign);
            for(int i=0;i<big.length;i++)little[i]=big[big.length-1-i];
            little[16]=(byte)d.scale();return new Value(DECIMAL,0,0,little);
        }
        public static Value dateDays(int days){if(days< -719162||days>2932896)throw new IllegalArgumentException("DATE outside 0001..9999");return new Value(DATE,days,0,null);}
        public static Value timeMicros(long micros){if(micros<0||micros>=86400000000L)throw new IllegalArgumentException("TIME outside day");return new Value(TIME,micros,0,null);}
        public static Value timestampMicros(long micros){if(micros< -62135596800000000L||micros>253402300799999999L)throw new IllegalArgumentException("TIMESTAMP outside 0001..9999");return new Value(TIMESTAMP,micros,0,null);}
        public int asDateDays(){if(tag!=DATE)throw new IllegalStateException("not DATE");return Math.toIntExact(bits);}
        public long asTimeMicros(){if(tag!=TIME)throw new IllegalStateException("not TIME");return bits;}
        public long asTimestampMicros(){if(tag!=TIMESTAMP)throw new IllegalStateException("not TIMESTAMP");return bits;}
        public BigDecimal asDecimal(){
            if(tag!=DECIMAL||bytes==null||bytes.length!=17||Byte.toUnsignedInt(bytes[16])>38)throw new IllegalStateException("not DECIMAL");
            byte[] big=new byte[16];for(int i=0;i<16;i++)big[i]=bytes[15-i];
            return new BigDecimal(new BigInteger(big),Byte.toUnsignedInt(bytes[16]));
        }

        public BigInteger asUnsigned(){if(tag!=UNSIGNED)throw new IllegalStateException("not unsigned");return unsignedBits(bits);}
        public String asText(){if(tag!=TEXT)throw new IllegalStateException("not text");return decode(bytes);}
    }
    public static final class Event {
        public final int kind;
        public final Value[] values;
        public final long affectedBits;
        public Event(int kind,Value[] values,long affectedBits){this.kind=kind;this.values=values;this.affectedBits=affectedBits;}
        public BigInteger affected(){return unsignedBits(affectedBits);}
    }
    @FunctionalInterface public interface RawVisitor { boolean visit(long keyBits,byte[] bytes); }
    @FunctionalInterface public interface SqlVisitor { boolean visit(Event event); }
    public static final class Counts {
        public final BigInteger tables,records;
        Counts(long t,long r){tables=unsignedBits(t);records=unsignedBits(r);}
    }
    /** Owner keypair buffers belong to the caller. Keep independent trusted
     * backups; close this instance to clear the mutable private buffer. */
    public static final class PqOwner implements AutoCloseable {
        public final byte[] publicKey,privateKey;
        public PqOwner(byte[] p,byte[] k){if(p==null||k==null||p.length!=1184||k.length!=2400)throw new IllegalArgumentException("invalid PQ keys");publicKey=p;privateKey=k;}
        @Override public void close(){java.util.Arrays.fill(privateKey,(byte)0);}
    }
    public static int pqOwnerCapability(){return nativePqCapability();}
    public static int pqCompressionCapability(){return nativePqCompressionCapability();}
    public static PqOwner generatePqOwner(){
        if((pqOwnerCapability()&2)==0)throw new IllegalStateException("mandatory PQ owner unavailable");
        PqOwner owner=new PqOwner(new byte[1184],new byte[2400]);
        try{nativePqGenerate(owner.publicKey,owner.privateKey);return owner;}catch(RuntimeException|Error e){owner.close();throw e;}
    }
    public static AtomDatabase createPqOnly(String path,boolean relational,byte[] publicKey){
        if((pqOwnerCapability()&2)==0)throw new IllegalStateException("mandatory PQ owner unavailable");
        if(publicKey==null||publicKey.length!=1184)throw new IllegalArgumentException("invalid owner public key");
        return new AtomDatabase(nativePqOpen(utf8(path),true,relational,4096,publicKey,null,null));
    }
    /** Explicit new relational adaptive-compression PQ database. */
    public static AtomDatabase createPqOnlyCompressed(String path,byte[] publicKey){
        if(nativePqCompressionCapability()!=1)throw new IllegalStateException("adaptive relational compression unavailable");
        if(publicKey==null||publicKey.length!=1184)throw new IllegalArgumentException("invalid owner public key");
        return new AtomDatabase(nativePqCreateCompressed(utf8(path),4096,publicKey));
    }
    public static AtomDatabase openPqOnly(String path,boolean relational,PqOwner owner,byte[] anchor){
        if((pqOwnerCapability()&2)==0)throw new IllegalStateException("mandatory PQ owner unavailable");
        if(owner==null||anchor==null||anchor.length!=112)throw new IllegalArgumentException("owner and trusted exact anchor required");
        return new AtomDatabase(nativePqOpen(utf8(path),false,relational,0,owner.publicKey,owner.privateKey,anchor));
    }
    public BigInteger nativeGeneration(){long h=begin();try{return unsignedBits(nativeCommittedGeneration(h));}finally{end();}}
    public byte[] captureRollbackAnchor(){long h=begin();try{return nativeAnchor(h);}finally{end();}}
    /** Owner rewrap only, not fresh DEK rotation. */
    public byte[] freshPqCopy(String path,PqOwner owner){long h=begin();try{return nativePqFreshCopy(h,utf8(path),owner.publicKey,owner.privateKey);}finally{end();}}
    public BigInteger rotatePqOwner(byte[] publicKey){if(publicKey==null||publicKey.length!=1184)throw new IllegalArgumentException("invalid owner public key");long h=begin();try{return unsignedBits(nativePqRotate(h,publicKey));}finally{end();}}
    private long handle;
    private boolean busy;
    private AtomDatabase(long handle){this.handle=handle;}
    public static BigInteger unsignedBits(long bits){BigInteger n=BigInteger.valueOf(bits);return bits<0?n.add(BigInteger.ONE.shiftLeft(64)):n;}
    public static long bits(BigInteger value){
        if(value.signum()<0||value.compareTo(U64_MAX)>0)throw new IllegalArgumentException("u64 range");
        return value.longValue();
    }
    private static byte[] utf8(String text) {
        try {
            ByteBuffer b=StandardCharsets.UTF_8.newEncoder().onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT).encode(CharBuffer.wrap(text));
            byte[] out=new byte[b.remaining()];b.get(out);return out;
        } catch(CharacterCodingException e){throw new IllegalArgumentException("invalid Unicode input",e);}
    }
    private static String decode(byte[] bytes){
        try{return StandardCharsets.UTF_8.newDecoder().onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT).decode(ByteBuffer.wrap(bytes)).toString();}
        catch(CharacterCodingException e){throw new IllegalStateException("invalid native UTF-8",e);}
    }
    public static AtomDatabase open(String path,boolean create,boolean relational,boolean encrypted,int pageSize,byte[] password,byte[] key){
        if(pageSize<0||path.indexOf('\0')>=0||path.isEmpty())throw new IllegalArgumentException("path/page size");
        if(encrypted!=(password!=null&&password.length!=0)||(!encrypted&&key!=null))throw new IllegalArgumentException("credential mode");
        if(password!=null&&password.length>1024||key!=null&&key.length!=32)throw new IllegalArgumentException("credential length");
        return new AtomDatabase(nativeOpen(utf8(path),(create?1:0)|(relational?2:0)|(encrypted?4:0),pageSize,password,key));
    }
    private synchronized long begin(){
        if(handle==0)throw new IllegalStateException("closed database");
        if(busy)throw new IllegalStateException("database busy; callback reentry prohibited");
        busy=true;return handle;
    }
    private synchronized void end(){busy=false;}
    @Override public void close(){
        synchronized(this){if(handle==0)return;}
        long h=begin();
        try{nativeClose(h);synchronized(this){handle=0;}}finally{end();}
    }
    public void put(BigInteger key,byte[] bytes){long h=begin();try{nativePut(h,bits(key),bytes);}finally{end();}}
    public byte[] get(BigInteger key){long h=begin();try{return nativeGet(h,bits(key));}finally{end();}}
    public boolean delete(BigInteger key){long h=begin();try{return nativeDelete(h,bits(key));}finally{end();}}
    public Counts check(){long h=begin();try{long[] a=nativeCheck(h);return new Counts(a[0],a[1]);}finally{end();}}
    public boolean scan(BigInteger low,BigInteger high,RawVisitor visitor){
        if(visitor==null)throw new NullPointerException("visitor");
        long h=begin();try{return nativeScan(h,bits(low),bits(high),visitor);}finally{end();}
    }
    public boolean sql(String statement,Value[] params,SqlVisitor visitor){return sqlInternal(statement,params,visitor,false);}
    public boolean sqlAtomicBatch(String statement,Value[] params,SqlVisitor visitor){return sqlInternal(statement,params,visitor,true);}
    private boolean sqlInternal(String statement,Value[] params,SqlVisitor visitor,boolean atomic){
        long h=begin();
        try{
            if(params==null)params=new Value[0];
            if(params.length>100000)throw new IllegalArgumentException("too many bindings");
            int[] tags=new int[params.length];
            long[] bits=new long[params.length];
            double[] real=new double[params.length];
            byte[][] bytes=new byte[params.length][];
            int total=0;
            for(int i=0;i<params.length;i++){
                Value v=params[i];if(v==null)throw new NullPointerException("binding");
                tags[i]=v.tag;bits[i]=v.bits;real[i]=v.real;bytes[i]=v.bytes;
                int add=v.bytes==null?8:v.bytes.length;
                if(add>16*1024*1024-total)throw new IllegalArgumentException("binding bytes exceed 16 MiB");
                total+=add;
            }
            final Throwable[] failure=new Throwable[1];
            SqlVisitor guarded=visitor==null?null:event->{
                try{return visitor.visit(event);}
                catch(RuntimeException|Error e){failure[0]=e;return false;}
            };
            boolean complete=atomic?nativeSqlBatch(h,utf8(statement),tags,bits,real,bytes,guarded):nativeSql(h,utf8(statement),tags,bits,real,bytes,guarded);
            if(failure[0]!=null){
                if(complete)throw new IllegalStateException("SQL resolved before callback exception",failure[0]);
                if(failure[0] instanceof RuntimeException)throw (RuntimeException)failure[0];
                throw (Error)failure[0];
            }
            return complete;
        } finally{end();}
    }
    private static native int nativeAbi();
    private static native long nativeOpen(byte[] path,int flags,int page,byte[] password,byte[] key);
    private static native void nativeClose(long handle);
    private static native void nativePut(long handle,long key,byte[] data);
    private static native byte[] nativeGet(long handle,long key);
    private static native boolean nativeDelete(long handle,long key);
    private static native long[] nativeCheck(long handle);
    private static native boolean nativeScan(long handle,long low,long high,RawVisitor visitor);
    private static native boolean nativeSql(long handle,byte[] sql,int[] tags,long[] bits,double[] real,byte[][] data,SqlVisitor visitor);
    private static native boolean nativeSqlBatch(long handle,byte[] sql,int[] tags,long[] bits,double[] real,byte[][] data,SqlVisitor visitor);
    private static native int nativePqCapability();
    private static native int nativePqCompressionCapability();
    private static native long nativePqCreateCompressed(byte[] path,int page,byte[] publicKey);
    private static native void nativePqGenerate(byte[] publicKey,byte[] privateKey);
    private static native long nativePqOpen(byte[] path,boolean create,boolean relational,int page,byte[] publicKey,byte[] privateKey,byte[] anchor);
    private static native long nativeCommittedGeneration(long handle);
    private static native byte[] nativeAnchor(long handle);
    private static native long nativePqRotate(long handle,byte[] publicKey);
    private static native byte[] nativePqFreshCopy(long handle,byte[] path,byte[] publicKey,byte[] privateKey);
}
