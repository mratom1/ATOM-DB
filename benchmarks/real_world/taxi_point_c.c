#define _POSIX_C_SOURCE 200809L
#include <stdint.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "atomdb.h"
/* SQLite's stable C ABI, minimal public declarations for this benchmark. */
typedef struct sqlite3 sqlite3;
typedef struct sqlite3_stmt sqlite3_stmt;
extern int sqlite3_open_v2(const char*,sqlite3**,int,const char*);
extern int sqlite3_close(sqlite3*);
extern int sqlite3_exec(sqlite3*,const char*,int(*)(void*,int,char**,char**),void*,char**);
extern int sqlite3_prepare_v2(sqlite3*,const char*,int,sqlite3_stmt**,const char**);
extern int sqlite3_bind_int64(sqlite3_stmt*,int,int64_t);
extern int sqlite3_step(sqlite3_stmt*);
extern int sqlite3_reset(sqlite3_stmt*);
extern int sqlite3_finalize(sqlite3_stmt*);
extern int sqlite3_column_count(sqlite3_stmt*);
extern int sqlite3_column_type(sqlite3_stmt*,int);
extern int64_t sqlite3_column_int64(sqlite3_stmt*,int);
extern double sqlite3_column_double(sqlite3_stmt*,int);
extern const unsigned char *sqlite3_column_text(sqlite3_stmt*,int);
extern const void *sqlite3_column_blob(sqlite3_stmt*,int);
extern int sqlite3_column_bytes(sqlite3_stmt*,int);
#define MAX_N 5000
typedef struct {uint64_t h; int rows; int bad;} digest;
static void hash(digest *d,const void *buf,size_t n){const unsigned char *b=buf;for(size_t i=0;i<n;i++){d->h^=b[i];d->h*=1099511628211ULL;}}
static void scalar(digest*d,uint64_t v,int kind){unsigned char k=(unsigned char)kind;hash(d,&k,1);hash(d,&v,8);}
static void span(digest*d,const void *p,size_t n,int kind){unsigned char k=(unsigned char)kind;uint64_t len=n;hash(d,&k,1);hash(d,&len,8);hash(d,p,n);}
static digest init(void){digest d={1469598103934665603ULL,0,0};return d;}
static int32_t row(void *u,const atomdb_event *e){
 digest*d=u;if(e->kind!=2)return 0;d->rows++;
 for(size_t i=0;i<e->count;i++){const atomdb_value*v=&e->values[i];uint64_t bits;
 switch(v->tag){
 case ATOMDB_NULL:scalar(d,0,0);break;
 case ATOMDB_INTEGER:case ATOMDB_TIMESTAMP:scalar(d,(uint64_t)v->integer,1);break;
 case ATOMDB_UNSIGNED:scalar(d,v->unsigned_value,1);break;
 case ATOMDB_REAL:memcpy(&bits,&v->real,8);scalar(d,bits,2);break;
 case ATOMDB_TEXT:span(d,v->bytes,v->len,3);break;
 case ATOMDB_BLOB:span(d,v->bytes,v->len,4);break;
 default:d->bad=1;return -1;
 }}return 0;
}
static digest read_sqlite(sqlite3_stmt*s,uint64_t id){
 digest d=init();if(sqlite3_reset(s)||sqlite3_bind_int64(s,1,(int64_t)id)||sqlite3_step(s)!=100){d.bad=1;return d;}
 d.rows++;
 for(int i=0;i<sqlite3_column_count(s);i++){uint64_t bits;double real;
 switch(sqlite3_column_type(s,i)){
 case 5:scalar(&d,0,0);break;
 case 1:scalar(&d,(uint64_t)sqlite3_column_int64(s,i),1);break;
 case 2:real=sqlite3_column_double(s,i);memcpy(&bits,&real,8);scalar(&d,bits,2);break;
 case 3:span(&d,sqlite3_column_text(s,i),(size_t)sqlite3_column_bytes(s,i),3);break;
 case 4:span(&d,sqlite3_column_blob(s,i),(size_t)sqlite3_column_bytes(s,i),4);break;
 default:d.bad=1;return d;
 }}
 if(sqlite3_step(s)!=101)d.bad=1;return d;
}
static uint64_t ns(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return (uint64_t)t.tv_sec*1000000000ULL+t.tv_nsec;}
static int cmp(const void*a,const void*b){uint64_t x=*(const uint64_t*)a,y=*(const uint64_t*)b;return x>y?1:x<y?-1:0;}
int main(int argc,char**argv){
 if(argc!=3&&argc!=5)return 2;int n=argc==5?atoi(argv[3]):2000;int cache=argc==5?atoi(argv[4]):0;if(n<1||n>MAX_N||cache<0||cache>64)return 2;const char*sql="SELECT * FROM trips WHERE id=?";const char*pw="public benchmark only";
 sqlite3*s=0;sqlite3_stmt*q=0;atomdb_handle h=0;
 if(sqlite3_open_v2(argv[1],&s,1,0))return 3;
 if(cache){char pragma[64];snprintf(pragma,sizeof(pragma),"PRAGMA cache_size=-%d",cache*1024);if(sqlite3_exec(s,pragma,0,0,0))return 3;}
 if(sqlite3_prepare_v2(s,sql,-1,&q,0))return 3;
 if(atomdb_open((const uint8_t*)argv[2],strlen(argv[2]),ATOMDB_RELATIONAL|ATOMDB_ENCRYPTED,0,(const uint8_t*)pw,strlen(pw),0,0,&h))return 4;
 if(cache&&atomdb_configure_buffers(h,(size_t)cache<<20,8U<<20))return 4;
 uint64_t ids[MAX_N],state=1827;for(int i=0;i<n;i++){state^=state<<13;state^=state>>7;state^=state<<17;ids[i]=1+state%3475226;}
 for(int pass=0;pass<2;pass++){uint64_t a[MAX_N],b[MAX_N];
 for(int i=0;i<n;i++){
 uint64_t t=ns();digest x=read_sqlite(q,ids[i]);a[i]=ns()-t;
 atomdb_value v={0};v.tag=ATOMDB_UNSIGNED;v.unsigned_value=ids[i];digest y=init();
 t=ns();int rc=atomdb_sql_with_types(h,(const uint8_t*)sql,strlen(sql),&v,1,0x1fff,row,&y);b[i]=ns()-t;
 if(rc||x.bad||y.bad||x.rows!=1||y.rows!=1||x.h!=y.h){fprintf(stderr,"mismatch or error at %d rc %d\n",i,rc);return 5;}
 }
 qsort(a,n,sizeof(*a),cmp);qsort(b,n,sizeof(*b),cmp);
 printf("{\"pass\":%d,\"exact\":%d,\"sqlite_p50_ms\":%.6f,\"sqlite_p95_ms\":%.6f,\"atom_p50_ms\":%.6f,\"atom_p95_ms\":%.6f}\n",pass,n,a[(n-1)/2]/1e6,a[(n*95+99)/100-1]/1e6,b[(n-1)/2]/1e6,b[(n*95+99)/100-1]/1e6);fflush(stdout);
 }
 atomdb_close(h);sqlite3_finalize(q);sqlite3_close(s);return 0;
}
