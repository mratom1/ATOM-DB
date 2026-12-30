"""Independent ATOM DB synchronous native Python SDK (ABI 1)."""
from __future__ import annotations
import ctypes as c
from pathlib import Path
import os, platform, threading, math, uuid, decimal
class AtomError(RuntimeError):
    def __init__(self,message,status=None):super().__init__(message);self.status=status
class Unsigned(int): pass
class TimestampMicros(int): """Explicit UTC microsecond timestamp."""
class DateDays(int): """Days since 1970-01-01 (Gregorian calendar)."""
class TimeMicros(int): """Microseconds since midnight."""
class JsonText(str): """Exact serialized JSON text, including original number spelling."""
def _decimal_bytes(x):
    if not x.is_finite():raise AtomError("nonfinite decimal")
    sign,digits,exp=x.as_tuple()
    if len(digits)>10000:raise AtomError("decimal input digit bound")
    digits=list(digits)
    while digits and digits[-1]==0:digits.pop();exp+=1
    if not digits:return bytes(17)
    if exp>=0:
        if len(digits)+exp>38:raise AtomError("decimal precision exceeds 38 digits")
        coef=int("".join(map(str,digits)))*10**exp;scale=0
    else:
        scale=-exp
        if len(digits)>38 or scale>38:raise AtomError("decimal precision or scale exceeds 38")
        coef=int("".join(map(str,digits)))
    if sign:coef=-coef
    return coef.to_bytes(16,"little",signed=True)+bytes([scale])
def _decimal_value(b):
    if len(b)!=17 or b[16]>38:raise AtomError("native decimal payload")
    coef=int.from_bytes(b[:16],"little",signed=True)
    if abs(coef)>=10**38:raise AtomError("native decimal precision")
    return decimal.Decimal((int(coef<0),tuple(map(int,str(abs(coef)))),-b[16]))
class Value(c.Structure):
    _fields_=[("tag",c.c_uint32),("reserved",c.c_uint32),("integer",c.c_int64),("unsigned_value",c.c_uint64),("real",c.c_double),("bytes",c.c_void_p),("len",c.c_size_t)]
class Event(c.Structure):
    _fields_=[("kind",c.c_uint32),("reserved",c.c_uint32),("values",c.POINTER(Value)),("count",c.c_size_t),("affected",c.c_uint64)]
Callback=c.CFUNCTYPE(c.c_int32,c.c_void_p,c.POINTER(Event))
class ReuseStats(c.Structure):
    _fields_=[("available",c.c_uint64),("reused_allocations",c.c_uint64),("refreshes",c.c_uint64),("promoted_after_commit",c.c_uint64),("bitmap_limited",c.c_uint32),("reserved",c.c_uint32)]
BASE_MASK=0x7f
FULL_MASK=0x1fff

def locate_library(library=None):
    if library is not None:return Path(library).resolve(strict=True)
    if env:=os.environ.get("ATOMDB_NATIVE_LIBRARY"):return Path(env).resolve(strict=True)
    system=platform.system().lower();arch=platform.machine().lower()
    arch="x64" if arch in ("x86_64","amd64") else "arm64" if arch in ("aarch64","arm64") else arch
    name={"windows":"atomdb.dll","linux":"libatomdb.so","darwin":"libatomdb.dylib"}.get(system)
    if name:
        here=Path(__file__).resolve().parent
        for base in (here/"atomdb_native",here/"native",here.parent.parent/"native"):
            p=base/f"{system}-{arch}"/name
            if p.is_file():return p
    raise AtomError("native ATOM DB library not found; use the matching Developer SDK or set ATOMDB_NATIVE_LIBRARY")

def _decode_row(e,typed):
    if e.count>1024:raise AtomError("native row field bound")
    row=[]
    for j in range(e.count):
        v=e.values[j]
        if v.tag==0:x=None
        elif v.tag==1:x=v.integer
        elif v.tag==2:x=Unsigned(v.unsigned_value)
        elif v.tag==3:x=v.real
        elif v.tag==4:x=bool(v.unsigned_value)
        elif v.tag in (5,6):
            if v.len>16*1024*1024:raise AtomError("native field byte bound")
            x=c.string_at(v.bytes,v.len) if v.len else b""
            if v.tag==5:x=x.decode("utf-8")
        elif typed and v.tag==9:x=DateDays(v.integer)
        elif typed and v.tag==10:x=TimeMicros(v.unsigned_value)
        elif typed and v.tag==11:x=TimestampMicros(v.integer)
        elif typed and v.tag in (7,8,12):
            if v.len>16*1024*1024:raise AtomError("native field byte bound")
            b=c.string_at(v.bytes,v.len) if v.len else b""
            if v.tag==7:
                if len(b)!=16:raise AtomError("native UUID payload")
                x=uuid.UUID(bytes=b)
            elif v.tag==8:x=_decimal_value(b)
            else:x=JsonText(b.decode("utf-8"))
        else:raise AtomError(f"unsupported result tag {v.tag}")
        row.append(x)
    return tuple(row)

