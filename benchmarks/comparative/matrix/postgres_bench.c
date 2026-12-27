#include "bench.h"
#include <libpq-fe.h>
static PGconn*c;
static void status(PGresult*r,ExecStatusType want){if(!r||PQresultStatus(r)!=want){fprintf(stderr,"PostgreSQL: %s\n",PQerrorMessage(c));exit(2);}}
static void sql(const char*q){PGresult*r=PQexec(c,q);status(r,PGRES_COMMAND_OK);PQclear(r);}
static void connect(const char*arg){c=PQconnectdb(arg);assert_ok(PQstatus(c)==CONNECTION_OK,PQerrorMessage(c));}
int main(int argc,char**argv){
 if(argc!=4)return 1;const char*conn=argv[1];uint64_t n=strtoull(argv[2],0,10);int entropy=atoi(argv[3]);assert_ok(n>0,"invalid count");
 connect(conn);PGresult*r=PQexec(c,"SELECT current_setting('fsync'),current_setting('synchronous_commit'),current_setting('full_page_writes')");status(r,PGRES_TUPLES_OK);for(int i=0;i<3;i++)assert_ok(!strcmp(PQgetvalue(r,0,i),"on"),"durability settings not enabled");PQclear(r);
 sql("CREATE TABLE kv(k BIGINT PRIMARY KEY,v BYTEA NOT NULL)");double start=tick();sql("BEGIN");
 r=PQexec(c,"COPY kv FROM STDIN (FORMAT BINARY)");status(r,PGRES_COPY_IN);PQclear(r);
 unsigned char header[19]={'P','G','C','O','P','Y','\n',255,'\r','\n',0,0,0,0,0,0,0,0,0};
 assert_ok(PQputCopyData(c,(char*)header,sizeof(header))==1,"COPY header");
 unsigned char row[82]={0};row[1]=2;row[5]=8;row[17]=64;
 for(uint64_t k=0;k<n;k++){keybytes(row+6,k);val(row+18,k,entropy);assert_ok(PQputCopyData(c,(char*)row,82)==1,"COPY row");}
 unsigned char end[2]={255,255};assert_ok(PQputCopyData(c,(char*)end,2)==1,"COPY end");assert_ok(PQputCopyEnd(c,NULL)==1,"COPY end result");
 while((r=PQgetResult(c))){status(r,PGRES_COMMAND_OK);PQclear(r);}sql("COMMIT");double elapsed=tick()-start;
 PQfinish(c);connect(conn);r=PQexec(c,"SELECT pg_total_relation_size('kv')");status(r,PGRES_TUPLES_OK);uint64_t bytes=strtoull(PQgetvalue(r,0,0),0,10);PQclear(r);
 Oid type=20;r=PQprepare(c,"lookup","SELECT v FROM kv WHERE k=$1",1,&type);status(r,PGRES_COMMAND_OK);PQclear(r);double samples[Q];uint64_t seed=UINT64_C(0x9e3779b97f4a7c15);unsigned char kb[8];const char*params[1]={(char*)kb};int sizes[1]={8},formats[1]={1};
 for(int i=0;i<Q;i++){uint64_t k=step(&seed)%n;keybytes(kb,k);double s=tick();r=PQexecPrepared(c,"lookup",1,params,sizes,formats,1);samples[i]=(tick()-s)*1e6;status(r,PGRES_TUPLES_OK);assert_ok(PQntuples(r)==1,"lookup count");verify(PQgetvalue(r,0,0),PQgetlength(r,0,0),k,entropy);PQclear(r);}
 start=tick();assert_ok(PQsendQueryParams(c,"SELECT k,v FROM kv ORDER BY k",0,NULL,NULL,NULL,NULL,1)==1,"send scan");assert_ok(PQsetSingleRowMode(c)==1,"single row mode");uint64_t seen=0;
 while((r=PQgetResult(c))){if(PQresultStatus(r)==PGRES_TUPLES_OK){PQclear(r);continue;}status(r,PGRES_SINGLE_TUPLE);assert_ok(PQgetlength(r,0,0)==8&&getkey((unsigned char*)PQgetvalue(r,0,0))==seen,"scan key");verify(PQgetvalue(r,0,1),PQgetlength(r,0,1),seen,entropy);seen++;PQclear(r);}
 assert_ok(seen==n,"scan count mismatch");double vsec=tick()-start;PQfinish(c);report("PostgreSQL 17.12",n,entropy,bytes,elapsed,vsec,samples,"COPY binary; one transaction; fsync synchronous_commit full_page_writes on; heap+indexes");return 0;
}
