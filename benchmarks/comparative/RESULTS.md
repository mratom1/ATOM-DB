# SQLite direct comparison: same host, synthetic sorted 64-byte records

SQLite 3.46.1 native C API, prepared INSERT, one durable transaction (DELETE journal/synchronous FULL), 8 MiB cache. ATOM DB 0.1.0 direct sorted bulk loader, one durable COW transaction, no explicit page cache. Both 4 KiB pages, 10k seeded random point lookups after reopen; OS caches warm/mixed. Separate runs, virtual disk underlying device unknown. SQLite performs SQL, ATOM DB 0.1.0 does not; these measurements characterize the stated workload and cannot establish overall product superiority.

| Rows | ATOM DB 0.1.0 load sec | SQLite load sec | ATOM lookup P95 ms | SQLite lookup P95 ms | ATOM bytes | SQLite bytes |
|---:|---:|---:|---:|---:|---:|---:|
|100,000|0.196438|0.280373|0.075331|0.008105|8,953,856|7,454,720|
|1,000,000|1.065757|2.039599|0.171010|0.010651|89,411,584|74,649,600|
|10,000,000|6.800266|17.102079|0.173325|0.017654|893,960,192|757,690,368|
|100,000,000|71.617418|165.141503|1.840465|0.203682|8,939,425,792|7,603,478,528|

SQLite 100M integrity check + count: 42.589 seconds, sample lookups all matched. ATOM DB 0.1.0 structural check: 87.349 sec, 10k exact key-prefix sample lookups. 100M ATOM sorted bulk 2.30x faster in this workload; SQLite lookup P95 9.04x faster and file ~15% smaller. The SQL parser, mature concurrency, recovery and secondary indexes of SQLite are not implemented in ATOM DB. Do not claim equivalent production performance. PostgreSQL/MongoDB not installed or tested on this machine. Exact SQLite C harness and JSON results included. SQLite is a benchmark-only comparator, never an ATOM DB dependency.

## မြန်မာလို အနှစ်ချုပ်

အောက်ရှိ ရလဒ်များသည် ဖော်ပြထားသော hardware/workload အတွက်သာ ဖြစ်သည်။ Insert throughput နှင့် random lookup latency ကို မရောထွေးပါနှင့်။