class _Handle:
    def _init(self,library):
        self.lib=c.CDLL(str(locate_library(library)));self.handle=c.c_uint64();self._mutex=threading.Lock()
        L=self.lib;L.atomdb_abi_version.restype=c.c_uint32
        if L.atomdb_abi_version()!=1:raise AtomError("unsupported ATOM DB ABI")
        L.atomdb_last_error.argtypes=[c.c_void_p,c.c_size_t];L.atomdb_last_error.restype=c.c_size_t
        L.atomdb_close.argtypes=[c.c_uint64];L.atomdb_close.restype=c.c_int32
    def _check(self,status):
        if status:
            n=self.lib.atomdb_last_error(None,0);buf=c.create_string_buffer(min(max(n,1),65536))
            self.lib.atomdb_last_error(buf,len(buf))
            raise AtomError(f"ATOM DB error {status}: {buf.value.decode('utf-8','replace')}",status)
    def _enter(self):
        if not self._mutex.acquire(blocking=False):raise AtomError("database handle busy",6)
    def close(self):
        self._enter()
        try:
            if self.handle.value:self._check(self.lib.atomdb_close(self.handle));self.handle.value=0
        finally:self._mutex.release()
    def __enter__(self):return self
    def __exit__(self,*_):self.close()
    def _sql(self,sql,params,on_row,fn,extra=(),remote=False,typed=False):
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            s=sql.encode("utf-8")
            if not s or len(s)>1024*1024 or len(params)>(1024 if remote else 100000):raise AtomError("SQL or parameter count bound")
            keep=[];vals=(Value*len(params))();total=0
            for i,x in enumerate(params):
                v=vals[i]
                if x is None:v.tag=0
                elif isinstance(x,(TimestampMicros,DateDays,TimeMicros,uuid.UUID,decimal.Decimal,JsonText)):
                    if not typed:raise AtomError("extended parameter requires typed SQL API")
                    if isinstance(x,TimestampMicros):
                        if not -62135596800000000<=x<=253402300799999999:raise AtomError("timestamp out of range")
                        v.tag=11;v.integer=x
                    elif isinstance(x,DateDays):
                        if not -719162<=x<=2932896:raise AtomError("date out of range")
                        v.tag=9;v.integer=x
                    elif isinstance(x,TimeMicros):
                        if not 0<=x<86400000000:raise AtomError("time out of range")
                        v.tag=10;v.unsigned_value=x
                    else:
                        if isinstance(x,uuid.UUID):v.tag=7;b=x.bytes
                        elif isinstance(x,decimal.Decimal):v.tag=8;b=_decimal_bytes(x)
                        else:v.tag=12;b=x.encode("utf-8")
                        total+=len(b)
                        if len(b)>16*1024*1024 or total>32*1024*1024:raise AtomError("parameter byte bound")
                        buf=c.create_string_buffer(b);keep.append(buf);v.bytes=c.cast(buf,c.c_void_p).value;v.len=len(b)
                elif isinstance(x,Unsigned):
                    if not 0<=x<2**64:raise AtomError("unsigned overflow")
                    v.tag=2;v.unsigned_value=x
                elif isinstance(x,bool):v.tag=4;v.unsigned_value=int(x)
                elif isinstance(x,int):
                    if not -(2**63)<=x<2**63:raise AtomError("integer overflow")
                    v.tag=1;v.integer=x
                elif isinstance(x,float):
                    if not math.isfinite(x):raise AtomError("nonfinite parameter")
                    v.tag=3;v.real=x
                elif isinstance(x,(str,bytes)):
                    b=x.encode("utf-8") if isinstance(x,str) else x;v.tag=5 if isinstance(x,str) else 6
                    total+=len(b)
                    if len(b)>16*1024*1024 or total>32*1024*1024:raise AtomError("parameter byte bound")
                    buf=c.create_string_buffer(b);keep.append(buf);v.bytes=c.cast(buf,c.c_void_p).value;v.len=len(b)
                else:raise AtomError(f"unsupported Python value: {type(x)}")
            errors=[]
            def receive(_user,event):
                try:
                    e=event.contents
                    if e.kind==2 and on_row is not None:
                        if on_row(_decode_row(e,typed)) is False:return 1
                    return 0
                except BaseException as e:errors.append(e);return 1
            cb=Callback(receive)
            status=fn(self.handle,s,len(s),vals,len(vals),*extra,cb,None)
            if errors:
                if remote and status:
                    try:self._check(status)
                    except AtomError as e:raise e from errors[0]
                raise errors[0]
            self._check(status)
        finally:self._mutex.release()
    def query(self,sql,params=(),*,limit=1000,max_bytes=16*1024*1024):
        if not 1<=limit<=10000 or not 128<=max_bytes<=16*1024*1024:raise AtomError("query result bound")
        out=[];size=0
        def collect(row):
            nonlocal size
            size+=sum(len(x.encode("utf-8")) if isinstance(x,str) else len(x) if isinstance(x,bytes) else 16 for x in row)
            if len(out)>=limit or size>max_bytes:raise AtomError("result exceeds bound; use each() to stream")
            out.append(row)
        self.each(sql,params,collect,max_rows=limit,max_bytes=max_bytes)
        return out

