#include <node_api.h>
#include "../../include/atomdb.h"
#include <algorithm>
#include <cmath>
#include <cstring>
#include <stdexcept>
#include <string>
#include <vector>
#include <memory>
#include <cstdint>

static void ok(napi_status s){if(s!=napi_ok)throw std::runtime_error("Node API operation failed");}
static napi_value undef(napi_env e){napi_value v;ok(napi_get_undefined(e,&v));return v;}
static napi_value str(napi_env e,const char*p,size_t n){napi_value v;ok(napi_create_string_utf8(e,p,n,&v));return v;}
static napi_value u64(napi_env e,uint64_t x){napi_value v;ok(napi_create_bigint_uint64(e,x,&v));return v;}
static void prop(napi_env e,napi_value o,const char*n,napi_value v){ok(napi_set_named_property(e,o,n,v));}
static std::vector<uint8_t> text(napi_env e,napi_value v,size_t max){
    size_t n=0,got=0;ok(napi_get_value_string_utf8(e,v,nullptr,0,&n));if(n>max)throw std::runtime_error("UTF-8 input exceeds bound");
    std::vector<uint8_t> b(n+1);ok(napi_get_value_string_utf8(e,v,reinterpret_cast<char*>(b.data()),b.size(),&got));if(n!=got)throw std::runtime_error("UTF-8 conversion failed");b.resize(n);return b;
}
static std::vector<uint8_t> bytes(napi_env e,napi_value v,size_t max){
    bool is_buffer=false;ok(napi_is_buffer(e,v,&is_buffer));if(!is_buffer)throw std::runtime_error("expected Buffer");
    void*p=nullptr;size_t n=0;ok(napi_get_buffer_info(e,v,&p,&n));if(n>max)throw std::runtime_error("Buffer exceeds bound");
    if(!n)return {};
    auto b=static_cast<uint8_t*>(p);return std::vector<uint8_t>(b,b+n);
}
struct Secret{std::vector<uint8_t> v;~Secret(){volatile uint8_t*p=v.data();for(size_t i=0;i<v.size();++i)p[i]=0;}};
static void native_ok(int32_t status){
    if(status==ATOMDB_OK)return;
    size_t n=std::min<size_t>(atomdb_last_error(nullptr,0),65536);
    std::vector<uint8_t>b(n?n:1);atomdb_last_error(b.data(),b.size());
    throw std::runtime_error("ATOM DB "+std::to_string(status)+": "+reinterpret_cast<const char*>(b.data()));
}
struct Db{atomdb_handle h=0;bool busy=false;bool remote=false;~Db(){if(h)atomdb_close(h);}};
struct Guard{Db*d;explicit Guard(Db*x):d(x){if(!d->h||d->busy)throw std::runtime_error("Database closed or busy");d->busy=true;}~Guard(){d->busy=false;}};
static Db* db(napi_env e,napi_value v){void*p=nullptr;ok(napi_get_value_external(e,v,&p));if(!p)throw std::runtime_error("invalid handle");return static_cast<Db*>(p);}
static void finalize(napi_env,void*p,void*){delete static_cast<Db*>(p);}
static napi_value error(napi_env e,const std::exception&ex){bool pending=false;napi_is_exception_pending(e,&pending);if(!pending)napi_throw_error(e,nullptr,ex.what());return nullptr;}
static napi_value open_db(napi_env e,napi_callback_info info){try{
    size_t n=4;napi_value a[4];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=4)throw std::runtime_error("open(path, flags, password, key)");
    auto p=text(e,a[0],32768);uint32_t flags;ok(napi_get_value_uint32(e,a[1],&flags));Secret pw{bytes(e,a[2],1024)},k{bytes(e,a[3],32)};
    if(atomdb_abi_version()!=1)throw std::runtime_error("ABI version mismatch");
    std::unique_ptr<Db>d(new Db);native_ok(atomdb_open(p.data(),p.size(),flags,0,pw.v.data(),pw.v.size(),k.v.data(),k.v.size(),&d->h));
    napi_value out;ok(napi_create_external(e,d.get(),finalize,nullptr,&out));d.release();return out;
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value remote_open(napi_env e,napi_callback_info info){try{
    size_t n=9;napi_value a[9];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=9)throw std::runtime_error("remoteOpen(address,hostname,ca,user,password,identity,der,timeout,allowClassical)");
    auto addr=text(e,a[0],128),host=text(e,a[1],253),ca=text(e,a[2],32768),user=text(e,a[3],64),id=bytes(e,a[5],16);
    Secret pw{bytes(e,a[4],1024)},der{bytes(e,a[6],16384)};uint32_t timeout;bool allow=false;
    ok(napi_get_value_uint32(e,a[7],&timeout));ok(napi_get_value_bool(e,a[8],&allow));
    uint32_t cap=atomdb_remote_capability();if(!cap||(!allow&&cap!=2))throw std::runtime_error("strict hybrid TLS native library required");
    std::unique_ptr<Db>d(new Db);d->remote=true;
    native_ok(atomdb_remote_open(addr.data(),addr.size(),host.data(),host.size(),ca.data(),ca.size(),user.data(),user.size(),pw.v.data(),pw.v.size(),id.data(),id.size(),der.v.data(),der.v.size(),timeout,&d->h));
    napi_value out;ok(napi_create_external(e,d.get(),finalize,nullptr,&out));d.release();return out;
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value close_db(napi_env e,napi_callback_info info){try{
    size_t n=1;napi_value a[1];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=1)throw std::runtime_error("close(handle)");
    Db*d=db(e,a[0]);if(d->busy)throw std::runtime_error("Database busy");if(d->h){native_ok(atomdb_close(d->h));d->h=0;}return undef(e);
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value check_db(napi_env e,napi_callback_info info){try{
    size_t n=1;napi_value a[1];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=1)throw std::runtime_error("check(handle)");
    Db*d=db(e,a[0]);Guard g(d);uint64_t t=0,r=0;native_ok(atomdb_check(d->h,&t,&r));napi_value out;ok(napi_create_object(e,&out));prop(e,out,"tables",u64(e,t));prop(e,out,"records",u64(e,r));return out;
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value generation_db(napi_env e,napi_callback_info info){try{
    size_t n=1;napi_value a[1];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=1)throw std::runtime_error("generation(handle)");
    Db*d=db(e,a[0]);Guard g(d);uint64_t value=0;native_ok(atomdb_relational_generation(d->h,&value));return u64(e,value);
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value pq_capability(napi_env e,napi_callback_info){try{napi_value out;ok(napi_create_uint32(e,atomdb_pq_owner_capability(),&out));return out;}catch(const std::exception&ex){return error(e,ex);}}
static napi_value pq_generate(napi_env e,napi_callback_info){try{
    if(!(atomdb_pq_owner_capability()&2))throw std::runtime_error("mandatory PQ owner capability unavailable");
    napi_value out,pub,priv;void *p=nullptr,*k=nullptr;ok(napi_create_object(e,&out));
    ok(napi_create_buffer(e,ATOMDB_PQ_PUBLIC_KEY_BYTES,&p,&pub));ok(napi_create_buffer(e,ATOMDB_PQ_PRIVATE_KEY_BYTES,&k,&priv));
    const int32_t status=atomdb_pq_owner_keypair(static_cast<uint8_t*>(p),ATOMDB_PQ_PUBLIC_KEY_BYTES,static_cast<uint8_t*>(k),ATOMDB_PQ_PRIVATE_KEY_BYTES);
    if(status!=ATOMDB_OK){volatile uint8_t *bytes=static_cast<uint8_t*>(k);for(size_t i=0;i<ATOMDB_PQ_PRIVATE_KEY_BYTES;i++)bytes[i]=0;native_ok(status);}
    prop(e,out,"publicKey",pub);prop(e,out,"privateKey",priv);return out;
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value pq_compression_capability(napi_env e,napi_callback_info){try{napi_value out;ok(napi_create_uint32(e,atomdb_pq_compression_capability(),&out));return out;}catch(const std::exception&ex){return error(e,ex);}}
static napi_value pq_open(napi_env e,napi_callback_info info){try{
    size_t n=6;napi_value a[6];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=5&&n!=6)throw std::runtime_error("pqOpen(path,create,public,private,anchor[,compression])");
    auto p=text(e,a[0],32768),pub=bytes(e,a[2],ATOMDB_PQ_PUBLIC_KEY_BYTES),anchor=bytes(e,a[4],ATOMDB_ROLLBACK_ANCHOR_BYTES);
    Secret key{bytes(e,a[3],ATOMDB_PQ_PRIVATE_KEY_BYTES)};bool create=false;ok(napi_get_value_bool(e,a[1],&create));
    if(!(atomdb_pq_owner_capability()&2))throw std::runtime_error("mandatory PQ owner capability unavailable");
    bool compression=false;if(n==6)ok(napi_get_value_bool(e,a[5],&compression));
    if(compression&&(!create||atomdb_pq_compression_capability()!=1))throw std::runtime_error("adaptive relational compression unavailable or open requested");
    std::unique_ptr<Db>d(new Db);
    native_ok(create?atomdb_pq_only_create(p.data(),p.size(),compression?2:1,0,pub.data(),pub.size(),&d->h):
        atomdb_pq_only_open_anchored(p.data(),p.size(),1,pub.data(),pub.size(),key.v.data(),key.v.size(),anchor.data(),anchor.size(),&d->h));
    napi_value out;ok(napi_create_external(e,d.get(),finalize,nullptr,&out));d.release();return out;
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value pq_anchor(napi_env e,napi_callback_info info){try{
    size_t n=1;napi_value a[1];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=1)throw std::runtime_error("anchor(handle)");
    Db*d=db(e,a[0]);Guard g(d);uint8_t bytes[ATOMDB_ROLLBACK_ANCHOR_BYTES];
    native_ok(atomdb_capture_rollback_anchor(d->h,bytes,sizeof bytes));napi_value out;void* copy=nullptr;
    ok(napi_create_buffer_copy(e,sizeof bytes,bytes,&copy,&out));return out;
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value pq_rotate(napi_env e,napi_callback_info info){try{
    size_t n=2;napi_value a[2];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=2)throw std::runtime_error("pqRotate(handle,public)");
    Db*d=db(e,a[0]);Guard g(d);auto p=bytes(e,a[1],ATOMDB_PQ_PUBLIC_KEY_BYTES);uint64_t gen=0;
    native_ok(atomdb_pq_only_rotate(d->h,p.data(),p.size(),&gen));return u64(e,gen);
}catch(const std::exception&ex){return error(e,ex);}}
static napi_value pq_fresh_copy(napi_env e,napi_callback_info info){try{
    size_t n=4;napi_value a[4];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=4)throw std::runtime_error("pqFreshCopy(handle,path,public,private)");
    Db*d=db(e,a[0]);Guard g(d);auto path=text(e,a[1],32768),pub=bytes(e,a[2],ATOMDB_PQ_PUBLIC_KEY_BYTES);
    Secret key{bytes(e,a[3],ATOMDB_PQ_PRIVATE_KEY_BYTES)};
    uint8_t anchor[ATOMDB_ROLLBACK_ANCHOR_BYTES];
    native_ok(atomdb_pq_fresh_copy(d->h,path.data(),path.size(),pub.data(),pub.size(),key.v.data(),key.v.size(),anchor,sizeof anchor));
    napi_value out;void* copy=nullptr;ok(napi_create_buffer_copy(e,sizeof anchor,anchor,&copy,&out));return out;
}catch(const std::exception&ex){return error(e,ex);}}
struct Visit{napi_env env;napi_value cb;bool failed=false;};
struct Scope{napi_env e;napi_handle_scope s;explicit Scope(napi_env env):e(env){ok(napi_open_handle_scope(e,&s));}~Scope(){napi_close_handle_scope(e,s);}};
static int32_t callback(void* context,const atomdb_event*ev){
    auto*v=static_cast<Visit*>(context);napi_env e=v->env;
    try{
        if(!ev||ev->count>1024)throw std::runtime_error("invalid native event");
        if(ev->kind==ATOMDB_TRANSACTION)return 0; // successful return is final outcome
        Scope scope(e);
        napi_value event,kind,arr;ok(napi_create_object(e,&event));ok(napi_create_uint32(e,ev->kind,&kind));prop(e,event,"kind",kind);prop(e,event,"affected",u64(e,ev->affected));
        ok(napi_create_array_with_length(e,ev->count,&arr));
        for(size_t i=0;i<ev->count;++i){
            const auto&x=ev->values[i];napi_value out;
            switch(x.tag){
                case ATOMDB_NULL:ok(napi_get_null(e,&out));break;
                case ATOMDB_INTEGER:ok(napi_create_bigint_int64(e,x.integer,&out));break;
                case ATOMDB_UNSIGNED:out=u64(e,x.unsigned_value);break;
                case ATOMDB_REAL:ok(napi_create_double(e,x.real,&out));break;
                case ATOMDB_BOOLEAN:ok(napi_get_boolean(e,x.unsigned_value!=0,&out));break;
                case ATOMDB_TEXT:if(x.len>16*1024*1024)throw std::runtime_error("result too large");out=str(e,x.len?reinterpret_cast<const char*>(x.bytes):"",x.len);break;
                case ATOMDB_BLOB:if(x.len>16*1024*1024)throw std::runtime_error("result too large");{void*copy=nullptr;ok(napi_create_buffer_copy(e,x.len,x.bytes,&copy,&out));}break;
                default:throw std::runtime_error("unsupported native result type");
            }
            ok(napi_set_element(e,arr,static_cast<uint32_t>(i),out));
        }
        prop(e,event,"values",arr);napi_value result,receiver=undef(e);
        if(napi_call_function(e,receiver,v->cb,1,&event,&result)!=napi_ok){v->failed=true;return 1;}
        napi_valuetype type;ok(napi_typeof(e,result,&type));if(type==napi_boolean){bool keep=true;ok(napi_get_value_bool(e,result,&keep));if(!keep)return 1;}
        return 0;
    }catch(const std::exception&ex){v->failed=true;error(e,ex);return 1;}
}
static napi_value execute_db(napi_env e,napi_callback_info info){try{
    size_t n=8;napi_value a[8];ok(napi_get_cb_info(e,info,&n,a,nullptr,nullptr));if(n!=7&&n!=8)throw std::runtime_error("execute(handle, sql, params, callback, readonly, rows, bytes, [atomicBatch])");
    bool atomic=false;if(n==8)ok(napi_get_value_bool(e,a[7],&atomic));
    Db*d=db(e,a[0]);Guard g(d);auto sql=text(e,a[1],1024*1024);bool array=false;ok(napi_is_array(e,a[2],&array));if(!array)throw std::runtime_error("params must be array");
    uint32_t count;ok(napi_get_array_length(e,a[2],&count));if(count>100000)throw std::runtime_error("too many params");
    std::vector<atomdb_value> values(count);std::vector<std::vector<uint8_t>> owned(count);size_t total=0;
    for(uint32_t i=0;i<count;++i){
        napi_value input;ok(napi_get_element(e,a[2],i,&input));napi_valuetype type;ok(napi_typeof(e,input,&type));auto&v=values[i];
        switch(type){
            case napi_null:case napi_undefined:v.tag=ATOMDB_NULL;break;
            case napi_boolean:{bool b;ok(napi_get_value_bool(e,input,&b));v.tag=ATOMDB_BOOLEAN;v.unsigned_value=b;break;}
            case napi_number:{double x;ok(napi_get_value_double(e,input,&x));if(!std::isfinite(x))throw std::runtime_error("nonfinite number");
                if(std::floor(x)==x){if(std::abs(x)>9007199254740991.0)throw std::runtime_error("unsafe integer, use BigInt");v.tag=ATOMDB_INTEGER;v.integer=static_cast<int64_t>(x);}else{v.tag=ATOMDB_REAL;v.real=x;}break;}
            case napi_bigint:{bool lossless=false;uint64_t u;ok(napi_get_value_bigint_uint64(e,input,&u,&lossless));
                if(lossless){v.tag=ATOMDB_UNSIGNED;v.unsigned_value=u;}else{int64_t x;ok(napi_get_value_bigint_int64(e,input,&x,&lossless));if(!lossless)throw std::runtime_error("BigInt outside 64-bit bounds");v.tag=ATOMDB_INTEGER;v.integer=x;}break;}
            case napi_string:v.tag=ATOMDB_TEXT;owned[i]=text(e,input,16*1024*1024);break;
            case napi_object:{bool isbuf=false;ok(napi_is_buffer(e,input,&isbuf));if(isbuf){v.tag=ATOMDB_BLOB;owned[i]=bytes(e,input,16*1024*1024);break;}
                napi_value ty,val;ok(napi_get_named_property(e,input,"type",&ty));auto t=text(e,ty,5);
                if(std::string(t.begin(),t.end())!="i64")throw std::runtime_error("unsupported parameter object");
                ok(napi_get_named_property(e,input,"value",&val));int64_t signed_val;bool lossless;
                ok(napi_get_value_bigint_int64(e,val,&signed_val,&lossless));if(!lossless)throw std::runtime_error("signed BigInt overflow");
                v.tag=ATOMDB_INTEGER;v.integer=signed_val;break;}
            default:throw std::runtime_error("unsupported parameter");
        }
        if(v.tag==ATOMDB_TEXT||v.tag==ATOMDB_BLOB){total+=owned[i].size();if(total>32*1024*1024)throw std::runtime_error("parameter byte limit");v.bytes=owned[i].data();v.len=owned[i].size();}
    }
    bool readonly=false;ok(napi_get_value_bool(e,a[4],&readonly));uint32_t rows,maxbytes;ok(napi_get_value_uint32(e,a[5],&rows));ok(napi_get_value_uint32(e,a[6],&maxbytes));napi_valuetype cbtype;ok(napi_typeof(e,a[3],&cbtype));Visit v{e,a[3],false};if(cbtype!=napi_function&&cbtype!=napi_null&&cbtype!=napi_undefined)throw std::runtime_error("callback must be function or null");
    atomdb_sql_callback cb=cbtype==napi_function?callback:nullptr;
    if(atomic&&(d->remote||readonly))throw std::runtime_error("typed atomic batch requires embedded writable owner handle");
    int32_t status=atomic?atomdb_sql_batch_with_types(d->h,sql.data(),sql.size(),values.data(),values.size(),ATOMDB_BASE_TYPES,cb,&v):d->remote?(readonly?atomdb_remote_query(d->h,sql.data(),sql.size(),values.data(),values.size(),ATOMDB_BASE_TYPES,rows,maxbytes,cb,&v):atomdb_remote_sql(d->h,sql.data(),sql.size(),values.data(),values.size(),ATOMDB_BASE_TYPES,rows,maxbytes,cb,&v)):readonly?atomdb_sql_read_only(d->h,sql.data(),sql.size(),values.data(),values.size(),ATOMDB_BASE_TYPES,cb,&v):atomdb_sql(d->h,sql.data(),sql.size(),values.data(),values.size(),cb,&v);
    if(v.failed){bool pending=false;ok(napi_is_exception_pending(e,&pending));if(pending){
        if(d->remote&&status!=ATOMDB_OK){napi_value previous;ok(napi_get_and_clear_last_exception(e,&previous));native_ok(status);}
        return nullptr;
    }}
    native_ok(status);return undef(e);
}catch(const std::exception&ex){return error(e,ex);}}
NAPI_MODULE_INIT(){
    napi_property_descriptor p[]={{"open",nullptr,open_db,nullptr,nullptr,nullptr,napi_default,nullptr},{"remoteOpen",nullptr,remote_open,nullptr,nullptr,nullptr,napi_default,nullptr},{"close",nullptr,close_db,nullptr,nullptr,nullptr,napi_default,nullptr},{"check",nullptr,check_db,nullptr,nullptr,nullptr,napi_default,nullptr},{"execute",nullptr,execute_db,nullptr,nullptr,nullptr,napi_default,nullptr},{"generation",nullptr,generation_db,nullptr,nullptr,nullptr,napi_default,nullptr},{"pqCapability",nullptr,pq_capability,nullptr,nullptr,nullptr,napi_default,nullptr},{"pqCompressionCapability",nullptr,pq_compression_capability,nullptr,nullptr,nullptr,napi_default,nullptr},{"pqGenerate",nullptr,pq_generate,nullptr,nullptr,nullptr,napi_default,nullptr},{"pqOpen",nullptr,pq_open,nullptr,nullptr,nullptr,napi_default,nullptr},{"pqAnchor",nullptr,pq_anchor,nullptr,nullptr,nullptr,napi_default,nullptr},{"pqRotate",nullptr,pq_rotate,nullptr,nullptr,nullptr,napi_default,nullptr},{"pqFreshCopy",nullptr,pq_fresh_copy,nullptr,nullptr,nullptr,napi_default,nullptr}};
    if(napi_define_properties(env,exports,sizeof p/sizeof p[0],p)!=napi_ok)return nullptr;
    return exports;
}
