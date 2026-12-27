#include "bench.h"
#include <rocksdb/c.h>
#include <dirent.h>
static uint64_t size_dir(const char*p){DIR*d=opendir(p);assert_ok(d!=NULL,"open dir");struct dirent*e;uint64_t result=0;while((e=readdir(d))){if(e->d_name[0]=='.')continue;char buf[4096];snprintf(buf,sizeof(buf),"%s/%s",p,e->d_name);struct stat st;if(stat(buf,&st))exit(2);if(S_ISREG(st.st_mode))result+=st.st_size;else if(S_ISDIR(st.st_mode))result+=size_dir(buf);}closedir(d);return result;}
static void ck(char **err){if(*err){fprintf(stderr,"RocksDB: %s\n",*err);exit(2);}}
int main(int argc,char**argv){
 if(argc!=5)return 1;const char*p=argv[1];uint64_t n=strtoull(argv[2],0,10);int entropy=atoi(argv[3]),compress=atoi(argv[4]);assert_ok(n>0,"invalid count");
 rocksdb_options_t*o=rocksdb_options_create();rocksdb_options_set_create_if_missing(o,1);rocksdb_options_set_error_if_exists(o,1);rocksdb_options_set_compression(o,compress?rocksdb_snappy_compression:rocksdb_no_compression);
 char*err=NULL;rocksdb_t*d=rocksdb_open(o,p,&err);ck(&err);rocksdb_writeoptions_t*w=rocksdb_writeoptions_create();rocksdb_writeoptions_set_sync(w,1);rocksdb_readoptions_t*r=rocksdb_readoptions_create();rocksdb_writebatch_t*batch=rocksdb_writebatch_create();unsigned char kb[8],vb[64];
 double start=tick();for(uint64_t k=0;k<n;k++){keybytes(kb,k);val(vb,k,entropy);rocksdb_writebatch_put(batch,(char*)kb,8,(char*)vb,64);if((k+1)%10000==0||k+1==n){rocksdb_write(d,w,batch,&err);ck(&err);rocksdb_writebatch_clear(batch);}}double elapsed=tick()-start;
 rocksdb_flushoptions_t*f=rocksdb_flushoptions_create();rocksdb_flushoptions_set_wait(f,1);rocksdb_flush(d,f,&err);ck(&err);rocksdb_close(d);uint64_t bytes=size_dir(p);rocksdb_options_set_error_if_exists(o,0);rocksdb_options_set_create_if_missing(o,0);d=rocksdb_open(o,p,&err);ck(&err);
 double samples[Q];uint64_t seed=UINT64_C(0x9e3779b97f4a7c15);
 for(int i=0;i<Q;i++){uint64_t k=step(&seed)%n;keybytes(kb,k);size_t len;double s=tick();char*v=rocksdb_get(d,r,(char*)kb,8,&len,&err);samples[i]=(tick()-s)*1e6;ck(&err);verify(v,len,k,entropy);rocksdb_free(v);}
 rocksdb_iterator_t*it=rocksdb_create_iterator(d,r);start=tick();uint64_t seen=0;for(rocksdb_iter_seek_to_first(it);rocksdb_iter_valid(it);rocksdb_iter_next(it)){size_t len,kl;const char*k=rocksdb_iter_key(it,&kl);const char*v=rocksdb_iter_value(it,&len);assert_ok(kl==8&&getkey((unsigned char*)k)==seen,"key mismatch");verify(v,len,seen,entropy);seen++;}
 rocksdb_iter_get_error(it,&err);ck(&err);assert_ok(seen==n,"count mismatch");double vsec=tick()-start;rocksdb_iter_destroy(it);rocksdb_close(d);rocksdb_writebatch_destroy(batch);rocksdb_readoptions_destroy(r);rocksdb_writeoptions_destroy(w);rocksdb_flushoptions_destroy(f);rocksdb_options_destroy(o);report(compress?"RocksDB Snappy":"RocksDB uncompressed",n,entropy,bytes,elapsed,vsec,samples,"sync WAL; batches 10000; flush before size");return 0;
}