class PqOwnerKeyPair:
    """Explicit owner credential. Caller owns mutable private bytes; close()
    overwrites them. Store private backups only under independent protection.
    A source-built pq-identity native library is required."""
    def __init__(self,public_key,private_key):
        if not isinstance(public_key,bytes) or len(public_key)!=1184 or not isinstance(private_key,bytearray) or len(private_key)!=2400:
            raise AtomError("expected 1184-byte public and mutable 2400-byte private owner key")
        self.public_key=public_key;self.private_key=private_key
    @classmethod
    def generate(cls,library=None):
        native=_Handle();native._init(library);L=native.lib
        try:cap=L.atomdb_pq_owner_capability
        except AttributeError:raise AtomError("native SDK lacks PQ owner capability")
        cap.restype=c.c_uint32
        if not cap()&2:raise AtomError("mandatory PQ owner capability unavailable")
        fn=L.atomdb_pq_owner_keypair
        fn.argtypes=[c.c_void_p,c.c_size_t,c.c_void_p,c.c_size_t];fn.restype=c.c_int32
        public=bytearray(1184);private=bytearray(2400)
        pubbuf=(c.c_ubyte*1184).from_buffer(public);privbuf=(c.c_ubyte*2400).from_buffer(private)
        try:native._check(fn(pubbuf,1184,privbuf,2400))
        except BaseException:
            private[:]=b"\0"*len(private);raise
        return cls(bytes(public),private)
    def close(self):
        self.private_key[:]=b"\0"*len(self.private_key)
    def __enter__(self):return self
    def __exit__(self,*_):self.close()

