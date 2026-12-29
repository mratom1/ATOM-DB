#include "../../include/atomdb.h"
#include <stdlib.h>
#include <stdint.h>
int32_t atomdb_go_sql(atomdb_handle h,const uint8_t *sql,size_t n,const atomdb_value *v,size_t count,uintptr_t handle,int readonly,int remote,uint32_t rows,uint32_t bytes,int atomic);
void atomdb_go_wipe(void *p,size_t n);
