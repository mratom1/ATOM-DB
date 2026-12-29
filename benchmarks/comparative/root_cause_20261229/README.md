# Writer root cause, 29 December 2026

Candidate 1dcbf6f, instrumentation enabled, local cloud Linux x86_64 disk,
1,000,000 variable-width rows, 30,000 changes, 20,000 exact pinned snapshot
reads, 8 MiB read and dirty budgets, 4 KiB pages, append policy.
Each entry below is one diagnostic run, not a performance ranking.
Bytes are logical bytes requested by the engine, not physical device writes.
Timing instrumentation adds overhead; CPU samples are not inferred from wall time.

| Mode | Writer s | Read pages | Written pages | Inner pages | Logical write MB | Data + header sync s | Encode s |
|---|---:|---:|---:|---:|---:|---:|---:|
| legacy plain | 2.052 | 163018 | 87961 | 34540 | 360.288 | 0.443 | 0.169 |
| compact plain | 2.970 | 91491 | 50281 | 1781 | 205.951 | 0.378 | 0.395 |
| legacy encrypted | 4.673 | 163070 | 87961 | 34540 | 360.288 | 0.428 | 0.138 |
| compact encrypted | 4.687 | 91455 | 50281 | 1781 | 205.951 | 0.458 | 0.389 |

Compact format removes about 43% of logical page writes, but has greater
serialization and unclassified execution time. Encryption adds page I/O
authentication/decryption cost. Further profiling is required to partition
unclassified time. No durability setting was lowered. All four runs verified
all final rows after reopening; the new file format remains experimental.
The separate repeated same-host comparison is GitHub run 52544223927.

မြန်မာ။ Row ၁ သန်း၊ ပြောင်းလဲမှု ၃ သောင်း စမ်းသပ်ရာတွင် compact format သည်
page ရေးရသည့် အရေအတွက် ၄၃% ခန့် လျှော့နိုင်ခဲ့သည်။ သို့သော် encoding နှင့်
အခြား execution overhead ကြောင့် plaintext update/delete ပိုနှေးသည်။
ဒီရလဒ်သည် diagnostic run တစ်ကြိမ်စီသာဖြစ်ပြီး ထပ်တူစက်ပေါ် သုံးကြိမ်စမ်းသပ်မှု
ရလဒ်နှင့် သီးခြားဖြစ်သည်။ Data အားလုံး တိတိကျကျ ပြန်စစ်အောင်သည်။

## Additional decode and leaf-layout diagnostic

Instrumented source 717f1de, same local disk and workload; separate run.

| Phase | legacy | compact |
|---|---:|---:|
| decode calls | 162936 | 91394 |
| decode/owned page materialization s | 0.304 | 0.870 |
| leaf-size calculation s | 0.008 | 0.125 |
| serialization s | 0.138 | 0.386 |
| writer elapsed s | 1.905 | 2.939 |

This partitions most of the previously unclassified overhead: compact page
decoding is materially more expensive despite fewer page reads. The next
candidate reuses already checked cached descriptors and uses a canonical
single-byte delta fast path. Benchmark results for that change are separate.

မြန်မာ။ Compact leaf format ရဲ့ decode/size calculation/serialization
သည် page write လျော့သွားသော်လည်း CPU အလုပ်ပိုနေခြင်းကို သီးခြားတိုင်းပြထားသည်။
နောက်ထပ်ပြင်ဆင်မှုကို ဤရလဒ်နှင့် သီးခြားစစ်ဆေးရမည်။
