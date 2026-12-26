using System.Runtime.InteropServices;
using System.Text;
namespace AtomDb;

public sealed class AtomDbException(int status,string message,Exception? inner=null):Exception($"ATOM DB {status}: {message}",inner) { public int Status {get;}=status; }
public sealed record Event(uint Kind,object?[] Values,ulong Affected);
public sealed record RemoteOptions(string Address,string Hostname,string CaFile,string Username,byte[] Password,byte[]? DatabaseIdentity=null,byte[]? PrivateKeyDer=null,bool AllowClassicalTls=false,uint TimeoutMs=10000);

internal static unsafe class Native {
    private const string Lib="atomdb";
    static Native(){
        NativeLibrary.SetDllImportResolver(typeof(Native).Assembly,(name,ass,path)=>{
            var p=Environment.GetEnvironmentVariable("ATOMDB_NATIVE_LIBRARY");
            return name==Lib&&!string.IsNullOrEmpty(p)?NativeLibrary.Load(Path.GetFullPath(p)):IntPtr.Zero;
        });
    }
    [StructLayout(LayoutKind.Sequential)] internal struct Value {public uint Tag,Reserved;public long Integer;public ulong Unsigned;public double Real;public byte* Bytes;public nuint Len;}
    [StructLayout(LayoutKind.Sequential)] internal struct NativeEvent {public uint Kind,Reserved;public Value* Values;public nuint Count;public ulong Affected;}
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] internal delegate int Callback(IntPtr user,NativeEvent* value);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern uint atomdb_abi_version();
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern nuint atomdb_last_error(byte* output,nuint capacity);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern int atomdb_open(byte* path,nuint pathLen,uint flags,uint pageSize,byte* pw,nuint pwLen,byte* key,nuint keyLen,out ulong handle);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern int atomdb_close(ulong h);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern int atomdb_check(ulong h,out ulong tables,out ulong records);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern int atomdb_sql(ulong h,byte* sql,nuint len,Value* parameters,nuint count,Callback? cb,IntPtr user);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern int atomdb_sql_read_only(ulong h,byte* sql,nuint len,Value* parameters,nuint count,ulong mask,Callback? cb,IntPtr user);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern uint atomdb_remote_capability();
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern int atomdb_remote_open(byte* address,nuint addressLen,byte* host,nuint hostLen,byte* ca,nuint caLen,byte* user,nuint userLen,byte* pw,nuint pwLen,byte* id,nuint idLen,byte* der,nuint derLen,uint timeout,out ulong h);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern int atomdb_remote_sql(ulong h,byte* sql,nuint len,Value* parameters,nuint count,ulong mask,uint rows,uint bytes,Callback? cb,IntPtr user);
    [DllImport(Lib,CallingConvention=CallingConvention.Cdecl)] internal static extern int atomdb_remote_query(ulong h,byte* sql,nuint len,Value* parameters,nuint count,ulong mask,uint rows,uint bytes,Callback? cb,IntPtr user);
    internal static void CheckAbi(){if(atomdb_abi_version()!=1)throw new AtomDbException(2,"unsupported native ABI");}
    internal static void Check(int status,Exception? inner=null){
        if(status==0)return;
        int n=(int)Math.Min((ulong)atomdb_last_error(null,0),65536UL);var buffer=new byte[Math.Max(1,n)];
        fixed(byte* p=buffer)atomdb_last_error(p,(nuint)buffer.Length);
        int end=Array.IndexOf(buffer,(byte)0);if(end<0)end=buffer.Length;
        throw new AtomDbException(status,Encoding.UTF8.GetString(buffer,0,end),inner);
    }
}
public sealed unsafe class Database:IDisposable {
    private ulong handle;
    private readonly bool remote;
    private int busy;
    private Database(ulong h,bool remote=false){handle=h;this.remote=remote;}
    public static Database Open(string path,bool create=false,byte[]? password=null,byte[]? key=null,bool journaled=false){
        Native.CheckAbi();var file=Encoding.UTF8.GetBytes(Path.GetFullPath(path));var pw=password??[];var k=key??[];
        if((password!=null&&pw.Length==0)||pw.Length>1024||(key!=null&&(k.Length!=32||pw.Length==0))||(journaled&&pw.Length==0))throw new ArgumentException("invalid encryption credentials");
        uint flags=2|(create?1u:0)|(password!=null?4u:0)|(journaled?8u:0);
        fixed(byte* p=file)fixed(byte* pp=pw)fixed(byte* kp=k){Native.Check(Native.atomdb_open(p,(nuint)file.Length,flags,0,pp,(nuint)pw.Length,kp,(nuint)k.Length,out ulong h));return new Database(h);}
    }
    public static Database ConnectRemote(RemoteOptions o){
        Native.CheckAbi();uint cap=Native.atomdb_remote_capability();
        if(cap==0||(!o.AllowClassicalTls&&cap!=2))throw new AtomDbException(2,"strict hybrid TLS native library required");
        var addr=Encoding.UTF8.GetBytes(o.Address);var host=Encoding.UTF8.GetBytes(o.Hostname);var ca=Encoding.UTF8.GetBytes(Path.GetFullPath(o.CaFile));var user=Encoding.UTF8.GetBytes(o.Username);
        var id=o.DatabaseIdentity??[];var der=o.PrivateKeyDer??[];
        if(o.Password.Length==0||o.Password.Length>1024||(id.Length>0)!=(der.Length>0)||(id.Length>0&&id.Length!=16)||der.Length>16384)throw new ArgumentException("invalid remote credentials");
        fixed(byte* a=addr)fixed(byte* b=host)fixed(byte* c=ca)fixed(byte* u=user)fixed(byte* p=o.Password)fixed(byte* i=id)fixed(byte* d=der){
            Native.Check(Native.atomdb_remote_open(a,(nuint)addr.Length,b,(nuint)host.Length,c,(nuint)ca.Length,u,(nuint)user.Length,p,(nuint)o.Password.Length,i,(nuint)id.Length,d,(nuint)der.Length,o.TimeoutMs,out ulong h));return new Database(h,true);
        }
    }
    private void Enter(){if(Interlocked.CompareExchange(ref busy,1,0)!=0)throw new AtomDbException(6,"database busy");if(handle==0){Volatile.Write(ref busy,0);throw new ObjectDisposedException(nameof(Database));}}
    private void Exit()=>Volatile.Write(ref busy,0);
    public void Dispose(){
        if(Interlocked.CompareExchange(ref busy,1,0)!=0)throw new AtomDbException(6,"database busy");
        try{if(handle!=0){Native.Check(Native.atomdb_close(handle));handle=0;}GC.SuppressFinalize(this);}finally{Exit();}
    }
    ~Database(){if(handle!=0){try{Native.atomdb_close(handle);}catch{}}}
    public (ulong Tables,ulong Records) Check(){
        Enter();try{Native.Check(Native.atomdb_check(handle,out var tables,out var records));return(tables,records);}finally{Exit();}
    }
    public void Execute(string sql,object?[]? parameters=null,Func<Event,bool>? visit=null,uint maxRows=1000,uint maxBytes=4*1024*1024)=>Run(sql,parameters,visit,false,maxRows,maxBytes);
    public void Each(string sql,object?[]? parameters,Func<Event,bool> visit,uint maxRows=1000,uint maxBytes=4*1024*1024)=>Run(sql,parameters,visit,true,maxRows,maxBytes);
    public IReadOnlyList<object?[]> Query(string sql,object?[]? parameters=null,uint limit=1000){
        if(limit<1||limit>10000)throw new ArgumentOutOfRangeException(nameof(limit));
        var rows=new List<object?[]>();long bytes=0;
        Each(sql,parameters,e=>{if(e.Kind==2){foreach(var v in e.Values)bytes+=v switch{string s=>Encoding.UTF8.GetByteCount(s),byte[] b=>b.Length,_=>16};if(rows.Count>=limit||bytes>16*1024*1024)throw new AtomDbException(13,"result bound exceeded; use Each");rows.Add(e.Values);}return true;},limit,4*1024*1024);return rows;
    }
    private void Run(string sql,object?[]? parameters,Func<Event,bool>? visit,bool readonlyQuery,uint maxRows,uint maxBytes){
        Enter();var pins=new List<GCHandle>();
        try{
            var text=Encoding.UTF8.GetBytes(sql);var ps=parameters??[];
            if(text.Length==0||text.Length>1024*1024||ps.Length>(remote?1024:100000))throw new ArgumentException("SQL or parameter count bound");
            if(maxRows<1||maxRows>10000||maxBytes<128||maxBytes>16*1024*1024)throw new ArgumentException("result budget");
            var values=new Native.Value[ps.Length];long total=0;
            for(int n=0;n<ps.Length;n++){
                ref var v=ref values[n];var x=ps[n];byte[]? b=null;
                switch(x){
                    case null:v.Tag=0;break;
                    case int y:v.Tag=1;v.Integer=y;break;
                    case long y:v.Tag=1;v.Integer=y;break;
                    case uint y:v.Tag=2;v.Unsigned=y;break;
                    case ulong y:v.Tag=2;v.Unsigned=y;break;
                    case double y when double.IsFinite(y):v.Tag=3;v.Real=y;break;
                    case bool y:v.Tag=4;v.Unsigned=y?1UL:0UL;break;
                    case string y:v.Tag=5;b=Encoding.UTF8.GetBytes(y);break;
                    case byte[] y:v.Tag=6;b=y;break;
                    default:throw new ArgumentException("unsupported parameter type");
                }
                if(b!=null){total+=b.Length;if(b.Length>16*1024*1024||total>32*1024*1024)throw new ArgumentException("bind bytes over limit");var pin=GCHandle.Alloc(b,GCHandleType.Pinned);pins.Add(pin);v.Bytes=(byte*)pin.AddrOfPinnedObject();v.Len=(nuint)b.Length;}
            }
            Exception? callbackError=null;
            Native.Callback? cb=visit==null?null:(user,eventPtr)=>{
                try{
                    if(eventPtr==null||eventPtr->Count>1024)throw new AtomDbException(2,"invalid native event");
                    if(eventPtr->Kind==4)return 0;
                    var result=new object?[(int)eventPtr->Count];
                    for(int i=0;i<result.Length;i++){
                        var v=eventPtr->Values[i];
                        if(v.Len>16*1024*1024)throw new AtomDbException(2,"native result byte bound");
                        result[i]=v.Tag switch{0=>null,1=>v.Integer,2=>v.Unsigned,3=>v.Real,4=>v.Unsigned!=0,5=>Encoding.UTF8.GetString(new ReadOnlySpan<byte>(v.Bytes,(int)v.Len)),6=>new ReadOnlySpan<byte>(v.Bytes,(int)v.Len).ToArray(),_=>throw new AtomDbException(2,"unsupported native result tag")};
                    }
                    return visit(new Event(eventPtr->Kind,result,eventPtr->Affected))?0:1;
                }catch(Exception ex){callbackError=ex;return 1;}
            };
            int rc;
            fixed(byte* s=text)fixed(Native.Value* p=values){
                rc=remote?(readonlyQuery?Native.atomdb_remote_query(handle,s,(nuint)text.Length,p,(nuint)values.Length,127,maxRows,maxBytes,cb,IntPtr.Zero):Native.atomdb_remote_sql(handle,s,(nuint)text.Length,p,(nuint)values.Length,127,maxRows,maxBytes,cb,IntPtr.Zero)):(readonlyQuery?Native.atomdb_sql_read_only(handle,s,(nuint)text.Length,p,(nuint)values.Length,127,cb,IntPtr.Zero):Native.atomdb_sql(handle,s,(nuint)text.Length,p,(nuint)values.Length,cb,IntPtr.Zero));
            }
            GC.KeepAlive(cb);Native.Check(rc,callbackError);
        }finally{foreach(var pin in pins)pin.Free();Exit();}
    }
}