class Database(_Handle):
    @staticmethod
    def pq_compression_capability(library=None):
        native=_Handle();native._init(library)
        try:cap=native.lib.atomdb_pq_compression_capability
        except AttributeError:return 0
        cap.argtypes=[];cap.restype=c.c_uint32
        return int(cap())
    def __init__(self,library,path,*,create=False,password=None,key=None,journaled=False):
        self._init(library);L=self.lib
        L.atomdb_open.argtypes=[c.c_char_p,c.c_size_t,c.c_uint32,c.c_uint32,c.c_char_p,c.c_size_t,c.c_char_p,c.c_size_t,c.POINTER(c.c_uint64)];L.atomdb_open.restype=c.c_int32
        self._bind_local_sql(L)
        p=str(Path(path).resolve()).encode("utf-8");pw=password or b"";k=key or b""
        if key is not None and (not password or len(k)!=32):raise AtomError("key file requires password and exact 32 bytes")
        flags=2|int(create)|(4 if password is not None else 0)|(8 if journaled else 0)
        if journaled and password is None:raise AtomError("journaled mode requires encryption")
        if password is not None and not pw:raise AtomError("empty encrypted database password")
        self._check(L.atomdb_open(p,len(p),flags,0,pw,len(pw),k,len(k),c.byref(self.handle)))
    @classmethod
    def create_pq_only(cls,library,path,owner_public,*,page_size=4096,compression=False):
        if not isinstance(owner_public,bytes) or len(owner_public)!=1184:raise AtomError("invalid owner public key")
        db=cls.__new__(cls);db._init(library);db._bind_local_sql(db.lib)
        try:fn=db.lib.atomdb_pq_only_create
        except AttributeError:raise AtomError("native SDK lacks mandatory PQ-only create")
        fn.argtypes=[c.c_char_p,c.c_size_t,c.c_uint32,c.c_uint32,c.c_char_p,c.c_size_t,c.POINTER(c.c_uint64)];fn.restype=c.c_int32
        p=str(Path(path).resolve()).encode("utf-8")
        if not isinstance(compression,bool):raise AtomError("compression must be Boolean")
        if compression:
            try:cap=db.lib.atomdb_pq_compression_capability
            except AttributeError:raise AtomError("native SDK lacks adaptive relational compression")
            cap.argtypes=[];cap.restype=c.c_uint32
            if cap()!=1:raise AtomError("adaptive relational compression unavailable")
        db._check(fn(p,len(p),2 if compression else 1,page_size,owner_public,len(owner_public),c.byref(db.handle)))
        return db
    @classmethod
    def open_pq_only(cls,library,path,owner,anchor):
        if not isinstance(owner,PqOwnerKeyPair) or not isinstance(anchor,bytes) or len(anchor)!=112:
            raise AtomError("owner keypair and independently trusted 112-byte anchor required")
        db=cls.__new__(cls);db._init(library);db._bind_local_sql(db.lib)
        try:fn=db.lib.atomdb_pq_only_open_anchored
        except AttributeError:raise AtomError("native SDK lacks mandatory PQ-only open")
        fn.argtypes=[c.c_char_p,c.c_size_t,c.c_uint32,c.c_char_p,c.c_size_t,c.c_void_p,c.c_size_t,c.c_char_p,c.c_size_t,c.POINTER(c.c_uint64)];fn.restype=c.c_int32
        p=str(Path(path).resolve()).encode("utf-8");private=(c.c_ubyte*2400).from_buffer(owner.private_key)
        db._check(fn(p,len(p),1,owner.public_key,1184,private,2400,anchor,112,c.byref(db.handle)))
        return db
    def capture_rollback_anchor(self):
        """Retain exact returned bytes in independent trusted storage."""
        try:fn=self.lib.atomdb_capture_rollback_anchor
        except AttributeError:raise AtomError("native SDK lacks rollback anchor export")
        fn.argtypes=[c.c_uint64,c.c_void_p,c.c_size_t];fn.restype=c.c_int32
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            buf=(c.c_ubyte*112)();self._check(fn(self.handle,buf,112));return bytes(buf)
        finally:self._mutex.release()
    def fresh_pq_copy(self,destination,owner):
        """Verified fresh-DEK PQ-only destination; source remains unchanged."""
        if not isinstance(owner,PqOwnerKeyPair):raise AtomError("new owner keypair required")
        try:fn=self.lib.atomdb_pq_fresh_copy
        except AttributeError:raise AtomError("native SDK lacks fresh PQ copy")
        fn.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.c_char_p,c.c_size_t,c.c_void_p,c.c_size_t,c.c_void_p,c.c_size_t];fn.restype=c.c_int32
        p=str(Path(destination).resolve()).encode("utf-8");private=(c.c_ubyte*2400).from_buffer(owner.private_key)
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            a=(c.c_ubyte*112)();self._check(fn(self.handle,p,len(p),owner.public_key,1184,private,2400,a,112));return bytes(a)
        finally:self._mutex.release()
    def rotate_pq_owner(self,owner_public):
        """Rewrap owner access, not DEK rotation; capture new anchor after success."""
        if not isinstance(owner_public,bytes) or len(owner_public)!=1184:raise AtomError("invalid owner public key")
        try:fn=self.lib.atomdb_pq_only_rotate
        except AttributeError:raise AtomError("native SDK lacks PQ owner rotation")
        fn.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.POINTER(c.c_uint64)];fn.restype=c.c_int32
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            generation=c.c_uint64();self._check(fn(self.handle,owner_public,1184,c.byref(generation)));return generation.value
        finally:self._mutex.release()
    @staticmethod
    def _bind_local_sql(L):
        L.atomdb_check.argtypes=[c.c_uint64,c.POINTER(c.c_uint64),c.POINTER(c.c_uint64)];L.atomdb_check.restype=c.c_int32
        L.atomdb_sql.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.POINTER(Value),c.c_size_t,Callback,c.c_void_p];L.atomdb_sql.restype=c.c_int32
        L.atomdb_sql_read_only.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.POINTER(Value),c.c_size_t,c.c_uint64,Callback,c.c_void_p];L.atomdb_sql_read_only.restype=c.c_int32
        if hasattr(L,"atomdb_relational_get"):
            L.atomdb_relational_get.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.c_uint64,c.c_uint64,Callback,c.c_void_p];L.atomdb_relational_get.restype=c.c_int32
    def check(self):
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            a,b=c.c_uint64(),c.c_uint64();self._check(self.lib.atomdb_check(self.handle,c.byref(a),c.byref(b)));return a.value,b.value
        finally:self._mutex.release()
    def native_generation(self):
        """Actual committed native header generation; not a logical WAL LSN."""
        try:fn=self.lib.atomdb_relational_generation
        except AttributeError:raise AtomError("native SDK lacks committed generation API")
        fn.argtypes=[c.c_uint64,c.POINTER(c.c_uint64)];fn.restype=c.c_int32
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            generation=c.c_uint64();self._check(fn(self.handle,c.byref(generation)));return generation.value
        finally:self._mutex.release()
    def get(self,table,id,*,typed=False):
        """Read one local row by primary key; missing row returns None."""
        if not isinstance(table,str):raise AtomError("invalid table name")
        t=table.encode("utf-8")
        if not 0<len(t)<=63:raise AtomError("invalid table name")
        if isinstance(id,bool) or not isinstance(id,int) or not 0<=id<2**64:
            raise AtomError("primary key out of range")
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            try:fn=self.lib.atomdb_relational_get
            except AttributeError:raise AtomError("native SDK lacks direct relational lookup; update native library")
            result=[];errors=[]
            def receive(_user,event):
                try:
                    e=event.contents
                    if e.kind!=2 or result:raise AtomError("invalid point lookup event")
                    result.append(_decode_row(e,typed));return 0
                except BaseException as e:errors.append(e);return 1
            cb=Callback(receive)
            status=fn(self.handle,t,len(t),id,FULL_MASK if typed else BASE_MASK,cb,None)
            if errors:raise errors[0]
            if status==1:return None
            self._check(status)
            if len(result)!=1:raise AtomError("missing native point lookup row")
            return result[0]
        finally:self._mutex.release()
    def configure_buffers(self,read_bytes,dirty_bytes):
        """Local exclusive DB cache/staging budgets in bytes, at most 64 MiB each."""
        if type(read_bytes) is not int or type(dirty_bytes) is not int or not 0<=read_bytes<=64*1024*1024 or not 1<=dirty_bytes<=64*1024*1024:
            raise AtomError("buffer budget out of range")
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            try:fn=self.lib.atomdb_configure_buffers
            except AttributeError:raise AtomError("native SDK lacks buffer configuration; update native library")
            fn.argtypes=[c.c_uint64,c.c_size_t,c.c_size_t];fn.restype=c.c_int32
            self._check(fn(self.handle,read_bytes,dirty_bytes))
        finally:self._mutex.release()
    def enable_page_reuse(self,*,bitmap_bytes=8*1024**2,free_page_limit=32768,refresh_growth_pages=1024):
        """Experimental opt-in, ordinary exclusive local relational DB only."""
        if type(bitmap_bytes) is not int or type(free_page_limit) is not int or type(refresh_growth_pages) is not int or not 2<=bitmap_bytes<=64*1024**2 or not 1<=free_page_limit<=262144 or not 1<=refresh_growth_pages<2**64:
            raise AtomError("reuse policy bounds")
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            try:fn=self.lib.atomdb_enable_relational_reuse
            except AttributeError:raise AtomError("native SDK lacks relational reuse; update native library")
            fn.argtypes=[c.c_uint64,c.c_size_t,c.c_size_t,c.c_uint64];fn.restype=c.c_int32
            self._check(fn(self.handle,bitmap_bytes,free_page_limit,refresh_growth_pages))
        finally:self._mutex.release()
    def reuse_stats(self):
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            try:fn=self.lib.atomdb_relational_reuse_stats
            except AttributeError:raise AtomError("native SDK lacks relational reuse; update native library")
            fn.argtypes=[c.c_uint64,c.POINTER(ReuseStats)];fn.restype=c.c_int32
            out=ReuseStats();self._check(fn(self.handle,c.byref(out)))
            return {key:getattr(out,key) for key,_ in out._fields_ if key!="reserved"}
        finally:self._mutex.release()
    def execute(self,sql,params=(),on_row=None):
        self._sql(sql,params,on_row,self.lib.atomdb_sql)
    def execute_atomic_batch(self,sql,params=(),on_row=None,*,typed=False):
        """Embedded-only native atomic batch with typed value bindings.

        Requires the new optional ABI symbol; never emulate a batch with
        separate transactions. Existing execute()/read-only unchanged.
        """
        try:fn=self.lib.atomdb_sql_batch_with_types
        except AttributeError:raise AtomError("native SDK lacks atomic batch; update native library")
        fn.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.POINTER(Value),c.c_size_t,c.c_uint64,Callback,c.c_void_p];fn.restype=c.c_int32
        self._sql(sql,params,on_row,fn,(FULL_MASK if typed else BASE_MASK,),typed=typed)
    def execute_typed(self,sql,params=(),on_row=None):
        """Opt into all native types; no implicit conversion of dates, money, or JSON."""
        try:fn=self.lib.atomdb_sql_with_types
        except AttributeError:raise AtomError("native SDK lacks extended typed SQL; update native library")
        fn.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.POINTER(Value),c.c_size_t,c.c_uint64,Callback,c.c_void_p];fn.restype=c.c_int32
        self._sql(sql,params,on_row,fn,(FULL_MASK,),typed=True)
    def each_typed(self,sql,params,on_row):
        self._sql(sql,params,on_row,self.lib.atomdb_sql_read_only,(FULL_MASK,),typed=True)
    def query_typed(self,sql,params=(),*,limit=1000,max_bytes=16*1024*1024):
        if not 1<=limit<=10000 or not 128<=max_bytes<=16*1024*1024:raise AtomError("query result bound")
        out=[];size=0
        def collect(row):
            nonlocal size
            size+=sum(len(x.encode("utf-8")) if isinstance(x,str) else len(x) if isinstance(x,bytes) else 32 for x in row)
            if len(out)>=limit or size>max_bytes:raise AtomError("result exceeds bound; use each_typed() to stream")
            out.append(row)
        self.each_typed(sql,params,collect)
        return out
    def bulk_insert_sorted(self,table,rows,*,typed=False):
        """Stream (unsigned_id, *column_values) in strictly ascending ID order.
        Only empty unindexed tables. Iterator error/cancellation rolls back.
        TimestampMicros is an explicit native timestamp, not an integer field.
        Pass typed=True for UUID, Decimal, DateDays, TimeMicros and JsonText.
        """
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            try:fn=self.lib.atomdb_bulk_insert_sorted
            except AttributeError:raise AtomError("native SDK lacks sorted bulk API; update native library")
            callback_type=c.CFUNCTYPE(c.c_int32,c.c_void_p,c.POINTER(c.c_uint64),c.POINTER(Value),c.c_size_t)
            fn.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.c_uint64,callback_type,c.c_void_p,c.POINTER(c.c_uint64)];fn.restype=c.c_int32
            iterator=iter(rows);errors=[];keep=[]
            def next_row(_,rid,slots,width):
                keep.clear()
                try:
                    try:row=next(iterator)
                    except StopIteration:return 1
                    if len(row)!=width+1:raise AtomError("bulk row width mismatch")
                    ident=row[0]
                    if type(ident) not in (int,Unsigned) or not 0<=ident<2**64:raise AtomError("invalid unsigned bulk row ID")
                    rid[0]=ident;total=0
                    for i,x in enumerate(row[1:]):
                        v=slots[i];v.reserved=0
                        if x is None:v.tag=0
                        elif isinstance(x,TimestampMicros):
                            if not -(2**63)<=x<2**63:raise AtomError("timestamp overflow")
                            v.tag=11;v.integer=x
                        elif isinstance(x,(DateDays,TimeMicros,uuid.UUID,decimal.Decimal,JsonText)):
                            if not typed:raise AtomError("extended bulk value requires typed=True")
                            if isinstance(x,DateDays):
                                if not -719162<=x<=2932896:raise AtomError("date out of range")
                                v.tag=9;v.integer=x
                            elif isinstance(x,TimeMicros):
                                if not 0<=x<86400000000:raise AtomError("time out of range")
                                v.tag=10;v.unsigned_value=x
                            else:
                                if isinstance(x,uuid.UUID):v.tag=7;b=x.bytes
                                elif isinstance(x,decimal.Decimal):v.tag=8;b=_decimal_bytes(x)
                                else:v.tag=12;b=x.encode("utf-8")
                                total+=len(b)
                                if total>16*1024*1024:raise AtomError("bulk row byte bound")
                                buf=c.create_string_buffer(b);keep.append(buf);v.bytes=c.cast(buf,c.c_void_p).value;v.len=len(b)
                        elif isinstance(x,Unsigned):
                            if not 0<=x<2**64:raise AtomError("unsigned overflow")
                            v.tag=2;v.unsigned_value=x
                        elif isinstance(x,bool):v.tag=4;v.unsigned_value=int(x)
                        elif isinstance(x,int):
                            if not -(2**63)<=x<2**63:raise AtomError("integer overflow")
                            v.tag=1;v.integer=x
                        elif isinstance(x,float):
                            if not math.isfinite(x):raise AtomError("nonfinite parameter")
                            v.tag=3;v.real=x
                        elif isinstance(x,(str,bytes)):
                            b=x.encode("utf-8") if isinstance(x,str) else x;v.tag=5 if isinstance(x,str) else 6
                            total+=len(b)
                            if total>16*1024*1024:raise AtomError("bulk row byte bound")
                            buf=c.create_string_buffer(b);keep.append(buf);v.bytes=c.cast(buf,c.c_void_p).value;v.len=len(b)
                        else:raise AtomError(f"unsupported bulk value type: {type(x)}")
                    return 0
                except BaseException as e:errors.append(e);return -1
            callback=callback_type(next_row);n=c.c_uint64();name=table.encode("utf-8")
            status=fn(self.handle,name,len(name),FULL_MASK if typed else BASE_MASK|(1<<11),callback,None,c.byref(n))
            if errors:raise errors[0]
            self._check(status);return n.value
        finally:self._mutex.release()
    def each(self,sql,params,on_row,*,max_rows=None,max_bytes=None):
        # Embedded streaming; caller may return False to cancel.
        self._sql(sql,params,on_row,self.lib.atomdb_sql_read_only,(BASE_MASK,))

