# Public real-world datasets

These opt-in benchmarks require Python 3, a matching ATOM DB native library, and publicly licensed metadata (not customer data). Set `ATOMDB_PYTHON_SDK` to the repository SDK Python path and `ATOMDB_NATIVE_LIBRARY` to the native library. MoMA CSV source is the official CC0 [collection](https://github.com/MuseumofModernArt/collection); download the actual Git LFS media contents as Artists.data.csv and Artworks.data.csv beside the benchmark. NYC TLC source is the official [trip data](https://www.nyc.gov/site/tlc/about/tlc-trip-record-data.page), January 2025 yellow taxi parquet as yellow-2025-01.parquet. The taxi benchmark requires PyArrow. The scripts generate separate local benchmark files and verify values, not merely counts. The public fixture password is not suitable for private or production data. Do not distribute derived databases with other people's private records. Existing output files must not be reused or overwritten: use a fresh working directory.

```sh
python moma_bench.py
python taxi_bench.py
```

SQLite remains only a comparison engine, not ATOM DB storage. Timing measured during simultaneous processes may be noisy; use isolated hardware for comparisons. The MoMA CSV import preserves textual metadata and builds a derived link table, rather than claiming to preserve a museum's production database engine or schema.

မြန်မာ။ အများပြည်သူသုံးအတွက် ထုတ်ပြန်ထားသော MoMA နှင့် NYC Taxi data ကိုသာ အသုံးပြုသည်။ Customer data မပါ။ Native library အသစ်နှင့် source file များကို အရင်ရယူပြီး output directory အသစ်တွင် ဆောင်ရွက်ပါ။ Record တန်ဖိုးတိုင်းကို ပြန်စစ်ရမည်။ စမ်းသပ် password ကို production အတွက် မသုံးပါနှင့်။ SQLite ကို နှိုင်းယှဉ်စမ်းသပ်ရန်သာ အသုံးပြုထားသည်။

### Focused NYC performance re-test

After the full real data check, use `taxi_retest.py --sqlite BASE.sqlite --out RESULTS.json OLD.atomdb PACKED.atomdb` in the dataset directory. It alternates exact full-row lookups and compares grouping without adding indexes. Use `taxi_index_bench.py PACKED.atomdb NEW-INDEXED.atomdb SQLITE-INDEXED.sqlite RESULTS.json` with an already created equivalent SQLite payment_type index. It copies native source, creates the native index, checks all rows/indexes and compares five exact result runs. Benchmark index creation separately. The C benchmark `taxi_point_c.c` compares the same full-row primary-key query in the two C ABIs and checks a normalized row digest for each result; build against the matching native header/library and SQLite C library. Run isolated from compiles and other workloads for timing. The SQLite comparator is unencrypted; do not claim identical durability/security modes.

မြန်မာ။ NYC data တူတူကို lookup / GROUP BY စစ်ရာမှာ index မပါသော query နှင့် တူညီသော index ပါသော query ကို သီးခြားစီ တိုင်းသည်။ Index build အချိန်ကိုလည်း သီးခြား တိုင်းသည်။ C ABI ဖြင့် performance စမ်းချင်လျှင် native library ကိုထည့်၍ source SQLite library နှင့် link လုပ်နိုင်ပြီး row digest တူညီကြောင်း စစ်သည်။ Encryption ကွာခြားချက်ကို ဖော်ပြရမည်။
