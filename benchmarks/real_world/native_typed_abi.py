"""Generic local typed C ABI helper for public workload benchmarks."""
import os,sys,time,json,math,struct,hashlib,datetime,decimal,uuid,re,ctypes as ct
from dataclasses import dataclass
from pathlib import Path
sys.path.insert(0,os.environ["ATOMDB_PYTHON_SDK"])
from atomdb import Database,Value,Event,Callback,AtomError
MASK=0x1fff;MAX_BIND=12*1024*1024;MAX_ROW=16*1024*1024-16384
EPOCH=datetime.date(1970,1,1)
@dataclass(frozen=True)
class V:
    tag:int
    v:object=None
    def length(self):return len(self.v) if isinstance(self.v,bytes) else 8
def ident(x):
    if not re.fullmatch(r'[a-z_][a-z0-9_]{0,62}',x):raise ValueError("unsupported SQL identifier")
    return x
def text(x,tag=5):return V(tag,x.encode('utf-8') if isinstance(x,str) else x)
def days(v):return (v-EPOCH).days
def micros(v):
    if v.tzinfo is not None:v=v.astimezone(datetime.timezone.utc).replace(tzinfo=None)
    delta=v-datetime.datetime(1970,1,1);return delta.days*86400000000+delta.seconds*1000000+delta.microseconds
def time_micros(v):return (v.hour*3600+v.minute*60+v.second)*1000000+v.microsecond
def canonical_decimal(value):
    s,d,e=value.as_tuple()
    if not value.is_finite() or not isinstance(e,int):raise ValueError('nonfinite decimal')
    n=int(''.join(map(str,d)) or '0')
    if e>=0:scale=0;n*=10**e
    else:scale=-e
    while n and scale and n%10==0:n//=10;scale-=1
    if n==0:scale=0
    if scale>38 or n>=10**38:raise ValueError('decimal range')
    if s:n=-n
    return n.to_bytes(16,'little',signed=True)+bytes([scale])
def make_value(x,ty):
    if x is None:return V(0)
    if ty=='UNSIGNED':return V(2,int(x))
    if ty=='INTEGER':return V(1,int(x))
    if ty=='BOOLEAN':return V(4,int(x))
    if ty=='REAL':
        v=float(x)
        if not math.isfinite(v):raise ValueError('nonfinite')
        return V(3,v)
    if ty=='TEXT':return text(x)
    if ty=='BLOB':return V(6,bytes(x))
    if ty=='JSON':return text(x,12)
    if ty=='UUID':return V(7,x.bytes)
    if ty=='DATE':return V(9,days(x))
    if ty=='TIME':return V(10,time_micros(x))
    if ty=='TIMESTAMP':return V(11,micros(x))
    if ty=='DECIMAL':return V(8,canonical_decimal(x))
    raise ValueError('unknown type')
class Native:
    def __init__(self,path,password,create):
        self.db=Database(None,path,create=create,password=password)
        self.lib=self.db.lib
        fn=self.lib.atomdb_sql_with_types
        fn.argtypes=[ct.c_uint64,ct.c_char_p,ct.c_size_t,ct.POINTER(Value),ct.c_size_t,ct.c_uint64,Callback,ct.c_void_p];fn.restype=ct.c_int32
        self.fn=fn
    def close(self):self.db.close()
    def run(self,s,params=(),on_row=None):
        b=s.encode('utf8');a=(Value*len(params))();keep=[]
        for i,x in enumerate(params):
            v=a[i];v.tag=x.tag
            if x.tag in (1,9,11):v.integer=x.v
            elif x.tag in (2,4,10):v.unsigned_value=x.v
            elif x.tag==3:v.real=x.v
            elif x.tag in (5,6,7,8,12):
                buf=ct.create_string_buffer(x.v);keep.append(buf);v.bytes=ct.cast(buf,ct.c_void_p).value;v.len=len(x.v)
        errors=[]
        def cb(_,event):
            try:
                e=event.contents
                if e.kind==2 and on_row:
                    row=[]
                    for i in range(e.count):
                        v=e.values[i]
                        if v.tag==0:x=V(0)
                        elif v.tag in (1,9,11):x=V(v.tag,v.integer)
                        elif v.tag in (2,4,10):x=V(v.tag,v.unsigned_value)
                        elif v.tag==3:x=V(3,v.real)
                        elif v.tag in (5,6,7,8,12):x=V(v.tag,ct.string_at(v.bytes,v.len) if v.len else b'')
                        else:raise ValueError('unexpected result type')
                        row.append(x)
                    on_row(tuple(row))
                return 0
            except BaseException as e:
                errors.append(e);return 1
        callback=Callback(cb)
        status=self.fn(self.db.handle,b,len(b),a,len(a),MASK,callback,None)
        if errors:raise errors[0]
        self.db._check(status)
    def check(self):return self.db.check()
def update_hash(h,row):
    for x in row:
        h.update(bytes((x.tag,)))
        if x.tag==0:b=b''
        elif x.tag in (1,9,11):b=int(x.v).to_bytes(8,'little',signed=True)
        elif x.tag in (2,4,10):b=int(x.v).to_bytes(8,'little')
        elif x.tag==3:b=struct.pack('<d',x.v)
        else:b=x.v
        h.update(len(b).to_bytes(8,'little'));h.update(b)
