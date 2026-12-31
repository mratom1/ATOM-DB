# ATOM DB Developer SDK အသုံးပြုနည်း (0.4.2 stable SDK)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

ယခု source version 0.4.2 ဖြစ်ပြီး ယခင် 0.4.0 download / local bundle နမူနာများကို အမှန်အတိုင်း ထိန်းထားသည်။ [0.4.2 package များ](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) OS/CPU ၈ မျိုး CI နှင့် checksum စစ်ပြီး ထုတ်ထားသည်။

Developer တစ်ယောက်က ကိုယ်ရေးနေတဲ့ app / backend မှာ SQL ကို တိုက်ရိုက်ရေးပြီး ATOM DB ခေါ်သုံးနိုင်ပါတယ်။ SQLite ပေါ်မှာ ထပ်တင်ထားတာ မဟုတ်ပါဘူး။

**Embedded mode** – ဖုန်း၊ desktop၊ backend တစ်စက်ထဲမှာ offline .atomdb ဖိုင်ဖြင့်သုံးနိုင်ပါတယ်။ Server မလိုပါ။
**Remote mode** – website/app backend က ATOM DB Server ကို TLS ဖြင့်ချိတ်ပြီး account permission အလိုက် SQL query လုပ်နိုင်ပါတယ်။

လက်ရှိအတည်ပြုထားတဲ့ binary package က Linux x86-64 ဖြစ်ပါတယ်။ Windows/Android/macOS/iOS device မှာ သက်ဆိုင်ရာ OS/CPU native binary လိုပါမယ်။ Linux binary ကို Android/Windows ထဲ တန်းထည့်လို့ မရပါ။

## Developer package ဖြည်ပြီးစမ်းသုံးရန်

    source ./use-linux-sdk.sh
    export ATOMDB_DEMO_PASSWORD='Strong local test password'

- Python: python -m pip install --no-index packages/atomdb_sdk-0.4.0-py3-none-linux_x86_64.whl ပြီး python examples/developer/python/quickstart.py notes.atomdb
- Go: cd examples/developer/go && go run . notes.atomdb
- Node.js / TypeScript: ကိုယ်ပိုင် app မှာ `npm install @mratom/atomdb@0.4.2` လုပ်ပြီး (သို့မဟုတ် GitHub release မှ universal tarball ကို offline install လုပ်ပြီး) JS/TS နမူနာအတိုင်း import လုပ်ပါ။
- C#: ကိုယ်ပိုင် .NET 10 project တွင် dotnet add package AtomDb --version 0.4.0 --source /path/to/packages လုပ်ပါ။
- C/C++: include/atomdb.h နှင့် native shared/static library ချိတ်ပြီး examples/developer/c/quickstart.c အတိုင်းခေါ်ပါ။
- Java/Kotlin: sdk/android/atomdb-java.jar နှင့် native JNI library bundle သုံးပါ။ Android ABI native build လိုအပ်ချက်ကို Android Guide မှာ ဖတ်ပါ။
- Flutter/Dart: sdk/dart ကို local path dependency အဖြစ်ခေါ်ပါ။ example/main.dart အတိုင်း native library ကနေဖွင့်ပါ။
- Rust: source project ကို local path Cargo dependency အဖြစ်သုံးပြီး RelDb/PreparedStatement/RelClient ခေါ်နိုင်ပါတယ်။

## Python local နမူနာ

    from atomdb import connect, Unsigned
    with connect("notes.atomdb", create=True, password=b"...") as db:
        db.execute("CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)")
        db.execute("INSERT INTO notes VALUES(?,?)",(Unsigned(1),"မြန်မာ"))
        print(db.query("SELECT * FROM notes"))

## Backend သုံးပုံ

Server ကို သီးခြား run ထားပါ။ Owner က public key နဲ့ account/table permission သတ်မှတ်ပေးပြီး Developer ရဲ့ backend မှာသာ password/private key သိမ်းထားပါ။
Python connect_remote, Go ConnectRemote, Node RemoteDatabase, C# Database.ConnectRemote ကနေ native TLS ချိတ်ပြီး SQL ခေါ်နိုင်ပါတယ်။ Browser ထဲသို့ database private key မပေးပါနဲ့။ examples/developer/python/backend.py မှာ real REST API POST/GET/PATCH/DELETE နမူနာရှိပါတယ်။ Production မှာ ကိုယ်ပိုင် user auth၊ HTTPS၊ access control နှင့် secret storage ထပ်လိုပါတယ်။

