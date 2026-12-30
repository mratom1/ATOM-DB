#include <jni.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "atomdb.h"

#define MAX_BYTES (16u*1024u*1024u)
#define CLASS "com/atomdb/AtomDatabase"
typedef struct {uint8_t *p;size_t n;} bytes;
static void wipe(bytes *b){
    if(b->p){volatile uint8_t *p=b->p;for(size_t i=0;i<b->n;i++)p[i]=0;free(b->p);}
    b->p=NULL;b->n=0;
}
static void arg_error(JNIEnv *e,const char *msg){
    if((*e)->ExceptionCheck(e))return;
    jclass c=(*e)->FindClass(e,"java/lang/IllegalArgumentException");
    if(c)(*e)->ThrowNew(e,c,msg);
}
static void oom(JNIEnv *e){
    if((*e)->ExceptionCheck(e))return;
    jclass c=(*e)->FindClass(e,"java/lang/OutOfMemoryError");
    if(c)(*e)->ThrowNew(e,c,"ATOM DB JNI allocation failed");
}
static int input(JNIEnv *e,jbyteArray a,size_t limit,bytes *b){
    b->p=NULL;b->n=0;
    if(!a)return 1;
    jsize n=(*e)->GetArrayLength(e,a);
    if(n<0||(size_t)n>limit){arg_error(e,"ATOM DB input length exceeds bound");return 0;}
    if(n==0)return 1;
    b->p=malloc((size_t)n);if(!b->p){oom(e);return 0;}
    b->n=(size_t)n;
    (*e)->GetByteArrayRegion(e,a,0,n,(jbyte*)b->p);
    if((*e)->ExceptionCheck(e)){wipe(b);return 0;}
    return 1;
}
static jbyteArray output(JNIEnv *e,const uint8_t *p,size_t n){
    if(n>MAX_BYTES){arg_error(e,"ATOM DB output length exceeds bound");return NULL;}
    jbyteArray a=(*e)->NewByteArray(e,(jsize)n);
    if(a&&n)(*e)->SetByteArrayRegion(e,a,0,(jsize)n,(const jbyte*)p);
    return (*e)->ExceptionCheck(e)?NULL:a;
}
static void error(JNIEnv *e,int32_t rc){
    if(rc==ATOMDB_OK||(*e)->ExceptionCheck(e))return;
    size_t n=atomdb_last_error(NULL,0);
    if(n<1)n=1;
    if(n>65536)n=65536;
    uint8_t *p=calloc(n,1);if(!p){oom(e);return;}
    atomdb_last_error(p,n);
    size_t len=strlen((const char*)p);
    jbyteArray message=output(e,p,len);free(p);
    if(!message)return;
    jclass c=(*e)->FindClass(e,CLASS "$AtomDbException");if(!c)return;
    jmethodID ctor=(*e)->GetMethodID(e,c,"<init>","(I[B)V");if(!ctor)return;
    jobject ex=(*e)->NewObject(e,c,ctor,(jint)rc,message);
    if(ex&&!(*e)->ExceptionCheck(e))(*e)->Throw(e,(jthrowable)ex);
}
JNIEXPORT jint JNICALL Java_com_atomdb_AtomDatabase_nativeAbi(JNIEnv *e,jclass c){
    (void)e;(void)c;return (jint)atomdb_abi_version();
}
JNIEXPORT jlong JNICALL Java_com_atomdb_AtomDatabase_nativeOpen(JNIEnv *e,jclass c,jbyteArray path,jint flags,jint page,jbyteArray pw,jbyteArray key){
    (void)c;bytes p={0},s={0},k={0};atomdb_handle h=0;
    if(input(e,path,32768,&p)&&input(e,pw,1024,&s)&&input(e,key,32,&k)){
        int32_t rc=atomdb_open(p.p,p.n,(uint32_t)flags,(uint32_t)page,s.p,s.n,k.p,k.n,&h);
        error(e,rc);
    }
    wipe(&p);wipe(&s);wipe(&k);return (jlong)h;
}
JNIEXPORT void JNICALL Java_com_atomdb_AtomDatabase_nativeClose(JNIEnv *e,jclass c,jlong h){(void)c;error(e,atomdb_close((uint64_t)h));}
JNIEXPORT void JNICALL Java_com_atomdb_AtomDatabase_nativePut(JNIEnv *e,jclass c,jlong h,jlong key,jbyteArray data){
    (void)c;bytes b={0};if(!data){arg_error(e,"null raw value");return;}
    if(input(e,data,MAX_BYTES,&b))error(e,atomdb_raw_put((uint64_t)h,(uint64_t)key,b.p,b.n));
    wipe(&b);
}
typedef struct {JNIEnv *e;jbyteArray value;} get_ctx;
static int32_t get_callback(void *u,uint64_t k,const uint8_t *v,size_t n){
    (void)k;get_ctx *ctx=u;ctx->value=output(ctx->e,v,n);return ctx->value?0:1;
}
JNIEXPORT jbyteArray JNICALL Java_com_atomdb_AtomDatabase_nativeGet(JNIEnv *e,jclass c,jlong h,jlong key){
    (void)c;get_ctx ctx={e,NULL};int32_t rc=atomdb_raw_get((uint64_t)h,(uint64_t)key,get_callback,&ctx);
    if(rc==ATOMDB_NOT_FOUND)return NULL;
    error(e,rc);return ctx.value;
}
JNIEXPORT jboolean JNICALL Java_com_atomdb_AtomDatabase_nativeDelete(JNIEnv *e,jclass c,jlong h,jlong key){
    (void)c;int32_t rc=atomdb_raw_delete((uint64_t)h,(uint64_t)key);
    if(rc==ATOMDB_NOT_FOUND)return JNI_FALSE;
    error(e,rc);return rc==ATOMDB_OK?JNI_TRUE:JNI_FALSE;
}
JNIEXPORT jlongArray JNICALL Java_com_atomdb_AtomDatabase_nativeCheck(JNIEnv *e,jclass c,jlong h){
    (void)c;uint64_t t=0,r=0;int32_t rc=atomdb_check((uint64_t)h,&t,&r);if(rc){error(e,rc);return NULL;}
    jlong vals[2]={(jlong)t,(jlong)r};jlongArray a=(*e)->NewLongArray(e,2);
    if(a)(*e)->SetLongArrayRegion(e,a,0,2,vals);
    return a;
}
typedef struct {JNIEnv *e;jobject visitor;jmethodID method;} raw_ctx;
static int32_t scan_callback(void *u,uint64_t key,const uint8_t *p,size_t n){
    raw_ctx *ctx=u;JNIEnv *e=ctx->e;
    if((*e)->PushLocalFrame(e,8)<0)return 1;
    jbyteArray a=output(e,p,n);
    jboolean keep=JNI_FALSE;
    if(a&&!(*e)->ExceptionCheck(e))keep=(*e)->CallBooleanMethod(e,ctx->visitor,ctx->method,(jlong)key,a);
    (*e)->PopLocalFrame(e,NULL);
    return keep&&!(*e)->ExceptionCheck(e)?0:1;
}
JNIEXPORT jboolean JNICALL Java_com_atomdb_AtomDatabase_nativeScan(JNIEnv *e,jclass c,jlong h,jlong low,jlong high,jobject visitor){
    (void)c;if(!visitor){arg_error(e,"null scan visitor");return JNI_FALSE;}
    jclass vc=(*e)->GetObjectClass(e,visitor);if(!vc)return JNI_FALSE;
    jmethodID method=(*e)->GetMethodID(e,vc,"visit","(J[B)Z");if(!method)return JNI_FALSE;
    raw_ctx ctx={e,visitor,method};
    int32_t rc=atomdb_raw_scan((uint64_t)h,(uint64_t)low,(uint64_t)high,scan_callback,&ctx);
    if(rc==ATOMDB_CANCELLED)return JNI_FALSE;
    error(e,rc);return rc==ATOMDB_OK?JNI_TRUE:JNI_FALSE;
}
typedef struct {JNIEnv *e;jobject visitor;jclass value_cls,event_cls;jmethodID value_ctor,event_ctor,visit;} sql_ctx;
static int32_t sql_callback(void *u,const atomdb_event *event){
    sql_ctx *ctx=u;JNIEnv *e=ctx->e;
    if((*e)->PushLocalFrame(e,16)<0)return 1;
    jboolean keep=JNI_FALSE;
    if(event->count>100000){arg_error(e,"native event count exceeds bound");goto done;}
    jobjectArray values=(*e)->NewObjectArray(e,(jsize)event->count,ctx->value_cls,NULL);
    if(!values)goto done;
    for(size_t i=0;i<event->count;i++){
        const atomdb_value *v=&event->values[i];
        jbyteArray b=NULL;
        if(v->tag==ATOMDB_TEXT||v->tag==ATOMDB_BLOB||v->tag==ATOMDB_UUID||v->tag==ATOMDB_DECIMAL||v->tag==ATOMDB_JSON){b=output(e,v->bytes,v->len);if(!b)goto done;}
        jlong bits=(v->tag==ATOMDB_INTEGER||v->tag==ATOMDB_DATE||v->tag==ATOMDB_TIMESTAMP)?(jlong)v->integer:(jlong)v->unsigned_value;
        jobject val=(*e)->NewObject(e,ctx->value_cls,ctx->value_ctor,(jint)v->tag,bits,(jdouble)v->real,b);
        if(!val)goto done;
        (*e)->SetObjectArrayElement(e,values,(jsize)i,val);
        (*e)->DeleteLocalRef(e,val);if(b)(*e)->DeleteLocalRef(e,b);
        if((*e)->ExceptionCheck(e))goto done;
    }
    jobject ev=(*e)->NewObject(e,ctx->event_cls,ctx->event_ctor,(jint)event->kind,values,(jlong)event->affected);
    if(ev&&!(*e)->ExceptionCheck(e))keep=(*e)->CallBooleanMethod(e,ctx->visitor,ctx->visit,ev);
done:
    (*e)->PopLocalFrame(e,NULL);
    return keep&&!(*e)->ExceptionCheck(e)?0:1;
}
static jboolean sql_impl(JNIEnv *e,jclass c,jlong h,jbyteArray sql,jintArray tags,jlongArray bits,jdoubleArray reals,jobjectArray data,jobject visitor,int atomic){
    (void)c;bytes query={0},*owned=NULL;atomdb_value *params=NULL;
    jint *tag_buf=NULL;jlong *bit_buf=NULL;jdouble *real_buf=NULL;
    jboolean complete=JNI_FALSE;size_t total=0;jsize n=0;sql_ctx ctx={0};
    if(!sql||!tags||!bits||!reals||!data){arg_error(e,"null SQL input arrays");goto done;}
    n=(*e)->GetArrayLength(e,tags);
    if(n<0||n>100000||(*e)->GetArrayLength(e,bits)!=n||(*e)->GetArrayLength(e,reals)!=n||(*e)->GetArrayLength(e,data)!=n){
        arg_error(e,"SQL binding array lengths");goto done;
    }
    if(!input(e,sql,1024u*1024u,&query))goto done;
    if(n){
        params=calloc((size_t)n,sizeof(*params));owned=calloc((size_t)n,sizeof(*owned));
        tag_buf=malloc((size_t)n*sizeof(*tag_buf));bit_buf=malloc((size_t)n*sizeof(*bit_buf));real_buf=malloc((size_t)n*sizeof(*real_buf));
        if(!params||!owned||!tag_buf||!bit_buf||!real_buf){oom(e);goto done;}
        (*e)->GetIntArrayRegion(e,tags,0,n,tag_buf);if((*e)->ExceptionCheck(e))goto done;
        (*e)->GetLongArrayRegion(e,bits,0,n,bit_buf);if((*e)->ExceptionCheck(e))goto done;
        (*e)->GetDoubleArrayRegion(e,reals,0,n,real_buf);if((*e)->ExceptionCheck(e))goto done;
        for(jsize i=0;i<n;i++){
            params[i].tag=(uint32_t)tag_buf[i];params[i].integer=(int64_t)bit_buf[i];params[i].unsigned_value=(uint64_t)bit_buf[i];params[i].real=(double)real_buf[i];
            if(params[i].tag==ATOMDB_TEXT||params[i].tag==ATOMDB_BLOB||params[i].tag==ATOMDB_UUID||params[i].tag==ATOMDB_DECIMAL||params[i].tag==ATOMDB_JSON){
                jbyteArray a=(jbyteArray)(*e)->GetObjectArrayElement(e,data,i);
                if((*e)->ExceptionCheck(e))goto done;
                if(!a){arg_error(e,"null text/blob binding bytes");goto done;}
                int ok=input(e,a,MAX_BYTES-total,&owned[i]);(*e)->DeleteLocalRef(e,a);
                if(!ok)goto done;
                total+=owned[i].n;params[i].bytes=owned[i].p;params[i].len=owned[i].n;
            }else{
                if(total>MAX_BYTES-8){arg_error(e,"SQL binding byte limit");goto done;}total+=8;
            }
        }
    }
    if(visitor){
        ctx.e=e;ctx.visitor=visitor;
        ctx.value_cls=(*e)->FindClass(e,CLASS "$Value");if(!ctx.value_cls)goto done;
        ctx.event_cls=(*e)->FindClass(e,CLASS "$Event");if(!ctx.event_cls)goto done;
        jclass vc=(*e)->GetObjectClass(e,visitor);if(!vc)goto done;
        ctx.value_ctor=(*e)->GetMethodID(e,ctx.value_cls,"<init>","(IJD[B)V");if(!ctx.value_ctor)goto done;
        ctx.event_ctor=(*e)->GetMethodID(e,ctx.event_cls,"<init>","(I[L" CLASS "$Value;J)V");if(!ctx.event_ctor)goto done;
        ctx.visit=(*e)->GetMethodID(e,vc,"visit","(L" CLASS "$Event;)Z");if(!ctx.visit)goto done;
    }
    {
        int32_t rc=atomic?atomdb_sql_batch_with_types((uint64_t)h,query.p,query.n,params,(size_t)n,ATOMDB_JSON_TYPES,visitor?sql_callback:NULL,&ctx):atomdb_sql_with_types((uint64_t)h,query.p,query.n,params,(size_t)n,ATOMDB_JSON_TYPES,visitor?sql_callback:NULL,&ctx);
        if(rc!=ATOMDB_CANCELLED)error(e,rc);
        complete=(rc==ATOMDB_OK)?JNI_TRUE:JNI_FALSE;
    }
done:
    if(owned){for(jsize i=0;i<n;i++)wipe(&owned[i]);}
    free(owned);free(params);free(tag_buf);free(bit_buf);free(real_buf);wipe(&query);
    return complete;
}

