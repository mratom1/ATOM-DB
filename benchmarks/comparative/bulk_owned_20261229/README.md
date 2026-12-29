# Owned sorted bulk input candidate, December 29
Same cloud disk, original relational file format. Three alternating paired
runs each, 1M high-entropy variable-width rows, exact full final rows and 20K
pinned snapshot reads; plaintext, same 8MiB budgets and native durable commits.
| Metric | Before median | After median |
|---|---:|---:|
| Bulk insert seconds | 0.983534 | 0.782582 |
| Bulk range | 0.934727–1.532149 | 0.761855–0.925450 |
| Mixed changes | 1.673402 | 1.581033 |
| Initial bytes | 395091968 | 395091968 |
43 integration tests passed; 2 explicit ignores. Candidate owns encoded row
buffers rather than copying them again; reserve validated capacity for packed
row serialization. Same native file layout. This is one matched host result,
not a universal one-second SLA or release approval.
မြန်မာ။ မူရင်း database format ကိုမပြောင်းဘဲ 1M bulk insert သုံးကြိမ်လုံး
တစ်စက္ကန့်အောက် ရောက်သည်။ Row အကုန်ပြန်ဖတ်စစ်ပြီး တိကျသည်။ Device/data
ပမာဏအလိုက် အချိန်ကွာနိုင်သည်။ Release verification သီးခြားလိုသည်။
