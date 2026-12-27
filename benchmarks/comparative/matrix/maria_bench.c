#include "bench.h"
#include <mysql.h>
static MYSQL*c;
static void ck(int r){if(r){fprintf(stderr,"MariaDB: %s\n",mysql_error(c));exit(2);}}
static void sql(const char*q){ck(mysql_query(c,q));}
static void connect(const char*socket){c=mysql_init(NULL);assert_ok(c!=NULL,"mysql init");unsigned int enabled=1;mysql_options(c,MYSQL_OPT_LOCAL_INFILE,&enabled);assert_ok(mysql_real_connect(c,"127.0.0.1","root",NULL,"bench",(unsigned int)atoi(socket),NULL,CLIENT_LOCAL_FILES)!=NULL,mysql_error(c));}
static void sk(MYSQL_STMT*s,int r){if(r){fprintf(stderr,"MariaDB stmt: %s\n",mysql_stmt_error(s));exit(2);}}
int main(int argc,char**argv){
 if(argc!=5)return 1;const char*socket=argv[1];const char*file=argv[2];uint64_t n=strtoull(argv[3],0,10);int entropy=atoi(argv[4]);assert_ok(n>0,"invalid count");
 FILE*f=fopen(file,"wx");assert_ok(f!=NULL,"create fixture");unsigned char v[64];char line[180];static const char*hex="0123456789abcdef";
 for(uint64_t k=0;k<n;k++){int len=snprintf(line,sizeof(line),"%"PRIu64"\t",k);val(v,k,entropy);for(int j=0;j<64;j++){line[len++]=hex[v[j]>>4];line[len++]=hex[v[j]&15];}line[len++]='\n';assert_ok(fwrite(line,1,len,f)==(size_t)len,"fixture write");}assert_ok(fclose(f)==0,"fixture close");
 connect(socket);sql("SELECT @@innodb_flush_log_at_trx_commit,@@innodb_doublewrite,@@innodb_file_per_table");MYSQL_RES*r=mysql_store_result(c);MYSQL_ROW row=mysql_fetch_row(r);assert_ok(row&&!strcmp(row[0],"1")&&(!strcmp(row[1],"ON")||!strcmp(row[1],"1"))&&!strcmp(row[2],"1"),"durability config mismatch");mysql_free_result(r);
 sql("CREATE TABLE kv(k BIGINT UNSIGNED PRIMARY KEY,v VARBINARY(64) NOT NULL) ENGINE=InnoDB");
 char query[4096];assert_ok(!strchr(file,39),"unsafe path");snprintf(query,sizeof(query),"LOAD DATA LOCAL INFILE '%s' INTO TABLE kv FIELDS TERMINATED BY '\\t' LINES TERMINATED BY '\\n' (k,@v) SET v=UNHEX(@v)",file);
 double start=tick();sql("START TRANSACTION");sql(query);assert_ok(mysql_affected_rows(c)==n,"load count");sql("COMMIT");double elapsed=tick()-start;mysql_close(c);
 connect(socket);MYSQL_STMT*s=mysql_stmt_init(c);assert_ok(s!=NULL,"stmt init");const char*q="SELECT v FROM kv WHERE k=?";sk(s,mysql_stmt_prepare(s,q,strlen(q)));
 MYSQL_BIND in[1],out[1];memset(in,0,sizeof(in));memset(out,0,sizeof(out));uint64_t k=0;unsigned long actual=0;unsigned char bytesbuf[64];in[0].buffer_type=MYSQL_TYPE_LONGLONG;in[0].buffer=&k;in[0].is_unsigned=1;sk(s,mysql_stmt_bind_param(s,in));out[0].buffer_type=MYSQL_TYPE_BLOB;out[0].buffer=bytesbuf;out[0].buffer_length=64;out[0].length=&actual;sk(s,mysql_stmt_bind_result(s,out));
 double samples[Q];uint64_t seed=UINT64_C(0x9e3779b97f4a7c15);
 for(int i=0;i<Q;i++){k=step(&seed)%n;double t=tick();sk(s,mysql_stmt_execute(s));sk(s,mysql_stmt_fetch(s));samples[i]=(tick()-t)*1e6;verify(bytesbuf,actual,k,entropy);sk(s,mysql_stmt_free_result(s));}mysql_stmt_close(s);
 start=tick();sql("SELECT k,v FROM kv ORDER BY k");r=mysql_use_result(c);assert_ok(r!=NULL,"stream scan");uint64_t seen=0;while((row=mysql_fetch_row(r))){unsigned long*l=mysql_fetch_lengths(r);assert_ok(row[0]&&strtoull(row[0],NULL,10)==seen,"scan key");verify(row[1],l[1],seen,entropy);seen++;}assert_ok(mysql_errno(c)==0&&seen==n,"scan count");mysql_free_result(r);double vsec=tick()-start;
 sql("SELECT DATA_LENGTH+INDEX_LENGTH FROM information_schema.tables WHERE TABLE_SCHEMA='bench' AND TABLE_NAME='kv'");r=mysql_store_result(c);row=mysql_fetch_row(r);uint64_t bytes=row?strtoull(row[0],0,10):0;mysql_free_result(r);mysql_close(c);
 report(getenv("BENCH_ENGINE")?getenv("BENCH_ENGINE"):"MariaDB 11.8.9 InnoDB",n,entropy,bytes,elapsed,vsec,samples,"LOAD DATA LOCAL; one transaction; flush_log_at_trx_commit=1; doublewrite on; reported allocated table/index estimate (actual ibd separately)");return 0;
}
