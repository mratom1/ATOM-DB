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
int main(int argc,char**argv){if(argc!=4)return 2;const char*file=argv[1];uint64_t n=strtoull(argv[2],NULL,10);int q=atoi(argv[3]);if(!n||q<1||q>1000000||access(file,F_OK)==0)return 2;sqlite3*d=NULL;ck(d,sqlite3_open_v2(file,&d,2|4,NULL),OK);sql(d,"PRAGMA page_size=4096;PRAGMA journal_mode=DELETE;PRAGMA synchronous=FULL;PRAGMA cache_size=-8192;CREATE TABLE kv(k INTEGER PRIMARY KEY,v BLOB NOT NULL);");sqlite3_stmt*t=prep(d,"INSERT INTO kv VALUES(?1,?2)");unsigned char b[64];double start=now();sql(d,"BEGIN IMMEDIATE");for(uint64_t k=0;k<n;k++){val(b,k);ck(d,sqlite3_bind_int64(t,1,(long long)k),OK);ck(d,sqlite3_bind_blob(t,2,b,64,NULL),OK);ck(d,sqlite3_step(t),DONE);ck(d,sqlite3_reset(t),OK);}sql(d,"COMMIT");double sec=now()-start;ck(d,sqlite3_finalize(t),OK);ck(d,sqlite3_close(d),OK);struct stat st;if(stat(file,&st))return 2;double o=now();d=NULL;ck(d,sqlite3_open_v2(file,&d,2,NULL),OK);sql(d,"PRAGMA cache_size=-8192;PRAGMA synchronous=FULL;");double reopen=(now()-o)*1e6;t=prep(d,"SELECT v FROM kv WHERE k=?1");uint64_t s=0x9e3779b97f4a7c15ULL;double*times=malloc((size_t)q*sizeof(double));if(!times)return 2;for(int i=0;i<q;i++){s^=s<<13;s^=s>>7;s^=s<<17;uint64_t k=s%n;double a=now();ck(d,sqlite3_bind_int64(t,1,(long long)k),OK);ck(d,sqlite3_step(t),ROW);const void*v=sqlite3_column_blob(t,0);int len=sqlite3_column_bytes(t,0);times[i]=(now()-a)*1e6;val(b,k);if(len!=64||memcmp(v,b,64)){fprintf(stderr,"value mismatch\n");return 1;}ck(d,sqlite3_reset(t),OK);}ck(d,sqlite3_finalize(t),OK);qsort(times,q,sizeof(double),cmp);double vr=now();t=prep(d,"SELECT k,v FROM kv ORDER BY k");uint64_t seen=0;int rc;while((rc=sqlite3_step(t))==ROW){if((uint64_t)sqlite3_column_int64(t,0)!=seen)return 1;const void*v=sqlite3_column_blob(t,1);int len=sqlite3_column_bytes(t,1);val(b,seen);if(len!=64||memcmp(v,b,64))return 1;seen++;}ck(d,rc,DONE);if(seen!=n)return 1;ck(d,sqlite3_finalize(t),OK);t=prep(d,"PRAGMA integrity_check");ck(d,sqlite3_step(t),ROW);const unsigned char*x=sqlite3_column_text(t,0);if(!x||strcmp((const char*)x,"ok")){fprintf(stderr,"integrity check failed\n");return 1;}ck(d,sqlite3_step(t),DONE);ck(d,sqlite3_finalize(t),OK);t=prep(d,"SELECT count(*) FROM kv");ck(d,sqlite3_step(t),ROW);uint64_t count=(uint64_t)sqlite3_column_int64(t,0);if(count!=n)return 1;ck(d,sqlite3_finalize(t),OK);double verify=now()-vr;struct rusage ru;getrusage(RUSAGE_SELF,&ru);printf("{\"sqlite_version\":\"%s\",\"records\":%llu,\"record_bytes\":64,\"page_size\":4096,\"queries\":%d,\"insert_seconds\":%.6f,\"inserts_per_second\":%.2f,\"lookup_p50_us\":%.3f,\"lookup_p95_us\":%.3f,\"lookup_p99_us\":%.3f,\"lookup_max_us\":%.3f,\"reopen_us\":%.3f,\"verified_records\":%llu,\"verify_seconds\":%.6f,\"file_bytes\":%llu,\"peak_rss_kib\":%ld}\n",sqlite3_libversion(),(unsigned long long)n,q,sec,n/sec,pct(times,q,50),pct(times,q,95),pct(times,q,99),times[q-1],reopen,(unsigned long long)count,verify,(unsigned long long)st.st_size,ru.ru_maxrss);free(times);ck(d,sqlite3_close(d),OK);return 0;}
