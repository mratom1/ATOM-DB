#include "atomdb.h"
#include <assert.h>
#include <string.h>
#include <stdio.h>
#define B(s) ((const uint8_t*)(s)),(sizeof(s)-1)
static char text[8000];static int rows=0;
static int32_t result(void *u,const atomdb_event *e){(void)u;if(e->kind==ATOMDB_ROW){assert(e->count==1&&e->values[0].tag==ATOMDB_TEXT&&e->values[0].len==sizeof text&&!memcmp(e->values[0].bytes,text,sizeof text));rows++;}return 0;}
static void ok(int32_t rc){if(rc){uint8_t buf[512];atomdb_last_error(buf,sizeof buf);fprintf(stderr,"%s\n",buf);assert(!rc);}}
int main(int argc,char **argv){assert(argc==2&&atomdb_pq_compression_capability()==1);uint8_t p[ATOMDB_PQ_PUBLIC_KEY_BYTES],k[ATOMDB_PQ_PRIVATE_KEY_BYTES],a[ATOMDB_ROLLBACK_ANCHOR_BYTES];atomdb_handle h=0;memset(text,'A',sizeof text);
 ok(atomdb_pq_owner_keypair(p,sizeof p,k,sizeof k));ok(atomdb_pq_only_create((const uint8_t*)argv[1],strlen(argv[1]),2,16384,p,sizeof p,&h));
 ok(atomdb_sql(h,B("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT NOT NULL)"),NULL,0,NULL,NULL));
 atomdb_value v[2]={{.tag=ATOMDB_UNSIGNED,.unsigned_value=1},{.tag=ATOMDB_TEXT,.bytes=(uint8_t*)text,.len=sizeof text}};
 ok(atomdb_sql(h,B("INSERT INTO t VALUES(?,?)"),v,2,NULL,NULL));ok(atomdb_capture_rollback_anchor(h,a,sizeof a));ok(atomdb_close(h));
 ok(atomdb_pq_only_open_anchored((const uint8_t*)argv[1],strlen(argv[1]),1,p,sizeof p,k,sizeof k,a,sizeof a,&h));ok(atomdb_sql(h,B("SELECT v FROM t WHERE id=1"),NULL,0,result,NULL));assert(rows==1);ok(atomdb_close(h));
 volatile uint8_t *wipe=k;for(size_t i=0;i<sizeof k;i++)wipe[i]=0;puts("C ABI adaptive PQ create, exact row, anchored reopen PASS");return 0;}