class ManagedDatabase(Database):
    """Unix-only authenticated managed journaled database with fresh-DEK cutover."""
    def __init__(self,library,path,*,password,management_key,key=None,create=False,minimum_checkpoint=None,page_size=0):
        self._init(library);L=self.lib
        try:
            L.atomdb_managed_capability.restype=c.c_uint32
            if L.atomdb_managed_capability()!=1:raise AtomError("managed rotation not supported by this native platform")
            L.atomdb_managed_open.argtypes=[c.c_char_p,c.c_size_t,c.c_uint32,c.c_uint32]+[c.c_char_p,c.c_size_t]*4+[c.POINTER(c.c_uint64)];L.atomdb_managed_open.restype=c.c_int32
            L.atomdb_managed_checkpoint.argtypes=[c.c_uint64,c.POINTER(c.c_uint8),c.c_size_t];L.atomdb_managed_checkpoint.restype=c.c_int32
            L.atomdb_managed_rotate.argtypes=[c.c_uint64,c.c_uint64,c.c_char_p,c.c_size_t,c.c_char_p,c.c_size_t,c.POINTER(c.c_uint64)];L.atomdb_managed_rotate.restype=c.c_int32
            self._bind_local_sql(L)
        except AttributeError as e:raise AtomError("native library lacks managed DB capability") from e
        if not isinstance(password,bytes) or not password:raise AtomError("password must be nonempty bytes")
        if not isinstance(management_key,bytes) or len(management_key)!=32:raise AtomError("management key must be 32 bytes")
        k=key or b"";cp=minimum_checkpoint or b""
        if key is not None and len(k)!=32:raise AtomError("database key must be 32 bytes")
        if cp and (len(cp)!=24 or create):raise AtomError("invalid managed minimum checkpoint")
        p=str(Path(path).resolve()).encode("utf-8")
        self._check(L.atomdb_managed_open(p,len(p),int(create),page_size,password,len(password),k,len(k),management_key,len(management_key),cp,len(cp),c.byref(self.handle)))
    def checkpoint(self):
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            out=(c.c_uint8*24)();self._check(self.lib.atomdb_managed_checkpoint(self.handle,out,24));return bytes(out)
        finally:self._mutex.release()
    def rotate_data_key(self,expected_epoch,password,*,key=None):
        if not isinstance(password,bytes) or not password:raise AtomError("password must be nonempty bytes")
        if not 0<=expected_epoch<2**64:raise AtomError("invalid expected managed epoch")
        k=key or b""
        if key is not None and len(k)!=32:raise AtomError("database key must be 32 bytes")
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            out=c.c_uint64()
            self._check(self.lib.atomdb_managed_rotate(self.handle,expected_epoch,password,len(password),k,len(k),c.byref(out)))
            return out.value
        finally:self._mutex.release()