**စစ်ထားတာနှင့် လိုအပ်ချက်:** အထက်ပါ Linux SDK များကို လက်တွေ့ native engine နှင့်စစ်ထားသည့် scope ကို TEST_REPORT_SDK.md တွင် ဖော်ပြထားပါတယ်။ Full MVCC၊ live key lifecycle၊ PG/MySQL/MongoDB direct migration၊ distributed architecture၊ OS အစုံ binary runtime တွေ အပြည့်အစုံမပြီးသေးပါ။ Developer Guide အင်္ဂလိပ်အသေးစိတ်က DEVELOPER_QUICKSTART.md ဖြစ်ပါတယ်။

## ကိုယ်ပိုင် app/backend မှ အဆင့်လိုက် စမ်းသုံးပုံ

**အဆင့် ၁။** SDK package ကို checksum စစ်ပြီး ဖြည်ပါ။ CPU architecture x86_64/arm64 နှင့် OS ကိုက်ညီရမည်။ Linux မှာ `source ./use-linux-sdk.sh` သုံးခြင်းဖြင့် library loader/cgo paths မှန်စေသည်။ နမူနာ password သည် test အတွက်သာ သုံးပါ။

**အဆင့် ၂။** `CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)` ကဲ့သို့ schema ဖန်တီးပါ။ `INSERT INTO notes VALUES(?,?)` တွင် typed values ကို parameter အဖြစ် ပေးပါ။ User input ကို SQL string ထဲ concatenation မလုပ်ပါနှင့်။ `SELECT note FROM notes WHERE id=?` ဖြင့် သီးခြား record ကိုရှာနိုင်ပြီး UPDATE/DELETE ကို primary key condition နဲ့လုပ်နိုင်သည်။

**အဆင့် ၃။** App ပိတ်မီ DB handle ကို close လုပ်ပါ။ Handle ဖွင့်ထားသော file ကို သီးခြား process/writer က တစ်ပြိုင်နက် ပြင်လျှင် ownership conflict ဖြစ်နိုင်သည်။ Query အများကြီးရှိလျှင် streaming callback/each API ကို အသုံးပြုပါ။

**အဆင့် ၄။** Password/optional external key file ဖြင့် encrypted .atomdb ဖန်တီးပါ။ Password ကို code ထဲ hardcode မလုပ်ပါနှင့်။ Embedded user device မှ database ဖိုင်ကို app private storage တွင် ထားပါ။ Built-in backup API သုံး၍ output သီးသန့်ထုတ်ပြီး restore verification လုပ်ပါ။

**အဆင့် ၅။** Server mode ရွေးမည်ဆို သက်ဆိုင်ရာ developer ပိုင် server မှ setup လုပ်ရမည်။ TLS certificate trust သတ်မှတ်၊ AUTH3 account နှင့် permissions ကို provision လုပ်၊ server သို့ query ပို့ပါ။ Example server command ကို DEVELOPER_QUICKSTART.md ထဲတွင် အတိအကျထားသည်။ Strict PQ certificates သုံးရန် `--strict-pq-certs` လိုအပ်သည်။ Backend app မှ database credentials ကို user browser သို့မပို့ပါနှင့်။

### Language အလိုက် အသုံးပြုနည်း
- **Python:** package install ပြီး `connect` context manager ထဲ execute/query ခေါ်ပါ။ Streaming အတွက် each() သုံးပါ။ Remote အတွက် connect_remote သီးသန့်ဖြစ်သည်။
- **Node:** `Database` သို့ `RemoteDatabase` ကို import လုပ်ပါ။ u64 အတွက် BigInt (ဥပမာ 1n) သုံးပါ။ Browser မှ native Node addon ကို တိုက်ရိုက်မသုံးနိုင်ပါ။
- **Go:** cgo နှင့် native library လိုသည်။ Local module replace လုပ်ပြီး `atomdb.Open` / Execute callback / Close သုံးပါ။ u64 အတွက် uint64 ပေးပါ။
- **C#:** Linux x64 NuGet အသုံးပြုနိုင်ပြီး `using var db=Database.Open(...)` ဖြင့် handle disposal ထိန်းပါ။ u64 literal ကို 1UL သုံးပါ။
- **C/C++:** header နှင့် library link လုပ်၊ handle/error status နှင့် callback buffer lifetime စည်းမျဉ်းအတိုင်း လုပ်ပါ။
- **Java/Kotlin:** JAR/JNI နှင့် platform .so/DLL မှန်ကန်ရမည်။ Android ABI နှင့် physical runtime ကို သီးခြား verify လုပ်ပါ။
- **Flutter/Dart:** local package dependency နှင့် native library ကို app package ထဲ ထည့်ပါ။ ကြီးသော query ကို UI isolate ထဲ block မဖြစ်စေပါနှင့်။
- **Rust:** `RelDb::create_encrypted`၊ prepared query၊ transaction နှင့် streaming API ကို တိုက်ရိုက်သုံးပါ။ Rust အတွက် native dense mode4 (immutable fixed-width) နှင့် raw/relational mode တို့ကို usage လိုအပ်ချက်အလိုက် ခွဲရွေးပါ။

