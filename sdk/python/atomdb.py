"""Minimal synchronous embedded ATOM DB C ABI wrapper, no dependency on another DB."""
from __future__ import annotations
import ctypes as c
from pathlib import Path

class AtomError(RuntimeError): pass
class Unsigned(int): pass

class Value(c.Structure):
    _fields_=[("tag",c.c_uint32),("reserved",c.c_uint32),("integer",c.c_int64),
              ("unsigned_value",c.c_uint64),("real",c.c_double),("bytes",c.c_void_p),("len",c.c_size_t)]
class Event(c.Structure):
    _fields_=[("kind",c.c_uint32),("reserved",c.c_uint32),("values",c.POINTER(Value)),
              ("count",c.c_size_t),("affected",c.c_uint64)]
Callback=c.CFUNCTYPE(c.c_int32,c.c_void_p,c.POINTER(Event))

class Database:
    def __init__(self,library,path,*,create=False,password=None,key=None,journaled=False):
        self.lib=c.CDLL(str(Path(library).resolve()))
        L=self.lib
        L.atomdb_abi_version.restype=c.c_uint32
        if L.atomdb_abi_version()!=1: raise AtomError("unsupported ATOM DB ABI")
        L.atomdb_last_error.argtypes=[c.c_void_p,c.c_size_t];L.atomdb_last_error.restype=c.c_size_t
        L.atomdb_open.argtypes=[c.c_char_p,c.c_size_t,c.c_uint32,c.c_uint32,c.c_char_p,c.c_size_t,c.c_char_p,c.c_size_t,c.POINTER(c.c_uint64)]
        L.atomdb_open.restype=c.c_int32
        L.atomdb_close.argtypes=[c.c_uint64];L.atomdb_close.restype=c.c_int32
        L.atomdb_check.argtypes=[c.c_uint64,c.POINTER(c.c_uint64),c.POINTER(c.c_uint64)];L.atomdb_check.restype=c.c_int32
        L.atomdb_sql.argtypes=[c.c_uint64,c.c_char_p,c.c_size_t,c.POINTER(Value),c.c_size_t,Callback,c.c_void_p]
        L.atomdb_sql.restype=c.c_int32
        self.handle=c.c_uint64()
        p=str(Path(path).resolve()).encode("utf-8");pw=password or b""; k=key or b""
        if key is not None and (not password or len(k)!=32): raise AtomError("key file requires password and exact 32 bytes")
        flags=2|int(create)|(4 if password is not None else 0)|(8 if journaled else 0)
        if journaled and password is None:raise AtomError("journaled mode requires encryption")
        if password is not None and not pw: raise AtomError("empty encrypted database password")
        self._check(L.atomdb_open(p,len(p),flags,0,pw,len(pw),k,len(k),c.byref(self.handle)))
    def _check(self,status):
        if status:
            n=self.lib.atomdb_last_error(None,0)
            buf=c.create_string_buffer(min(max(n,1),65536))
            self.lib.atomdb_last_error(buf,len(buf))
            raise AtomError(f"ATOM DB error {status}: {buf.value.decode('utf-8','replace')}")
    def close(self):
        if self.handle.value:
            self._check(self.lib.atomdb_close(self.handle)); self.handle.value=0
    def __enter__(self):return self
    def __exit__(self,*_):self.close()
    def check(self):
        a,b=c.c_uint64(),c.c_uint64()
        self._check(self.lib.atomdb_check(self.handle,c.byref(a),c.byref(b)))
        return a.value,b.value
    def execute(self,sql,params=(),on_row=None):
        if not self.handle.value:raise AtomError("closed handle")
        keep=[]; vals=(Value*len(params))()
        for i,x in enumerate(params):
            v=vals[i]
            if x is None:v.tag=0
            elif isinstance(x,Unsigned):
                if not 0<=x<2**64:raise AtomError("unsigned overflow")
                v.tag=2;v.unsigned_value=x
            elif isinstance(x,bool):v.tag=4;v.unsigned_value=int(x)
            elif isinstance(x,int):
                if not -(2**63)<=x<2**63:raise AtomError("integer overflow")
                v.tag=1;v.integer=x
            elif isinstance(x,float):v.tag=3;v.real=x
            elif isinstance(x,(str,bytes)):
                b=x.encode("utf-8") if isinstance(x,str) else x;v.tag=5 if isinstance(x,str) else 6
                buf=c.create_string_buffer(b);keep.append(buf);v.bytes=c.cast(buf,c.c_void_p).value;v.len=len(b)
            else:raise AtomError(f"unsupported Python value: {type(x)}")
        errors=[]
        def receive(_user,event):
            try:
                e=event.contents
                if e.kind==2 and on_row is not None:
                    row=[]
                    for j in range(e.count):
                        v=e.values[j]
                        if v.tag==0:x=None
                        elif v.tag==1:x=v.integer
                        elif v.tag==2:x=Unsigned(v.unsigned_value)
                        elif v.tag==3:x=v.real
                        elif v.tag==4:x=bool(v.unsigned_value)
                        elif v.tag in (5,6):
                            x=c.string_at(v.bytes,v.len) if v.len else b""
                            if v.tag==5:x=x.decode("utf-8")
                        else:raise AtomError(f"unsupported result tag {v.tag}")
                        row.append(x)
                    on_row(tuple(row))
                return 0
            except BaseException as e:
                errors.append(e);return 1
        cb=Callback(receive);s=sql.encode("utf-8")
        status=self.lib.atomdb_sql(self.handle,s,len(s),vals,len(vals),cb,None)
        if errors:raise errors[0]
        self._check(status)
