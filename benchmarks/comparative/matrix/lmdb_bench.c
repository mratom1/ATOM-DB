#include "bench.h"
#include <lmdb.h>
#include <sys/resource.h>
static void ck(int rc){if(rc){fprintf(stderr,"LMDB: %s\n",mdb_strerror(rc));exit(1);}}
int main(int argc,char**argv){
 if(argc!=4)return 1;const char*p=argv[1];uint64_t n=strtoull(argv[2],0,10);int entropy=atoi(argv[3]);assert_ok(n>0&&n<=100000000,"invalid count");
 MDB_env*env;MDB_txn*t;MDB_dbi db;MDB_cursor*c;unsigned char kb[8],vb[64];MDB_val key={8,kb},value={64,vb};ck(mdb_env_create(&env));ck(mdb_env_set_mapsize(env,(size_t)n*180+64*1024*1024));ck(mdb_env_open(env,p,0,0600));
 double start=tick();ck(mdb_txn_begin(env,0,0,&t));ck(mdb_dbi_open(t,0,MDB_CREATE,&db));
 for(uint64_t k=0;k<n;k++){keybytes(kb,k);val(vb,k,entropy);key.mv_data=kb;key.mv_size=8;value.mv_data=vb;value.mv_size=64;ck(mdb_put(t,db,&key,&value,MDB_APPEND));}ck(mdb_txn_commit(t));double elapsed=tick()-start;
 mdb_env_close(env);char path[4096];snprintf(path,sizeof(path),"%s/data.mdb",p);struct stat st;assert_ok(!stat(path,&st),"stat failed");
 ck(mdb_env_create(&env));ck(mdb_env_set_mapsize(env,(size_t)n*180+64*1024*1024));ck(mdb_env_open(env,p,0,0600));ck(mdb_txn_begin(env,0,MDB_RDONLY,&t));ck(mdb_dbi_open(t,0,0,&db));double samples[Q];uint64_t seed=UINT64_C(0x9e3779b97f4a7c15);
 for(int i=0;i<Q;i++){uint64_t k=step(&seed)%n;keybytes(kb,k);key.mv_data=kb;key.mv_size=8;double s=tick();ck(mdb_get(t,db,&key,&value));
  /* Match the native API returning an owned full value, not merely a borrowed mmap pointer. */
  assert_ok(value.mv_size==64&&value.mv_data,"point value size mismatch");
  unsigned char*own=malloc(value.mv_size);assert_ok(own!=NULL,"point allocation");
  memcpy(own,value.mv_data,value.mv_size);
#if defined(__GNUC__) || defined(__clang__)
  __asm__ __volatile__("" : : "r"(own) : "memory");
#endif
  samples[i]=(tick()-s)*1e6;verify(own,value.mv_size,k,entropy);free(own);}
 ck(mdb_cursor_open(t,db,&c));start=tick();uint64_t seen=0;int rc;
 while((rc=mdb_cursor_get(c,&key,&value,seen?MDB_NEXT:MDB_FIRST))==0){assert_ok(key.mv_size==8&&getkey(key.mv_data)==seen,"key mismatch");verify(value.mv_data,value.mv_size,seen,entropy);seen++;}
 assert_ok(rc==MDB_NOTFOUND&&seen==n,"cursor count mismatch");double vsec=tick()-start;mdb_cursor_close(c);mdb_txn_abort(t);mdb_env_close(env);report("LMDB",n,entropy,st.st_size,elapsed,vsec,samples,"single durable transaction; default sync; sorted MDB_APPEND; point timing includes owned allocation and full-value copy");return 0;
}
