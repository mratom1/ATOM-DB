# Rejected single-pass encoding experiment
Same local disk/host, serial alternating before/after order, three runs each,
1M exact records, 30,000 changes, 20,000 pinned reads, 4KiB compact mode,
8MiB cache/dirty budget, plaintext, append policy. Instrumented writer only;
not an uninstrumented engine ranking.

| Metric | Before median (range) | After median (range) |
|---|---:|---:|
| Writer elapsed s | 2.759412 (2.740179–2.876800) | 2.959344 (2.694784–3.549227) |
| Encoding s | 0.400318 | 0.348796 |
| Decoding/materialization s | 0.709864 | 0.736681 |
| Batch P95 µs (median of run P95) | 36106.194 | 41083.376 |

All 6 runs exactly reopened and verified 1M records and 20k pinned reads.
The one-pass encoder reduced serialization time but worsened overall writer
median by 7.25%. It is not selected for promotion. Candidate source is
0718b6d16156f474f6a485600c4103a28c33d6d7; the source was not merged.
The prior code remains the basis for further investigation.

မြန်မာ။ တစ်စက်တည်းတွင် အလှည့်ကျ သုံးကြိမ်စီ စမ်းထားသည်။ Encoding သက်သာသော်လည်း
writer အချိန် စုစုပေါင်းပိုကြာခြင်းကြောင့် အဆိုပါပြောင်းလဲမှုကို main သို့ မပေါင်းပါ။
ခြောက်ကြိမ်လုံး data တိကျသည်။
