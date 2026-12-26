# ATOM DB Developer SDK အသုံးပြုနည်း (0.4.0 စမ်းသပ်ဗားရှင်း)

Developer တစ်ယောက်က ကိုယ်ရေးနေတဲ့ app / backend မှာ SQL ကို တိုက်ရိုက်ရေးပြီး ATOM DB ခေါ်သုံးနိုင်ပါတယ်။ SQLite ပေါ်မှာ ထပ်တင်ထားတာ မဟုတ်ပါဘူး။

**Embedded mode** – ဖုန်း၊ desktop၊ backend တစ်စက်ထဲမှာ offline .atomdb ဖိုင်ဖြင့်သုံးနိုင်ပါတယ်။ Server မလိုပါ။
**Remote mode** – website/app backend က ATOM DB Server ကို TLS ဖြင့်ချိတ်ပြီး account permission အလိုက် SQL query လုပ်နိုင်ပါတယ်။

လက်ရှိအတည်ပြုထားတဲ့ binary package က Linux x86-64 ဖြစ်ပါတယ်။ Windows/Android/macOS/iOS device မှာ သက်ဆိုင်ရာ OS/CPU native binary လိုပါမယ်။ Linux binary ကို Android/Windows ထဲ တန်းထည့်လို့ မရပါ။

## Developer package ဖြည်ပြီးစမ်းသုံးရန်

    source ./use-linux-sdk.sh
    export ATOMDB_DEMO_PASSWORD='Strong local test password'

- Python: python -m pip install --no-index packages/atomdb_sdk-0.4.0-py3-none-linux_x86_64.whl ပြီး python examples/developer/python/quickstart.py notes.atomdb
- Go: cd examples/developer/go && go run . notes.atomdb
- Node.js / TypeScript: ကိုယ်ပိုင် app မှာ npm install --offline /path/to/packages/atomdb-embedded-0.4.0.tgz လုပ်ပြီး JS/TS နမူနာအတိုင်း import လုပ်ပါ။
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

**စစ်ထားတာနှင့် လိုအပ်ချက်:** အထက်ပါ Linux SDK များကို လက်တွေ့ native engine နှင့်စစ်ထားသည့် scope ကို SDK_INTEGRATION_TEST_REPORT.md တွင် ဖော်ပြထားပါတယ်။ Full MVCC၊ live key lifecycle၊ PG/MySQL/MongoDB direct migration၊ distributed architecture၊ OS အစုံ binary runtime တွေ အပြည့်အစုံမပြီးသေးပါ။ Developer Guide အင်္ဂလိပ်အသေးစိတ်က DEVELOPER_QUICKSTART.md ဖြစ်ပါတယ်။
