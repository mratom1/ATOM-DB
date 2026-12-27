# Public real-world datasets

These opt-in benchmarks require Python 3, a matching ATOM DB native library, and publicly licensed metadata (not customer data). Set `ATOMDB_PYTHON_SDK` to the repository SDK Python path and `ATOMDB_NATIVE_LIBRARY` to the native library. MoMA CSV source is the official CC0 [collection](https://github.com/MuseumofModernArt/collection); download the actual Git LFS media contents as Artists.data.csv and Artworks.data.csv beside the benchmark. NYC TLC source is the official [trip data](https://www.nyc.gov/site/tlc/about/tlc-trip-record-data.page), January 2025 yellow taxi parquet as yellow-2025-01.parquet. The taxi benchmark requires PyArrow. The scripts generate separate local benchmark files and verify values, not merely counts. The public fixture password is not suitable for private or production data. Do not distribute derived databases with other people's private records. Existing output files must not be reused or overwritten: use a fresh working directory.

```sh
python moma_bench.py
python taxi_bench.py
```

SQLite remains only a comparison engine, not ATOM DB storage. Timing measured during simultaneous processes may be noisy; use isolated hardware for comparisons. The MoMA CSV import preserves textual metadata and builds a derived link table, rather than claiming to preserve a museum's production database engine or schema.

မြန်မာ။ အများပြည်သူသုံးအတွက် ထုတ်ပြန်ထားသော MoMA နှင့် NYC Taxi data ကိုသာ အသုံးပြုသည်။ Customer data မပါ။ Native library အသစ်နှင့် source file များကို အရင်ရယူပြီး output directory အသစ်တွင် ဆောင်ရွက်ပါ။ Record တန်ဖိုးတိုင်းကို ပြန်စစ်ရမည်။ စမ်းသပ် password ကို production အတွက် မသုံးပါနှင့်။ SQLite ကို နှိုင်းယှဉ်စမ်းသပ်ရန်သာ အသုံးပြုထားသည်။
