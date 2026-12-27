#define _POSIX_C_SOURCE 200809L
#include <stdint.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <sys/stat.h>
#include <errno.h>
#include <inttypes.h>
#define Q 10000
static double tick(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static uint64_t step(uint64_t *x){*x^=*x<<13;*x^=*x>>7;*x^=*x<<17;return *x;}
static void keybytes(unsigned char b[8],uint64_t k){for(int i=0;i<8;i++)b[7-i]=(unsigned char)(k>>(i*8));}
static uint64_t getkey(const unsigned char*b){uint64_t n=0;for(int i=0;i<8;i++)n=(n<<8)|b[i];return n;}
static void val(unsigned char b[64],uint64_t k,int entropy){memset(b,0,64);for(int i=0;i<8;i++)b[i]=(unsigned char)(k>>(i*8));if(entropy){uint64_t x=k^UINT64_C(0x9e3779b97f4a7c15);for(int i=8;i<64;i+=8){uint64_t v=step(&x);for(int j=0;j<8;j++)b[i+j]=(unsigned char)(v>>(j*8));}}}
static void verify(const void *ptr,size_t len,uint64_t k,int entropy){unsigned char b[64];val(b,k,entropy);if(len!=64||!ptr||memcmp(b,ptr,64)){fprintf(stderr,"value mismatch %"PRIu64"\n",k);exit(2);}}
static void assert_ok(int condition,const char *message){if(!condition){fprintf(stderr,"%s\n",message);exit(2);}}
static int cmp(const void*a,const void*b){double x=*(const double*)a,y=*(const double*)b;return(x>y)-(x<y);}
static void report(const char *name,uint64_t n,int entropy,uint64_t bytes,double sec,double verify_s,double *samples,const char*durability){qsort(samples,Q,sizeof(double),cmp);printf("{\"engine\":\"%s\",\"records\":%"PRIu64",\"entropy\":%d,\"data_bytes\":%"PRIu64",\"insert_s\":%.6f,\"lookup_p50_us\":%.3f,\"lookup_p95_us\":%.3f,\"lookup_p99_us\":%.3f,\"lookup_max_us\":%.3f,\"verify_s\":%.6f,\"exact_verified\":%"PRIu64",\"durability\":\"%s\"}\n",name,n,entropy,bytes,sec,samples[4999],samples[9499],samples[9899],samples[9999],verify_s,n,durability);}