### Version နှင့် error စီမံခြင်း
Query row များ အချို့ပြန်လာရုံနှင့် operation အောင်သည်ဟု မယူဆပါ။ Final success ကိုစစ်ပါ။ Transport ပျက်သွားသော write အတွက် actual commit အခြေအနေကို စစ်ပြီးမှ retry လုပ်ရသည်။ Database ကို အဟောင်း engine binary နှင့် မသိသော format တွေ ပြန်ရေးမလုပ်ပါနှင့်။ `CURRENT_FEATURE_MATRIX.md` တွင် platform လိုက် အောင်ခဲ့သော runtime စမ်းသပ်မှုများနှင့် genuine limitations သီးသန့်ဖော်ပြထားပါသည်။

## လိုင်စင်နှင့် OS အလိုက် ရယူခြင်း

ATOM DB core ကို [Apache 2.0](LICENSE) အောက်တွင် personal/commercial အသုံးပြုနိုင်ပါသည်။ Distribution တွင် license နှင့် attribution notice များပါဝင်ရမည်။ Embedded/self-hosted အသုံးပြုရန် account၊ license key၊ internet မလိုပါ။ သင့် OS အတွက် စစ်ဆေးထားသော package ကို [current matrix](CURRENT_FEATURE_MATRIX.md#platform-evidence--do-not-conflate-earlier-os-tests-with-latest-source) မှ ရွေးပါ။

## GitHub မှ တိုက်ရိုက် code ဖြင့် သုံးခြင်း

[Native SDK Release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) တွင် Windows/Linux/macOS x64/ARM64၊ Android AAR၊ iOS XCFramework ပါသည်။ ကိုက်ညီသော native archive ကို ဖြည်၊ SHA256SUMS စစ်ပြီး Python wrapper ကို Windows PowerShell တွင် `$env:PYTHONPATH = Join-Path (Get-Location) "sdk/python"`၊ Linux/macOS တွင် `export PYTHONPATH="$PWD/sdk/python"` ထည့်သုံးနိုင်သည်။ `from atomdb import connect` ဟု ခေါ်ပြီး encrypted CRUD လုပ်နိုင်သည်။ Linux x64 released bundle ကို သီးခြား consumer directory တွင် အစစ်အမှန် import/CRUD/reopen စမ်းအောင်ထားသည်။ [English guide အပြည့်အစုံ](DEVELOPER_QUICKSTART.md#direct-source--github-native-sdk-no-public-registry-required) နှင့် source examples ကို ကြည့်ပါ။

`git clone https://github.com/mratom1/ATOM-DB.git` လုပ်၍ `cargo build --release --locked --lib` နဲ့ native library ကို ကိုယ်တိုင် build လုပ်နိုင်သည်။ Python `pip install atomdb-sdk==0.4.2` ကို PyPI တွင်တင်ပြီး Node 0.4.2 ကို [GitHub SDK](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz) မှ `npm install https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz` ဖြင့် ရယူနိုင်သည်။ npm registry တွင်လည်း 0.4.2 ကို အောင်မြင်စွာ တင်ပြီးဖြစ်၍ `npm install @mratom/atomdb@0.4.2` ဖြင့် install နိုင်သည်။ Platform ၆ မျိုးစလုံး CI အောင်ထားသည်။ pip က သက်ဆိုင်ရာ wheel တစ်ခုသာ download လုပ်သည်။ npm က native library ၆ မျိုးပါဝင်သည့် ~11.4 MB universal package ကို download လုပ်ပြီး runtime တွင် လိုအပ်သော library ကိုသာ load လုပ်သည်။ နှစ်မျိုးလုံး embedded/offline SDK ဖြစ်ပြီး server package မဟုတ်ပါ။


**PyPI live — Python:** `python -m pip install atomdb-sdk==0.4.2`. [0.4.2 on PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/) includes all six Windows/Linux/macOS x64/ARM64 wheels. A fresh venv actually downloaded from PyPI and passed encrypted CRUD/reopen. This is the embedded SDK; server/PQ native builds are separate.

မြန်မာ။ PyPI တွင် Python embedded SDK ကို တင်ပြီးဖြစ်သည်။ pip က ကိုယ့် OS/CPU အတွက် wheel တစ်ခုသာ ရွေးမည်။