JNIEXPORT jboolean JNICALL Java_com_atomdb_AtomDatabase_nativeSql(JNIEnv *e,jclass c,jlong h,jbyteArray sql,jintArray tags,jlongArray bits,jdoubleArray reals,jobjectArray data,jobject visitor){
    return sql_impl(e,c,h,sql,tags,bits,reals,data,visitor,0);
}
JNIEXPORT jboolean JNICALL Java_com_atomdb_AtomDatabase_nativeSqlBatch(JNIEnv *e,jclass c,jlong h,jbyteArray sql,jintArray tags,jlongArray bits,jdoubleArray reals,jobjectArray data,jobject visitor){
    return sql_impl(e,c,h,sql,tags,bits,reals,data,visitor,1);
}
JNIEXPORT jint JNICALL Java_com_atomdb_AtomDatabase_nativePqCapability(JNIEnv *e,jclass c){(void)e;(void)c;return (jint)atomdb_pq_owner_capability();}
JNIEXPORT void JNICALL Java_com_atomdb_AtomDatabase_nativePqGenerate(JNIEnv *e,jclass c,jbyteArray pub,jbyteArray priv){
    (void)c;uint8_t p[ATOMDB_PQ_PUBLIC_KEY_BYTES],k[ATOMDB_PQ_PRIVATE_KEY_BYTES]={0};
    if(!pub||!priv||(*e)->GetArrayLength(e,pub)!=(jsize)sizeof p||(*e)->GetArrayLength(e,priv)!=(jsize)sizeof k){arg_error(e,"invalid owner key buffers");return;}
    int32_t rc=atomdb_pq_owner_keypair(p,sizeof p,k,sizeof k);
    if(rc==ATOMDB_OK){(*e)->SetByteArrayRegion(e,pub,0,sizeof p,(jbyte*)p);if(!(*e)->ExceptionCheck(e))(*e)->SetByteArrayRegion(e,priv,0,sizeof k,(jbyte*)k);}
    volatile uint8_t *w=k;for(size_t i=0;i<sizeof k;i++)w[i]=0;error(e,rc);
}
JNIEXPORT jint JNICALL Java_com_atomdb_AtomDatabase_nativePqCompressionCapability(JNIEnv *e,jclass c){(void)e;(void)c;return (jint)atomdb_pq_compression_capability();}
JNIEXPORT jlong JNICALL Java_com_atomdb_AtomDatabase_nativePqCreateCompressed(JNIEnv *e,jclass c,jbyteArray path,jint page,jbyteArray pub){
    (void)c;bytes p={0},u={0};uint64_t h=0;
    if(input(e,path,32768,&p)&&input(e,pub,ATOMDB_PQ_PUBLIC_KEY_BYTES,&u))
        error(e,atomdb_pq_only_create(p.p,p.n,2,(uint32_t)page,u.p,u.n,&h));
    wipe(&p);wipe(&u);return (jlong)h;
}
JNIEXPORT jlong JNICALL Java_com_atomdb_AtomDatabase_nativePqOpen(JNIEnv *e,jclass c,jbyteArray path,jboolean create,jboolean relational,jint page,jbyteArray pub,jbyteArray priv,jbyteArray anchor){
    (void)c;bytes p={0},u={0},k={0},a={0};atomdb_handle h=0;
    if(input(e,path,32768,&p)&&input(e,pub,ATOMDB_PQ_PUBLIC_KEY_BYTES,&u)&&input(e,priv,ATOMDB_PQ_PRIVATE_KEY_BYTES,&k)&&input(e,anchor,ATOMDB_ROLLBACK_ANCHOR_BYTES,&a)){
        int32_t rc=create?atomdb_pq_only_create(p.p,p.n,relational?1:0,(uint32_t)page,u.p,u.n,&h):atomdb_pq_only_open_anchored(p.p,p.n,relational?1:0,u.p,u.n,k.p,k.n,a.p,a.n,&h);
        error(e,rc);
    }
    wipe(&p);wipe(&u);wipe(&k);wipe(&a);return (jlong)h;
}
JNIEXPORT jlong JNICALL Java_com_atomdb_AtomDatabase_nativeCommittedGeneration(JNIEnv *e,jclass c,jlong h){(void)c;uint64_t g=0;error(e,atomdb_relational_generation((uint64_t)h,&g));return (jlong)g;}
JNIEXPORT jbyteArray JNICALL Java_com_atomdb_AtomDatabase_nativeAnchor(JNIEnv *e,jclass c,jlong h){(void)c;uint8_t a[ATOMDB_ROLLBACK_ANCHOR_BYTES];int32_t rc=atomdb_capture_rollback_anchor((uint64_t)h,a,sizeof a);error(e,rc);return rc==ATOMDB_OK?output(e,a,sizeof a):NULL;}
JNIEXPORT jlong JNICALL Java_com_atomdb_AtomDatabase_nativePqRotate(JNIEnv *e,jclass c,jlong h,jbyteArray pub){(void)c;bytes p={0};uint64_t g=0;if(input(e,pub,ATOMDB_PQ_PUBLIC_KEY_BYTES,&p))error(e,atomdb_pq_only_rotate((uint64_t)h,p.p,p.n,&g));wipe(&p);return (jlong)g;}

JNIEXPORT jbyteArray JNICALL Java_com_atomdb_AtomDatabase_nativePqFreshCopy(JNIEnv *e,jclass c,jlong h,jbyteArray path,jbyteArray pub,jbyteArray priv){
    (void)c;bytes p={0},u={0},k={0};uint8_t a[ATOMDB_ROLLBACK_ANCHOR_BYTES];jbyteArray result=NULL;
    if(input(e,path,32768,&p)&&input(e,pub,ATOMDB_PQ_PUBLIC_KEY_BYTES,&u)&&input(e,priv,ATOMDB_PQ_PRIVATE_KEY_BYTES,&k)){
        int32_t rc=atomdb_pq_fresh_copy((uint64_t)h,p.p,p.n,u.p,u.n,k.p,k.n,a,sizeof a);
        error(e,rc);if(rc==ATOMDB_OK)result=output(e,a,sizeof a);
    }
    wipe(&p);wipe(&u);wipe(&k);return result;
}
