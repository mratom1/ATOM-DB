using AtomDb;
using System.Text;
static void Assert(bool b){if(!b)throw new Exception("assertion failed");}
static void Reject(Action a){try{a();}catch(AtomDbException){return;}throw new Exception("operation erroneously permitted");}
static string Env(string n)=>Environment.GetEnvironmentVariable(n)??throw new Exception("missing "+n);
static byte[] FileEnv(string n)=>File.ReadAllBytes(Env(n));
if(args.Length>0&&args[0]=="remote"){
    var opts=new RemoteOptions(Env("ATOMDB_QA_ADDR"),"localhost",Env("ATOMDB_QA_CA"),"owner",FileEnv("ATOMDB_QA_OWNER_PW"),Convert.FromHexString(Env("ATOMDB_QA_ID")),FileEnv("ATOMDB_QA_OWNER_KEY"));
    using var owner=Database.ConnectRemote(opts);
    owner.Execute("INSERT INTO items VALUES(?,?)",[7UL,"C# မြန်မာ"]);
    Assert((string?)owner.Query("SELECT label FROM items WHERE id=?",[7UL])[0][0]=="C# မြန်မာ");
    Reject(()=>owner.Query("DELETE FROM items WHERE id=7"));
    using var reader=Database.ConnectRemote(opts with{Username="reader",Password=FileEnv("ATOMDB_QA_READER_PW"),PrivateKeyDer=FileEnv("ATOMDB_QA_READER_KEY")});
    Reject(()=>reader.Execute("DELETE FROM items WHERE id=7"));Reject(()=>reader.Query("SELECT label FROM secret"));
    Assert((string?)reader.Query("SELECT label FROM items WHERE id=?",[7UL])[0][0]=="C# မြန်မာ");
    Console.WriteLine("C# remote: strict TLS ML-DSA owner/reader, native SQL, read-only gate and ACL verified");
    return;
}
var temp=Directory.CreateTempSubdirectory("atomdb-dotnet-");
var file=Path.Combine(temp.FullName,"data.atomdb");var pw=Encoding.UTF8.GetBytes("fixture test password");
try{
    using(var d=Database.Open(file,create:true,password:pw,journaled:true)){
        d.Execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,word TEXT,n INTEGER,data BLOB)");
        d.Execute("INSERT INTO t VALUES(?,?,?,?)",[ulong.MaxValue,"မြန်မာ😀",7L,new byte[]{0,255}]);
        d.Execute("BEGIN; SAVEPOINT p; UPDATE t SET n=99 WHERE id=18446744073709551615; ROLLBACK TO p; UPDATE t SET n=8 WHERE id=18446744073709551615; COMMIT");
        var row=d.Query("SELECT word,n,data FROM t WHERE id=?",[ulong.MaxValue])[0];
        Assert((string?)row[0]=="မြန်မာ😀"&&(long)row[1]! == 8L&&((byte[])row[2]!).SequenceEqual(new byte[]{0,255}));
        Reject(()=>d.Query("DELETE FROM t WHERE id=18446744073709551615"));
        Reject(()=>d.Execute("UPDATE t SET n=90 WHERE id=18446744073709551615",visit:e=>e.Kind!=3));
        Assert(d.Check()==(1UL,1UL));
    }
    Reject(()=>Database.Open(file,password:Encoding.UTF8.GetBytes("wrong password")));
    using(var d=Database.Open(file,password:pw)){
        Assert((long)d.Query("SELECT n FROM t")[0][0]! == 8L);
        d.Execute("DELETE FROM t WHERE id=?",[ulong.MaxValue]);Assert(d.Check()==(1UL,0UL));
    }
    Console.WriteLine("C# embedded: encrypted Unicode/blob CRUD, UINT64 max, savepoint, cancellation, read-only and reopen verified");
}finally{temp.Delete(true);}

if((Database.PqOwnerCapability()&2)!=0){
    var dir=Directory.CreateTempSubdirectory("atomdb-pq-dotnet-");
    try{
        var data=Path.Combine(dir.FullName,"pq.atomdb");
        using var first=PqOwnerKeyPair.Generate();
        using var second=PqOwnerKeyPair.Generate();
        byte[] anchor,newAnchor;
        using(var d=Environment.GetEnvironmentVariable("ATOMDB_REQUIRE_ADAPTIVE_COMPRESSION")=="1"?Database.CreatePqOnlyCompressed(data,first.PublicKey):Database.CreatePqOnly(data,first.PublicKey)){
            d.Execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,word TEXT)");
            ulong initial=d.NativeGeneration();
            d.ExecuteAtomicBatch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",[1UL,"မြန်မာ",2UL,"🔐"]);
            Assert(d.NativeGeneration()==initial+1);
            Reject(()=>d.ExecuteAtomicBatch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",[3UL,"new",1UL,"duplicate"]));
            Assert(d.NativeGeneration()==initial+1);
            anchor=d.CaptureRollbackAnchor();
        }
        Assert(Encoding.ASCII.GetString(File.ReadAllBytes(data),0,8)=="ATOMENC3");
        Reject(()=>Database.Open(data,password:Encoding.UTF8.GetBytes("wrong")));
        Reject(()=>Database.OpenPqOnly(data,second,anchor));
        using(var d=Database.OpenPqOnly(data,first,anchor)){
            Assert((string?)d.Query("SELECT word FROM t WHERE id=1")[0][0]=="မြန်မာ");
            Assert(d.RotatePqOwner(second.PublicKey)==1);
            newAnchor=d.CaptureRollbackAnchor();
        }
        Reject(()=>Database.OpenPqOnly(data,first,newAnchor));
        Reject(()=>Database.OpenPqOnly(data,second,anchor));
        using(var d=Database.OpenPqOnly(data,second,newAnchor)){
            Assert(d.Check()==(1UL,2UL));
            var copy=Path.Combine(dir.FullName,"fresh.atomdb");var before=d.CaptureRollbackAnchor();
            var a=d.FreshPqCopy(copy,first);Assert(d.CaptureRollbackAnchor().SequenceEqual(before));
            Reject(()=>d.FreshPqCopy(copy,first));
            using var reopened=Database.OpenPqOnly(copy,first,a);Assert(reopened.Check()==(1UL,2UL));
        }
        Console.WriteLine("C# native PQ-only create, atomic rollback, owner rotation and anchored reopen PASS");
    }finally{dir.Delete(true);}
}else if(Environment.GetEnvironmentVariable("ATOMDB_REQUIRE_PQ")=="1"){throw new Exception("PQ-only capability mandatory for this test");}
