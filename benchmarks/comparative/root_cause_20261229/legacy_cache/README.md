# Legacy format cache candidate
Same cloud disk, 1M exact rows, 30K changes and 20K pinned reads,
three alternating runs, 8 MiB read and dirty budget, plaintext, instrumented.
No storage-format change and no durability relaxation.

| Metric | Before median | After median |
|---|---:|---:|
| Writer seconds | 2.729285 | 2.290749 |
| Logical page reads | 163082 | 81370 |
| Read elapsed seconds | .299658 | .157221 |
| Decode elapsed seconds | .308379 | .229221 |
| Written pages | 87961 | 87961 |
| Batch P95 µs | 41851.174 | 32620.467 |

Writer before range 2.445680–2.859617; after range 2.209981–2.465182.
All six runs exactly checked data after reopen. Regression: 31 passed, 3
intentional ignores. Result is diagnostic, not a universal performance ranking;
normal uninstrumented matched comparison at 1M/10M and SQLite is separate.

မြန်မာ။ မူလဖိုင် format ကိုမပြောင်းဘဲ page cache အသုံးချမှုတိုးတက်စေခဲ့သည်။
စာဖတ်ရသည့် page အရေအတွက် ၅၀% လျော့ပြီး writer median ၁၆% ခန့် မြန်လာသည်။
SQLite နှင့် parity ရှိမရှိကို တူညီသော durability setting ဖြင့် ထပ်တူစက်တွင်
ထပ်မံတိုင်းတာရမည်။