class RemoteDatabase(_Handle):
    """Verified TLS native remote SQL; no private key goes over the network."""
    def __init__(self,library,address,hostname,ca_file,username,password,*,db_identity=None,private_key_der=None,require_pq=True,require_pq_cert=False,timeout_ms=10000):
        self._init(library);L=self.lib
        try:
            L.atomdb_remote_capability.restype=c.c_uint32
            cap=L.atomdb_remote_capability()
            if cap==0 or ((require_pq or require_pq_cert) and cap!=2):raise AtomError("matching strict hybrid TLS native library required")
            # Explicit strict certificates require the separate ABI symbol;
            # absence of support never selects the weaker legacy operation.
            open_fn=L.atomdb_remote_open_pq_cert if require_pq_cert else L.atomdb_remote_open
            open_fn.argtypes=[c.c_char_p,c.c_size_t]*7+[c.c_uint32,c.POINTER(c.c_uint64)];open_fn.restype=c.c_int32
            proto=[c.c_uint64,c.c_char_p,c.c_size_t,c.POINTER(Value),c.c_size_t,c.c_uint64,c.c_uint32,c.c_uint32,Callback,c.c_void_p]
            L.atomdb_remote_sql.argtypes=proto;L.atomdb_remote_sql.restype=c.c_int32
            L.atomdb_remote_query.argtypes=proto;L.atomdb_remote_query.restype=c.c_int32
        except AttributeError as e:raise AtomError("native library has no remote SDK capability") from e
        if isinstance(db_identity,str):db_identity=bytes.fromhex(db_identity)
        ident=db_identity or b"";der=private_key_der or b""
        if bool(ident)!=bool(der) or ident and len(ident)!=16:raise AtomError("DB identity and private key both required for strict account key login")
        if not isinstance(password,bytes) or not password:raise AtomError("password must be nonempty bytes")
        parts=[address.encode("utf-8"),hostname.encode("utf-8"),str(Path(ca_file).resolve()).encode("utf-8"),username.encode("utf-8"),password,ident,der]
        args=[item for part in parts for item in (part,len(part))]
        self._check(open_fn(*args,timeout_ms,c.byref(self.handle)))
    def query(self,sql,params=(),*,limit=1000,max_bytes=4*1024*1024):
        return super().query(sql,params,limit=limit,max_bytes=max_bytes)
    def execute(self,sql,params=(),on_row=None,*,max_rows=1000,max_bytes=4*1024*1024):
        self._sql(sql,params,on_row,self.lib.atomdb_remote_sql,(BASE_MASK,max_rows,max_bytes),remote=True)
    def execute_batch(self,sql,params=(),on_row=None,*,max_rows=1000,max_bytes=4*1024*1024):
        """Execute one atomic remote batch. Events are provisional until success."""
        try:
            fn=self.lib.atomdb_remote_batch
        except AttributeError as e:
            raise AtomError("native library lacks atomic remote batch capability") from e
        fn.argtypes=self.lib.atomdb_remote_sql.argtypes;fn.restype=c.c_int32
        self._sql(sql,params,on_row,fn,(BASE_MASK,max_rows,max_bytes),remote=True)
    def each(self,sql,params,on_row,*,max_rows=1000,max_bytes=4*1024*1024):
        self._sql(sql,params,on_row,self.lib.atomdb_remote_query,(BASE_MASK,max_rows,max_bytes),remote=True)

    def _snapshot_symbol(self,name,query=False):
        try:
            cap=self.lib.atomdb_remote_snapshot_capability
            cap.restype=c.c_uint32
            if cap()!=1:raise AtomError("native library lacks remote snapshot capability")
            fn=getattr(self.lib,"atomdb_remote_snapshot_"+name)
        except AttributeError as e:raise AtomError("native library lacks remote snapshot capability") from e
        fn.argtypes=self.lib.atomdb_remote_sql.argtypes if query else [c.c_uint64]
        fn.restype=c.c_int32
        return fn
    def _snapshot_control(self,name):
        self._enter()
        try:
            if not self.handle.value:raise AtomError("closed handle")
            self._check(self._snapshot_symbol(name)(self.handle))
        finally:self._mutex.release()
    def begin_snapshot(self):
        """Capture a connection-scoped read snapshot. No writer lock is retained."""
        self._snapshot_control("begin")
    def rollback_snapshot(self):
        self._snapshot_control("rollback")
    def snapshot_each(self,sql,params,on_row,*,max_rows=1000,max_bytes=4*1024*1024):
        self._sql(sql,params,on_row,self._snapshot_symbol("query",True),(BASE_MASK,max_rows,max_bytes),remote=True)
    def snapshot_commit(self,sql,params=(),on_row=None,*,max_rows=1000,max_bytes=4*1024*1024):
        """Execute one final atomic batch if observed tables are unchanged.
        Returns False ONLY for a definitive conflict, never for uncertain I/O."""
        try:
            self._sql(sql,params,on_row,self._snapshot_symbol("commit",True),(BASE_MASK,max_rows,max_bytes),remote=True)
            return True
        except AtomError as e:
            if e.status==14:return False
            raise


def connect(path,*,library=None,**options):
    return Database(library,path,**options)
def connect_remote(address,hostname,ca_file,username,password,*,library=None,**options):
    return RemoteDatabase(library,address,hostname,ca_file,username,password,**options)

def connect_managed(path,*,library=None,**options):
    return ManagedDatabase(library,path,**options)
