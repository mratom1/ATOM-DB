#include "atomdb.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static void check(int32_t rc){if(rc){uint8_t b[1024];atomdb_last_error(b,sizeof b);fprintf(stderr,"ATOM DB: %s\n",b);exit(1);}}
static int32_t row(void*u,const atomdb_event*e){
 (void)u;if(e->kind==ATOMDB_ROW&&e->count==2){printf("id=%llu note=",(unsigned long long)e->values[0].unsigned_value);fwrite(e->values[1].bytes,1,e->values[1].len,stdout);puts("");}return 0;
}
int main(int argc,char**argv){
 const char*pw=getenv("ATOMDB_DEMO_PASSWORD");if(argc!=2||!pw||!*pw){fprintf(stderr,"Usage: ATOMDB_DEMO_PASSWORD=... quickstart NEW.atomdb\n");return 1;}
 atomdb_handle db=0;check(atomdb_open((const uint8_t*)argv[1],strlen(argv[1]),ATOMDB_CREATE|ATOMDB_RELATIONAL|ATOMDB_ENCRYPTED,0,(const uint8_t*)pw,strlen(pw),NULL,0,&db));
 const char*create="CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)";
 check(atomdb_sql(db,(const uint8_t*)create,strlen(create),NULL,0,NULL,NULL));
 atomdb_value values[2]={0};values[0].tag=ATOMDB_UNSIGNED;values[0].unsigned_value=1;values[1].tag=ATOMDB_TEXT;const char*note="မြန်မာ";values[1].bytes=(const uint8_t*)note;values[1].len=strlen(note);
 const char*insert="INSERT INTO notes VALUES(?,?)";check(atomdb_sql(db,(const uint8_t*)insert,strlen(insert),values,2,NULL,NULL));
 const char*query="SELECT id,note FROM notes WHERE id=?";check(atomdb_sql_read_only(db,(const uint8_t*)query,strlen(query),values,1,ATOMDB_BASE_TYPES,row,NULL));
 uint64_t t=0,r=0;check(atomdb_check(db,&t,&r));if(t!=1||r!=1)return 2;check(atomdb_close(db));return 0;
}
