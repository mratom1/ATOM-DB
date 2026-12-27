// Standalone SQLite comparison only. Never linked into ATOM DB.
// Standard SQLite C ABI declarations, for a host with libsqlite3.so.0 but no dev headers.
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/stat.h>
#include <sys/resource.h>
#include <unistd.h>
typedef struct sqlite3 sqlite3; typedef struct sqlite3_stmt sqlite3_stmt;
extern int sqlite3_open_v2(const char*,sqlite3**,int,const char*);
extern int sqlite3_close(sqlite3*);extern int sqlite3_exec(sqlite3*,const char*,int(*)(void*,int,char**,char**),void*,char**);
extern const char*sqlite3_errmsg(sqlite3*);extern const char*sqlite3_libversion(void);
extern int sqlite3_prepare_v2(sqlite3*,const char*,int,sqlite3_stmt**,const char**);extern int sqlite3_bind_int64(sqlite3_stmt*,int,long long);extern int sqlite3_bind_blob(sqlite3_stmt*,int,const void*,int,void(*)(void*));extern int sqlite3_step(sqlite3_stmt*);extern int sqlite3_reset(sqlite3_stmt*);extern int sqlite3_finalize(sqlite3_stmt*);extern const void*sqlite3_column_blob(sqlite3_stmt*,int);extern int sqlite3_column_bytes(sqlite3_stmt*,int);extern long long sqlite3_column_int64(sqlite3_stmt*,int);extern const unsigned char*sqlite3_column_text(sqlite3_stmt*,int);
#define OK 0
#define ROW 100
#define DONE 101
static void ck(sqlite3*d,int got,int want){if(got!=want){fprintf(stderr,"SQLite error %d: %s\n",got,sqlite3_errmsg(d));exit(1);}}
static void sql(sqlite3*d,const char*s){ck(d,sqlite3_exec(d,s,NULL,NULL,NULL),OK);}
static sqlite3_stmt* prep(sqlite3*d,const char*s){sqlite3_stmt*t=NULL;ck(d,sqlite3_prepare_v2(d,s,-1,&t,NULL),OK);return t;}
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static void val(unsigned char*b,uint64_t k){memset(b,0,64);for(int j=0;j<8;j++)b[j]=(unsigned char)(k>>(j*8));}
static int cmp(const void*a,const void*b){double x=*(const double*)a,y=*(const double*)b;return(x>y)-(x<y);}
static double pct(double*a,int n,int p){return a[(n*p+99)/100-1];}

static void value(unsigned char*b,uint64_t k,unsigned char marker){memset(b,marker,64);for(int j=0;j<8;j++)b[j]=(unsigned char)(k>>(j*8));}
static void put(sqlite3*d,sqlite3_stmt*t,uint64_t k,unsigned char marker){unsigned char b[64];value(b,k,marker);ck(d,sqlite3_bind_int64(t,1,(long long)k),OK);ck(d,sqlite3_bind_blob(t,2,b,64,NULL),OK);ck(d,sqlite3_step(t),DONE);ck(d,sqlite3_reset(t),OK);}
int main(int argc,char**argv){
 if(argc!=2||!access(argv[1],F_OK))return 2;const char*file=argv[1];
 uint64_t n=1000000,ops=10000,stride=104729;sqlite3*d=NULL;
 ck(d,sqlite3_open_v2(file,&d,2|4,NULL),OK);
 sql(d,"PRAGMA page_size=4096;PRAGMA journal_mode=DELETE;PRAGMA synchronous=FULL;PRAGMA cache_size=-8192;CREATE TABLE kv(k INTEGER PRIMARY KEY,v BLOB NOT NULL);");
 sqlite3_stmt*t=prep(d,"INSERT INTO kv VALUES(?1,?2)");
 sql(d,"BEGIN IMMEDIATE");for(uint64_t k=0;k<n;k++)put(d,t,k,0);sql(d,"COMMIT");ck(d,sqlite3_finalize(t),OK);
 struct stat st;if(stat(file,&st))return 2;uint64_t before=st.st_size;
 sqlite3_stmt*u=prep(d,"UPDATE kv SET v=?2 WHERE k=?1"),*del=prep(d,"DELETE FROM kv WHERE k=?1"),*ins=prep(d,"INSERT INTO kv VALUES(?1,?2)");
 unsigned char*expected=calloc(n,1);if(!expected)return 2;double samples[10];double start=now();
 for(uint64_t base=0;base<ops;base+=1000){double mark=now();sql(d,"BEGIN IMMEDIATE");for(uint64_t i=base;i<base+1000;i++){
  uint64_t x=(i*2*stride)%n,y=((i*2+1)*stride)%n;if(expected[x]||expected[y]||x==y)return 2;expected[x]=1;expected[y]=2;
  put(d,u,x,1);ck(d,sqlite3_bind_int64(del,1,(long long)y),OK);ck(d,sqlite3_step(del),DONE);ck(d,sqlite3_reset(del),OK);put(d,ins,n+i,2);
 }sql(d,"COMMIT");samples[base/1000]=(now()-mark)*1000.;}
 double elapsed=now()-start;
 ck(d,sqlite3_finalize(u),OK);ck(d,sqlite3_finalize(del),OK);ck(d,sqlite3_finalize(ins),OK);ck(d,sqlite3_close(d),OK);
 if(stat(file,&st))return 2;uint64_t after=st.st_size;d=NULL;start=now();ck(d,sqlite3_open_v2(file,&d,2,NULL),OK);
 t=prep(d,"SELECT k,v FROM kv ORDER BY k");uint64_t k=0,seen=0;int rc;unsigned char b[64];
 while((rc=sqlite3_step(t))==ROW){while(k<n&&expected[k]==2)k++;if((uint64_t)sqlite3_column_int64(t,0)!=k)return 1;value(b,k,k>=n?2:expected[k]);if(sqlite3_column_bytes(t,1)!=64||memcmp(sqlite3_column_blob(t,1),b,64))return 1;k++;seen++;}
 ck(d,rc,DONE);ck(d,sqlite3_finalize(t),OK);if(seen!=n||k!=n+ops)return 1;
 t=prep(d,"PRAGMA integrity_check");ck(d,sqlite3_step(t),ROW);if(strcmp((const char*)sqlite3_column_text(t,0),"ok"))return 1;ck(d,sqlite3_step(t),DONE);ck(d,sqlite3_finalize(t),OK);double verify=now()-start;
 qsort(samples,10,sizeof(double),cmp);printf("engine=SQLite-%s initial_records=%llu exact_verified=%llu operations=%llu before_bytes=%llu after_bytes=%llu growth_bytes=%lld mutation_s=%.6f batch_p50_ms=%.3f batch_p95_ms=%.3f exact_verify_s=%.6f\n",sqlite3_libversion(),(unsigned long long)n,(unsigned long long)seen,(unsigned long long)(ops*3),(unsigned long long)before,(unsigned long long)after,(long long)after-(long long)before,elapsed,samples[4],samples[9],verify);
 free(expected);ck(d,sqlite3_close(d),OK);return 0;
}
