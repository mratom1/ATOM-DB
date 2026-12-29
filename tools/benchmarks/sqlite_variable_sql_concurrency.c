#define _GNU_SOURCE
#include <sqlite3.h>
#include <stdint.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <pthread.h>
#include <time.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/resource.h>
#include <unistd.h>

#define LOOKUPS 10000
static uint64_t n,m,stride;
static char path[4096];
static pthread_barrier_t start_gate,end_gate;
static void fail(sqlite3 *db,const char *msg){fprintf(stderr,"%s: %s\n",msg,db?sqlite3_errmsg(db):"");abort();}
static long double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return (long double)t.tv_sec+t.tv_nsec/1000000000.0L;}
static uint64_t splitmix(uint64_t *x){*x+=UINT64_C(0x9e3779b97f4a7c15);uint64_t z=*x;z=(z^(z>>30))*UINT64_C(0xbf58476d1ce4e5b9);z=(z^(z>>27))*UINT64_C(0x94d049bb133111eb);return z^(z>>31);}
struct row{int64_t group;char label[96];uint8_t payload[512];int len;};
static struct row make_row(uint64_t id,int changed){
 struct row r;uint64_t seed=id^(changed?UINT64_C(0x165667b19e3779f9):UINT64_C(0xa5a55a5af1f20d17));r.group=splitmix(&seed)%1024;r.len=48+splitmix(&seed)%464;
 snprintf(r.label,sizeof r.label,"မြန်မာ-%"PRIu64"-%d",id,changed);
 for(int i=0;i<r.len;){uint64_t x=splitmix(&seed);for(int j=0;j<8&&i<r.len;j++,i++)r.payload[i]=(uint8_t)(x>>(8*j));}return r;
}
static void exec_sql(sqlite3 *db,const char *q){if(sqlite3_exec(db,q,NULL,NULL,NULL)!=SQLITE_OK)fail(db,q);}
static sqlite3_stmt *prepare(sqlite3 *db,const char *q){sqlite3_stmt *s=NULL;if(sqlite3_prepare_v2(db,q,-1,&s,NULL)!=SQLITE_OK)fail(db,q);return s;}
static void check(sqlite3 *db,int rc,const char *where){if(rc!=SQLITE_OK)fail(db,where);}
static sqlite3 *open_db(int mode){sqlite3 *db=NULL;if(sqlite3_open_v2(path,&db,mode|SQLITE_OPEN_FULLMUTEX,NULL)!=SQLITE_OK)fail(db,"open");check(db,sqlite3_busy_timeout(db,60000),"busy timeout");exec_sql(db,"PRAGMA cache_size=-8192; PRAGMA mmap_size=0;");return db;}
static void bind_insert(sqlite3 *db,sqlite3_stmt *s,uint64_t id,struct row *r){check(db,sqlite3_bind_int64(s,1,(sqlite3_int64)id),"bind id");check(db,sqlite3_bind_int64(s,2,r->group),"bind group");check(db,sqlite3_bind_text(s,3,r->label,-1,SQLITE_TRANSIENT),"bind label");check(db,sqlite3_bind_blob(s,4,r->payload,r->len,SQLITE_TRANSIENT),"bind payload");}
static void step_done(sqlite3 *db,sqlite3_stmt *s){if(sqlite3_step(s)!=SQLITE_DONE)fail(db,"write");check(db,sqlite3_reset(s),"reset");check(db,sqlite3_clear_bindings(s),"clear");}
static void verify_row(sqlite3 *db,sqlite3_stmt *s,uint64_t id,int changed){
 struct row r=make_row(id,changed);
 if(sqlite3_column_int64(s,0)!=(sqlite3_int64)id||sqlite3_column_int64(s,1)!=r.group||sqlite3_column_bytes(s,2)!=(int)strlen(r.label)||memcmp(sqlite3_column_text(s,2),r.label,strlen(r.label))||
    sqlite3_column_bytes(s,3)!=r.len||memcmp(sqlite3_column_blob(s,3),r.payload,r.len))fail(db,"exact value mismatch");
}
static void integrity(sqlite3 *db){sqlite3_stmt*s=prepare(db,"PRAGMA integrity_check");if(sqlite3_step(s)!=SQLITE_ROW||strcmp((const char*)sqlite3_column_text(s,0),"ok")||sqlite3_step(s)!=SQLITE_DONE)fail(db,"integrity");sqlite3_finalize(s);}
static int is_deleted(uint64_t k){return k<n&&k>=1&&(k-1)%(2*stride)==0&&(k-1)/(2*stride)<m;}
static int is_updated(uint64_t k){return k<n&&k%(2*stride)==0&&k/(2*stride)<m;}
static void verify_all(sqlite3 *db,int mutated){
 sqlite3_stmt*s=prepare(db,"SELECT id,group_id,label,payload FROM events ORDER BY id");uint64_t id=0,count=0;
 while(sqlite3_step(s)==SQLITE_ROW){
  if(mutated)while(is_deleted(id))id++;
  verify_row(db,s,id,mutated&&is_updated(id));id++;count++;
 }
 if(sqlite3_errcode(db)!=SQLITE_DONE||count!=n||id!=n+(mutated?m:0))fail(db,"verification count");
 sqlite3_finalize(s);integrity(db);
}
static int cmp_double(const void*a,const void*b){double x=*(const double*)a,y=*(const double*)b;return (x>y)-(x<y);}
static void stats(const char*label,double *v,size_t len){qsort(v,len,sizeof(double),cmp_double);printf("%s_us p50=%.3f p95=%.3f p99=%.3f max=%.3f\n",label,v[(len*50+99)/100-1],v[(len*95+99)/100-1],v[(len*99+99)/100-1],v[len-1]);}
struct reader{uint64_t seed;double times[LOOKUPS];};
static void *reader(void*arg){
 struct reader*r=arg;sqlite3*db=open_db(SQLITE_OPEN_READONLY);exec_sql(db,"BEGIN; PRAGMA query_only=ON");
 sqlite3_stmt*s=prepare(db,"SELECT id,group_id,label,payload FROM events WHERE id=?");
 // First query establishes the original WAL read snapshot before writer starts.
 check(db,sqlite3_bind_int64(s,1,0),"pin snapshot");if(sqlite3_step(s)!=SQLITE_ROW)fail(db,"pin");verify_row(db,s,0,0);check(db,sqlite3_reset(s),"reset pin");
 pthread_barrier_wait(&start_gate);
 for(int i=0;i<LOOKUPS;i++){uint64_t id=splitmix(&r->seed)%n;long double t=now();check(db,sqlite3_bind_int64(s,1,id),"bind reader");if(sqlite3_step(s)!=SQLITE_ROW)fail(db,"missing old snapshot");
 struct row materialized;materialized.group=sqlite3_column_int64(s,1);const unsigned char*lab=sqlite3_column_text(s,2);int ll=sqlite3_column_bytes(s,2);
 if(ll<0||ll>=96)fail(db,"label length");memcpy(materialized.label,lab,ll);materialized.label[ll]=0;materialized.len=sqlite3_column_bytes(s,3);
 if(materialized.len<0||materialized.len>512)fail(db,"payload length");memcpy(materialized.payload,sqlite3_column_blob(s,3),materialized.len);
 sqlite3_int64 actual=sqlite3_column_int64(s,0);
 if(sqlite3_step(s)!=SQLITE_DONE)fail(db,"extra row");check(db,sqlite3_reset(s),"reader reset");
 r->times[i]=(double)((now()-t)*1000000.0L);
 struct row expected=make_row(id,0);if(actual!=(sqlite3_int64)id||materialized.group!=expected.group||strcmp(materialized.label,expected.label)||materialized.len!=expected.len||memcmp(materialized.payload,expected.payload,expected.len))fail(db,"snapshot changed");
 }
 // Keep the pinned reader until the writer's final physical-size sample.
 pthread_barrier_wait(&end_gate);sqlite3_finalize(s);exec_sql(db,"ROLLBACK");sqlite3_close(db);return NULL;
}
static uint64_t fsize(const char*base,const char*suffix){char p[4200];snprintf(p,sizeof p,"%s%s",base,suffix);struct stat s;if(stat(p,&s))return 0;return s.st_size;}
static void size_report(const char*label){uint64_t a=fsize(path,""),b=fsize(path,"-wal"),c=fsize(path,"-shm");printf("%s_main_bytes=%"PRIu64" %s_wal_bytes=%"PRIu64" %s_shm_bytes=%"PRIu64" %s_total_bytes=%"PRIu64"\n",label,a,label,b,label,c,label,a+b+c);}
int main(int argc,char**argv){
 if(argc!=4){fprintf(stderr,"sqlite_bench RECORDS SCRATCH MUTATION_TRIPLETS\n");return 2;}
 n=strtoull(argv[1],NULL,10);m=strtoull(argv[3],NULL,10);
 if(n<1024||n>1000000000||m<1||m>100000||n<2*m)return 2;stride=n/(2*m);
 struct statvfs fs;if(statvfs(argv[2],&fs)||(long double)fs.f_bavail*fs.f_frsize<n*1024.0L+256*1024*1024.0L){fprintf(stderr,"insufficient free scratch storage\n");return 2;}
 char dir[4096];if(snprintf(dir,sizeof dir,"%s/sqlite-variable-XXXXXX",argv[2])>=sizeof dir-1||!mkdtemp(dir))return 2;
 if(snprintf(path,sizeof path,"%s/events.sqlite",dir)>=sizeof path-1)return 2;
 long double all=now();sqlite3*db=open_db(SQLITE_OPEN_READWRITE|SQLITE_OPEN_CREATE);
 exec_sql(db,"PRAGMA page_size=4096; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA wal_autocheckpoint=0;");
 exec_sql(db,"CREATE TABLE events(id INTEGER PRIMARY KEY, group_id INTEGER NOT NULL, label TEXT NOT NULL, payload BLOB NOT NULL);");
 sqlite3_stmt*ins=prepare(db,"INSERT INTO events VALUES(?,?,?,?)");
 long double t=now();exec_sql(db,"BEGIN");for(uint64_t i=0;i<n;i++){struct row r=make_row(i,0);bind_insert(db,ins,i,&r);step_done(db,ins);}exec_sql(db,"COMMIT");double insert_s=now()-t;
 t=now();exec_sql(db,"CREATE INDEX ix_group ON events(group_id)");double index_s=now()-t;sqlite3_finalize(ins);
 exec_sql(db,"PRAGMA wal_checkpoint(TRUNCATE)");size_report("before");
 sqlite3_close(db);db=open_db(SQLITE_OPEN_READWRITE);exec_sql(db,"PRAGMA synchronous=FULL; PRAGMA wal_autocheckpoint=0;");
 t=now();verify_all(db,0);double initial_verify=now()-t;
 struct reader readers[2];readers[0].seed=501;readers[1].seed=502;pthread_t th[2];
 pthread_barrier_init(&start_gate,NULL,3);pthread_barrier_init(&end_gate,NULL,3);
 for(int i=0;i<2;i++)if(pthread_create(&th[i],NULL,reader,&readers[i]))fail(db,"thread create");
 sqlite3_stmt*upd=prepare(db,"UPDATE events SET group_id=?,label=?,payload=? WHERE id=?");
 sqlite3_stmt*del=prepare(db,"DELETE FROM events WHERE id=?");ins=prepare(db,"INSERT INTO events VALUES(?,?,?,?)");
 double *writes=malloc(((m+99)/100)*sizeof(double));size_t batches=0;t=now();pthread_barrier_wait(&start_gate);
 for(uint64_t batch=0;batch<m;batch+=100){
  long double commit=now();exec_sql(db,"BEGIN IMMEDIATE");
  for(uint64_t j=batch;j<m&&j<batch+100;j++){
   uint64_t id=2*j*stride;struct row r=make_row(id,1);check(db,sqlite3_bind_int64(upd,1,r.group),"update group");check(db,sqlite3_bind_text(upd,2,r.label,-1,SQLITE_TRANSIENT),"update label");check(db,sqlite3_bind_blob(upd,3,r.payload,r.len,SQLITE_TRANSIENT),"update blob");check(db,sqlite3_bind_int64(upd,4,id),"update id");step_done(db,upd);
   check(db,sqlite3_bind_int64(del,1,id+1),"delete id");step_done(db,del);
   struct row fresh=make_row(n+j,0);bind_insert(db,ins,n+j,&fresh);step_done(db,ins);
  }
  exec_sql(db,"COMMIT");writes[batches++]=(now()-commit)*1000000.0L;
 }
 double writer_s=now()-t;size_report("pinned_after");pthread_barrier_wait(&end_gate);
 for(int i=0;i<2;i++)pthread_join(th[i],NULL);double concurrent_s=now()-t;
 sqlite3_finalize(upd);sqlite3_finalize(del);sqlite3_finalize(ins);exec_sql(db,"PRAGMA wal_checkpoint(TRUNCATE)");
 size_report("checkpoint_after");sqlite3_close(db);
 db=open_db(SQLITE_OPEN_READONLY);t=now();verify_all(db,1);double final_verify=now()-t;sqlite3_close(db);
 struct rusage ru;getrusage(RUSAGE_SELF,&ru);
 printf("sqlite_version=%s records=%"PRIu64" mutation_triplets=%"PRIu64" final_verified=%"PRIu64" old_snapshot_reads=20000 encryption=off synchronous=FULL journal=WAL cache_kib_per_connection=8192\n",sqlite3_libversion(),n,m,n);
 printf("bulk_s=%.6f index_s=%.6f initial_verify_s=%.6f write_s=%.6f concurrent_wall_s=%.6f final_verify_s=%.6f total_wall_s=%.6Lf peak_rss_kib=%ld\n",insert_s,index_s,initial_verify,writer_s,concurrent_s,final_verify,now()-all,ru.ru_maxrss);
 stats("batch_commit",writes,batches);stats("snapshot_reader_0",readers[0].times,LOOKUPS);stats("snapshot_reader_1",readers[1].times,LOOKUPS);free(writes);
 char f[4200];for(int i=0;i<3;i++){snprintf(f,sizeof f,"%s%s",path,i==1?"-wal":i==2?"-shm":"");unlink(f);}rmdir(dir);return 0;
}
