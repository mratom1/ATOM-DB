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

### Cross-dataset verification

Use `hash_group_profile.py SOURCE.sqlite` to count non-null grouping sizes in public text/composite source indexes (profile only, not a storage benchmark). Use `broad_retest.py moma SOURCE.sqlite RESULTS.json BEFORE.atomdb AFTER.atomdb` or replace `moma` with `lahman` for identical source/compact-copy queries, exact results, size and latency. Compare the same indexed lookups, joins and grouping shapes; run without competing builds for final timing. Preserve existing source files; perform native encrypted compaction to a new destination, never replace a database merely to measure the new layout.

မြန်မာ။ အခြား public database များတွင်လည်း generic engine ကို တိုက်စစ်ရန် `hash_group_profile.py` ဖြင့် source index group အရွယ်အစားများကို ဖော်ပြပြီး `broad_retest.py` ဖြင့် MoMA/Lahman မူရင်းနှင့် compact DB များတူညီသော query ရလဒ်များကို စစ်သည်။ Source ကို မပြင်ဘဲ file အသစ်ပြုလုပ်၍ စမ်းသပ်ပါ။

### Projected full-table DML

`dml_public_projection.py` compares the same public projected logical rows across one SQLite database and one encrypted native database. Run with the matching old native library and `ATOMDB_PYTHON_SDK` set to the SDK directory: `python dml_public_projection.py moma DATA_DIR prep`. Repeat for `lahman` and `nyc`. The directory must contain `Artworks.data.csv`, `lahman.sqlite`, and `yellow-2025-01.parquet` respectively. Then run each dataset with `sqlite`, `old`, and `new`; set `ATOMDB_NATIVE_LIBRARY` to the corresponding build. Each variant uses new copies and the same deterministic 1,000 IDs, deletes them in one durable transaction and restores all original projected row values in another. Initial all-row equality, exact changed rows, reopened integrity/counts and source SHA-256 are checked. This is a full selected table with projected columns, not the original entire multi-table schema.

မြန်မာ။ Public MoMA links၊ Lahman batting နှင့် NYC trips တို့၏ row အပြည့်အစုံထဲမှ သတ်မှတ်ထားသော column များကိုယူ၍ အင်ဂျင်သုံးမျိုး တူညီသော data နှင့် index တည်ဆောက်သည်။ တူညီသော ID ၁,၀၀၀ ဖျက်ပြီး မူလ record တန်ဖိုးအတိုင်း ပြန်ထည့်ရာတွင် commit နှစ်ကြိမ်ဖြင့် စမ်းသည်။ မူရင်းဖိုင်မပြင်ဘဲ copy အသစ်တွင်သာ ဆောင်ရွက်၍ exact row၊ reopen၊ integrity၊ source hash စစ်သည်။ Multi-table schema တစ်ခုလုံးသုံးသော benchmark မဟုတ်ပါ။


### Adaptive group count controls

After the above projection preparation, set ATOMDB_PYTHON_SDK to the SDK directory and run `python group_count_spill_controls.py moma DATA_DIR BASE_NATIVE_LIBRARY CANDIDATE_NATIVE_LIBRARY`, then repeat for lahman and nyc. The script checks all ordered counts against SQLite; the MoMA artwork index is removed only from disposable native copies. It records three cold-open pairs and a separately labelled plaintext SQLite reference. Add `--warm-controls` for fifteen randomized paired warm-handle measurements, or `--batch-stint` with lahman for nine paired ten-query batches. Source hashes are verified.

မြန်မာ။ Public projection data တူညီသော copy များတွင် baseline နှင့် candidate ကို စမ်းပြီး group count အားလုံး SQLite reference နှင့် တိုက်စစ်သည်။ Warm control နှင့် batch control ရှိသည်။ MoMA index ကို test copy ထဲတွင်သာ ဖယ်သည်၊ မူရင်းဖိုင် မပြောင်းပါ။

### Direct primary key SDK lookup

Use the same projections prepared above. Set ATOMDB_PYTHON_SDK to the candidate SDK's Python directory, then `python sdk_point_benchmark.py moma DATA_DIR BASE_NATIVE_LIB CANDIDATE_NATIVE_LIB`. Repeat for lahman and nyc; optional fifth argument provides an exact ID list. The script otherwise selects the same deterministic 5,000 IDs, compares both prepared legacy/current and direct lookup rows to the SQLite reference, verifies source/copy hashes, and tests 8/32 MiB logical read-cache budgets. Repeat with ATOMDB_POINT_RUN_SEED=4329 and 4330 to vary paired run order. SQLite here supplies exact rows, not an equivalent-security latency comparison.

မြန်မာ။ တူညီသော DB copy၊ ID 5,000 နှင့် cache budget များကို သုံး၍ သုံးကြိမ်စီ စမ်းနိုင်သည်။ SQLite မှ row တန်ဖိုးနှိုင်းပြီး source hash စစ်သည်။ Benchmark script က engine နှစ်ခုကို လုံခြုံရေးတန်းတူကြောင်း မဆိုပါ။
