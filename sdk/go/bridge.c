#include "bridge.h"
extern int32_t atomdbGoEvent(uintptr_t,atomdb_event *);
static int32_t bridge(void *user,const atomdb_event *e){
    return atomdbGoEvent((uintptr_t)user,(atomdb_event *)e);
}
int32_t atomdb_go_sql(atomdb_handle h,const uint8_t *sql,size_t n,const atomdb_value *v,size_t count,uintptr_t handle,int readonly,int remote,uint32_t rows,uint32_t bytes,int atomic){
    atomdb_sql_callback cb=handle?bridge:NULL;
    if(atomic)return atomdb_sql_batch_with_types(h,sql,n,v,count,ATOMDB_BASE_TYPES,cb,(void*)handle);
    if(remote)return readonly?atomdb_remote_query(h,sql,n,v,count,ATOMDB_BASE_TYPES,rows,bytes,cb,(void*)handle):atomdb_remote_sql(h,sql,n,v,count,ATOMDB_BASE_TYPES,rows,bytes,cb,(void*)handle);
    return readonly?atomdb_sql_read_only(h,sql,n,v,count,ATOMDB_BASE_TYPES,cb,(void*)handle):
        atomdb_sql(h,sql,n,v,count,cb,(void*)handle);
}
void atomdb_go_wipe(void *p,size_t n){volatile unsigned char *v=(volatile unsigned char*)p;while(n--)*v++=0;}
