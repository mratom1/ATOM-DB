#include "atomdb.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
#define B(s) ((const uint8_t *)(s)), (sizeof(s)-1)
static unsigned raws, rows, commits;
static int32_t raw_cb(void *u,uint64_t key,const uint8_t *p,size_t n) {
 (void)u; assert(key==UINT64_MAX && n==3 && memcmp(p,"abc",3)==0); raws++; return 0;
}
static int32_t sql_cb(void *u,const atomdb_event *e) {
 (void)u;
 if(e->kind==ATOMDB_ROW){assert(e->count==2); assert(e->values[0].tag==ATOMDB_UNSIGNED); assert(e->values[0].unsigned_value==UINT64_MAX);
 assert(e->values[1].tag==ATOMDB_TEXT && e->values[1].len==strlen("မြန်မာ") && memcmp(e->values[1].bytes,"မြန်မာ",strlen("မြန်မာ"))==0); rows++;}
 if(e->kind==ATOMDB_TRANSACTION) commits++;
 return 0;
}
static unsigned uuid_rows;
static const uint8_t uuid_fixture[16]={0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,255};
static int32_t uuid_cb(void *u,const atomdb_event *e){
 (void)u;
 if(e->kind==ATOMDB_ROW){assert(e->count==1&&e->values[0].tag==ATOMDB_UUID&&e->values[0].len==16);assert(memcmp(e->values[0].bytes,uuid_fixture,16)==0);uuid_rows++;}
 return 0;
}
static unsigned decimal_rows;
static const uint8_t decimal_fixture[17]={0x39,0x30,0,0,0,0,0,0,0,0,0,0,0,0,0,0,2};
static int32_t decimal_cb(void *u,const atomdb_event *e){
 (void)u;
 if(e->kind==ATOMDB_ROW){assert(e->count==1&&e->values[0].tag==ATOMDB_DECIMAL&&e->values[0].len==17);assert(memcmp(e->values[0].bytes,decimal_fixture,17)==0);decimal_rows++;}
 return 0;
}
static unsigned temporal_rows;
static int32_t temporal_cb(void *u,const atomdb_event *e){
 (void)u;
 if(e->kind==ATOMDB_ROW){assert(e->count==3&&e->values[0].tag==ATOMDB_DATE&&e->values[0].integer==-1&&e->values[1].tag==ATOMDB_TIME&&e->values[1].unsigned_value==UINT64_C(86399999999)&&e->values[2].tag==ATOMDB_TIMESTAMP&&e->values[2].integer==-1);temporal_rows++;}
 return 0;
}
static unsigned json_rows;
static const char json_fixture[]="{\"မြန်မာ\":\"စာ\",\"n\":123456789012345678901234567890.0,\"n\":2}";
static int32_t json_cb(void *u,const atomdb_event *e){
 (void)u;if(e->kind==ATOMDB_ROW){assert(e->count==1&&e->values[0].tag==ATOMDB_JSON&&e->values[0].len==sizeof(json_fixture)-1&&!memcmp(e->values[0].bytes,json_fixture,sizeof(json_fixture)-1));json_rows++;}return 0;
}
static unsigned auto_rows;
static int32_t auto_cb(void *u,const atomdb_event *e){
 (void)u;if(e->kind==ATOMDB_ROW){assert(e->count==1&&e->values[0].tag==ATOMDB_UNSIGNED&&e->values[0].unsigned_value==3);auto_rows++;}return 0;
}
static int32_t cancel(void *u,const atomdb_event *e){(void)u;return e->kind==ATOMDB_AFFECTED;}
static void ok(int32_t rc){if(rc){uint8_t buf[512];atomdb_last_error(buf,sizeof(buf));fprintf(stderr,"%d: %s\n",rc,buf);assert(!rc);}}
static void pq_smoke(const char *base){
 uint8_t p[ATOMDB_PQ_PUBLIC_KEY_BYTES],k[ATOMDB_PQ_PRIVATE_KEY_BYTES],q[ATOMDB_PQ_PUBLIC_KEY_BYTES],n[ATOMDB_PQ_PRIVATE_KEY_BYTES],a[ATOMDB_ROLLBACK_ANCHOR_BYTES],b[ATOMDB_ROLLBACK_ANCHOR_BYTES];
 atomdb_handle h=0;uint64_t g=0,t=0,r=0;char path[4096];int len=snprintf(path,sizeof path,"%s.pq",base);
 assert(len>0&&(size_t)len<sizeof path);
 ok(atomdb_pq_owner_keypair(p,sizeof p,k,sizeof k));ok(atomdb_pq_owner_keypair(q,sizeof q,n,sizeof n));
 ok(atomdb_pq_only_create((const uint8_t*)path,(size_t)len,1,4096,p,sizeof p,&h));
 ok(atomdb_sql(h,B("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT)"),NULL,0,NULL,NULL));
 ok(atomdb_relational_generation(h,&g));uint64_t initial=g;
 atomdb_value vals[4]={{.tag=ATOMDB_UNSIGNED,.unsigned_value=1},{.tag=ATOMDB_TEXT,.bytes=(const uint8_t*)"မြန်မာ",.len=sizeof("မြန်မာ")-1},{.tag=ATOMDB_UNSIGNED,.unsigned_value=2},{.tag=ATOMDB_TEXT,.bytes=(const uint8_t*)"hello",.len=5}};
 ok(atomdb_sql_batch_with_types(h,B("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)"),vals,4,ATOMDB_JSON_TYPES,NULL,NULL));
 ok(atomdb_relational_generation(h,&g));assert(g==initial+1);
 vals[0].unsigned_value=3;vals[2].unsigned_value=1;
 assert(atomdb_sql_batch_with_types(h,B("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)"),vals,4,ATOMDB_JSON_TYPES,NULL,NULL)!=ATOMDB_OK);
 ok(atomdb_relational_generation(h,&g));assert(g==initial+1);
 ok(atomdb_capture_rollback_anchor(h,a,sizeof a));ok(atomdb_close(h));
 assert(atomdb_open((const uint8_t*)path,(size_t)len,ATOMDB_RELATIONAL|ATOMDB_ENCRYPTED,0,B("wrong"),NULL,0,&h)!=ATOMDB_OK);
 ok(atomdb_pq_only_open_anchored((const uint8_t*)path,(size_t)len,1,p,sizeof p,k,sizeof k,a,sizeof a,&h));
 ok(atomdb_pq_only_rotate(h,q,sizeof q,&g));assert(g==1);ok(atomdb_capture_rollback_anchor(h,b,sizeof b));ok(atomdb_close(h));
 assert(atomdb_pq_only_open_anchored((const uint8_t*)path,(size_t)len,1,p,sizeof p,k,sizeof k,b,sizeof b,&h)!=ATOMDB_OK);
 assert(atomdb_pq_only_open_anchored((const uint8_t*)path,(size_t)len,1,q,sizeof q,n,sizeof n,a,sizeof a,&h)!=ATOMDB_OK);
 ok(atomdb_pq_only_open_anchored((const uint8_t*)path,(size_t)len,1,q,sizeof q,n,sizeof n,b,sizeof b,&h));ok(atomdb_check(h,&t,&r));assert(t==1&&r==2);
 char fresh[4096];int f=snprintf(fresh,sizeof fresh,"%s.fresh",path);assert(f>0&&(size_t)f<sizeof fresh);
 ok(atomdb_pq_fresh_copy(h,(const uint8_t*)fresh,(size_t)f,p,sizeof p,k,sizeof k,a,sizeof a));
 assert(atomdb_pq_fresh_copy(h,(const uint8_t*)fresh,(size_t)f,p,sizeof p,k,sizeof k,a,sizeof a)!=ATOMDB_OK);
 ok(atomdb_close(h));ok(atomdb_pq_only_open_anchored((const uint8_t*)fresh,(size_t)f,1,p,sizeof p,k,sizeof k,a,sizeof a,&h));ok(atomdb_check(h,&t,&r));assert(t==1&&r==2);ok(atomdb_close(h));
 volatile uint8_t *w=k,*z=n;for(size_t i=0;i<sizeof k;i++){w[i]=0;z[i]=0;}
 puts("C ABI mandatory PQ-only atomic rollback and owner rotation passed");
}
int main(int argc,char **argv){
 assert(argc==3 && atomdb_abi_version()==1); atomdb_handle h=0; uint64_t t=0,r=0;
 ok(atomdb_open((uint8_t*)argv[1],strlen(argv[1]),ATOMDB_CREATE|ATOMDB_ENCRYPTED,0,B("fixture-only"),NULL,0,&h));
 ok(atomdb_raw_put(h,UINT64_MAX,B("abc"))); ok(atomdb_raw_get(h,UINT64_MAX,raw_cb,NULL)); ok(atomdb_raw_scan(h,0,UINT64_MAX,raw_cb,NULL));
 assert(raws==2); ok(atomdb_check(h,&t,&r)); assert(t==0&&r==1); ok(atomdb_close(h)); assert(atomdb_close(h)==ATOMDB_INVALID);
 assert(atomdb_open((uint8_t*)argv[1],strlen(argv[1]),ATOMDB_ENCRYPTED,0,B("wrong"),NULL,0,&h)!=ATOMDB_OK && h==0);
 ok(atomdb_open((uint8_t*)argv[1],strlen(argv[1]),ATOMDB_ENCRYPTED,0,B("fixture-only"),NULL,0,&h));
 ok(atomdb_raw_delete(h,UINT64_MAX));assert(atomdb_raw_get(h,UINT64_MAX,raw_cb,NULL)==ATOMDB_NOT_FOUND);ok(atomdb_close(h));
 ok(atomdb_open((uint8_t*)argv[2],strlen(argv[2]),ATOMDB_CREATE|ATOMDB_RELATIONAL|ATOMDB_ENCRYPTED,0,B("fixture-only"),NULL,0,&h));
 ok(atomdb_sql(h,B("CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT)"),NULL,0,NULL,NULL));
 atomdb_value v[2]={{.tag=ATOMDB_UNSIGNED,.unsigned_value=UINT64_MAX},{.tag=ATOMDB_TEXT,.bytes=(const uint8_t*)"မြန်မာ",.len=sizeof("မြန်မာ")-1}};
 ok(atomdb_sql(h,B("INSERT INTO words VALUES (?, ?)"),v,2,NULL,NULL));
 ok(atomdb_sql(h,B("SELECT * FROM words WHERE id = ?"),v,1,sql_cb,NULL));
 assert(rows==1 && commits==1);
 ok(atomdb_relational_get(h,B("words"),UINT64_MAX,ATOMDB_BASE_TYPES,sql_cb,NULL));
 assert(rows==2 && commits==1);
 assert(atomdb_relational_get(h,B("words"),0,ATOMDB_BASE_TYPES,sql_cb,NULL)==ATOMDB_NOT_FOUND);
 assert(atomdb_relational_get(h,B("missing"),0,ATOMDB_BASE_TYPES,sql_cb,NULL)==ATOMDB_INVALID);
 assert(rows==2 && commits==1);
 assert(atomdb_sql(h,B("DELETE FROM words WHERE id = ?"),v,1,cancel,NULL)==ATOMDB_CANCELLED);
 ok(atomdb_sql_v2(h,B("ALTER TABLE words ADD COLUMN uid UUID"),NULL,0,NULL,NULL));
 atomdb_value uv={.tag=ATOMDB_UUID,.bytes=uuid_fixture,.len=16};
 assert(atomdb_sql(h,B("UPDATE words SET uid=? WHERE id=18446744073709551615"),&uv,1,NULL,NULL)==ATOMDB_INVALID);
 ok(atomdb_sql_v2(h,B("UPDATE words SET uid=? WHERE id=18446744073709551615"),&uv,1,NULL,NULL));
 assert(atomdb_sql(h,B("SELECT uid FROM words"),NULL,0,uuid_cb,NULL)==ATOMDB_INVALID);
 ok(atomdb_sql_v2(h,B("SELECT uid FROM words"),NULL,0,uuid_cb,NULL));assert(uuid_rows==1);
 ok(atomdb_sql_with_types(h,B("ALTER TABLE words ADD COLUMN money DECIMAL"),NULL,0,ATOMDB_DECIMAL_TYPES,NULL,NULL));
 atomdb_value dv={.tag=ATOMDB_DECIMAL,.bytes=decimal_fixture,.len=17};
 assert(atomdb_sql_v2(h,B("UPDATE words SET money=? WHERE id=18446744073709551615"),&dv,1,NULL,NULL)==ATOMDB_INVALID);
 ok(atomdb_sql_with_types(h,B("UPDATE words SET money=? WHERE id=18446744073709551615"),&dv,1,ATOMDB_DECIMAL_TYPES,NULL,NULL));
 assert(atomdb_sql_v2(h,B("SELECT money FROM words"),NULL,0,decimal_cb,NULL)==ATOMDB_INVALID);
 ok(atomdb_sql_with_types(h,B("SELECT money FROM words"),NULL,0,ATOMDB_DECIMAL_TYPES,decimal_cb,NULL));assert(decimal_rows==1);
 ok(atomdb_sql_with_types(h,B("ALTER TABLE words ADD COLUMN day DATE; ALTER TABLE words ADD COLUMN clock TIME; ALTER TABLE words ADD COLUMN stamp TIMESTAMP"),NULL,0,ATOMDB_TEMPORAL_TYPES,NULL,NULL));
 atomdb_value tv[3]={{.tag=ATOMDB_DATE,.integer=-1},{.tag=ATOMDB_TIME,.unsigned_value=UINT64_C(86399999999)},{.tag=ATOMDB_TIMESTAMP,.integer=-1}};
 assert(atomdb_sql_with_types(h,B("UPDATE words SET day=?,clock=?,stamp=? WHERE id=18446744073709551615"),tv,3,ATOMDB_DECIMAL_TYPES,NULL,NULL)==ATOMDB_INVALID);
 ok(atomdb_sql_with_types(h,B("UPDATE words SET day=?,clock=?,stamp=? WHERE id=18446744073709551615"),tv,3,ATOMDB_TEMPORAL_TYPES,NULL,NULL));
 ok(atomdb_sql_with_types(h,B("SELECT day,clock,stamp FROM words"),NULL,0,ATOMDB_TEMPORAL_TYPES,temporal_cb,NULL));assert(temporal_rows==1);
 ok(atomdb_sql_with_types(h,B("ALTER TABLE words ADD COLUMN doc JSON"),NULL,0,ATOMDB_JSON_TYPES,NULL,NULL));
 atomdb_value jv={.tag=ATOMDB_JSON,.bytes=(const uint8_t*)json_fixture,.len=sizeof(json_fixture)-1};
 assert(atomdb_sql_with_types(h,B("UPDATE words SET doc=? WHERE id=18446744073709551615"),&jv,1,ATOMDB_TEMPORAL_TYPES,NULL,NULL)==ATOMDB_INVALID);
 ok(atomdb_sql_with_types(h,B("UPDATE words SET doc=? WHERE id=18446744073709551615"),&jv,1,ATOMDB_JSON_TYPES,NULL,NULL));
 assert(atomdb_sql_with_types(h,B("SELECT doc FROM words"),NULL,0,ATOMDB_TEMPORAL_TYPES,json_cb,NULL)==ATOMDB_INVALID);
 ok(atomdb_sql_with_types(h,B("SELECT doc FROM words"),NULL,0,ATOMDB_JSON_TYPES,json_cb,NULL));assert(json_rows==1);
 ok(atomdb_check(h,&t,&r)); assert(t==1&&r==1);
 ok(atomdb_sql(h,B("CREATE TABLE auto_rows(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v TEXT); INSERT INTO auto_rows(v) VALUES('one'),('two'); DELETE FROM auto_rows WHERE id=2; INSERT INTO auto_rows(v) VALUES('three')"),NULL,0,NULL,NULL));
 ok(atomdb_sql(h,B("SELECT id FROM auto_rows WHERE v='three'"),NULL,0,auto_cb,NULL));assert(auto_rows==1);
 ok(atomdb_sql_read_only(h,B("SHOW TABLES"),NULL,0,ATOMDB_JSON_TYPES,NULL,NULL));
 assert(atomdb_sql_read_only(h,B("DELETE FROM auto_rows WHERE id=3"),NULL,0,ATOMDB_JSON_TYPES,NULL,NULL)==ATOMDB_INVALID);
 char archive[4096],restored[4096];
 int an=snprintf(archive,sizeof archive,"%s.backup",argv[2]),rn=snprintf(restored,sizeof restored,"%s.restore",argv[2]);
 assert(an>0&&rn>0&&(size_t)an<sizeof archive&&(size_t)rn<sizeof restored);
 ok(atomdb_rel_backup(h,(const uint8_t*)archive,(size_t)an,B("archive-fixture"),NULL,0));
 assert(atomdb_restore_encrypted((const uint8_t*)archive,(size_t)an,(const uint8_t*)restored,(size_t)rn,B("wrong"),NULL,0,B("restore-fixture"),NULL,0)!=ATOMDB_OK);
 ok(atomdb_restore_encrypted((const uint8_t*)archive,(size_t)an,(const uint8_t*)restored,(size_t)rn,B("archive-fixture"),NULL,0,B("restore-fixture"),NULL,0));
 ok(atomdb_check(h,&t,&r));assert(t==2&&r==3);ok(atomdb_close(h));
 ok(atomdb_open((const uint8_t*)restored,(size_t)rn,ATOMDB_RELATIONAL|ATOMDB_ENCRYPTED,0,B("restore-fixture"),NULL,0,&h));
 ok(atomdb_check(h,&t,&r));assert(t==2&&r==3);ok(atomdb_close(h));
 if(atomdb_pq_owner_capability()==3)pq_smoke(argv[2]);
 puts("C ABI smoke passed");return 0;
}
