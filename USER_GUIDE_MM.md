# ATOM DB အသုံးပြုသူ လမ်းညွှန် (0.4.0 development preview)

ATOM DB သည် Rust ဖြင့် ကိုယ်ပိုင်တည်ဆောက်ထားသော database engine ဖြစ်ပြီး SQLite၊ PostgreSQL၊ MySQL တို့ကို အောက်ခံအဖြစ် မသုံးပါ။ ယခုအဆင့်တွင် native raw နှင့် relational SQL၊ encrypted storage၊ backup/recovery၊ self-hosted TLS server၊ SDK နှင့် Windows Studio preview ရှိသည်။ လက်ရှိ စမ်းသပ်အောင်မြင်သည့် scope၊ လုပ်ဆောင်ဆဲ feature နှင့် OS အခြေအနေကို [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) တွင် ကြည့်ပါ။ မစမ်းထားသည့် platform ကို အောင်မြင်သည်ဟု မဆိုသေးပါ။

## အသုံးပြုမည့် mode ရွေးချယ်ရန်

- **Embedded** — ဖုန်း/ကွန်ပျူတာ/local backend ထဲ `.atomdb` ဖိုင်ဖွင့်သုံးမည်။ Internet၊ ATOM ပိုင် server သို့ account ဝင်ရန် မလိုပါ။ App ကိုယ်တိုင် database own storage ကို ထိန်းချုပ်ပါ။
- **Server** — Developer ပိုင် VPS သို့ server တွင် ATOM DB run ပြီး backend clients ချိတ်မည်။ TLS၊ username/password၊ public/private key proof နှင့် role permissions သတ်မှတ်ရမည်။ Browser သို့ private credentials မပို့ပါနှင့်။
- **Distributed** — Data ပိုင်ရှင်၏ node များတွင် range routing၊ replica shipping နှင့် native quorum raw လုပ်ငန်းများ အပိုင်းလိုက် ရှိသည်။ General replicated SQL နှင့် multi-shard distributed transactions မပြီးသေးပါ။

## CLI build နှင့် raw အခြေခံ CRUD

Rust 1.90 နှင့်အထက်၊ repository dependency cache ရရှိလျှင် `cargo build --release --locked` သို့မဟုတ် offline cache ပါပြီးလျှင် `cargo build --release --locked --offline` လုပ်ပါ။ သင့် OS/CPU နဲ့ ကိုက်ညီတဲ့ binary သာ အသုံးပြုပါ။ `atomdb help` ကို ကြည့်ပါ။

Raw mode အတွက် အောက်ပါ command များသည် plaintext စမ်းသပ် DB ဖြစ်သည်။ အရေးကြီးဒေတာ အသုံးမပြုပါနှင့်။

```sh
atomdb create demo.atomdb
atomdb put demo.atomdb 42 "မင်္ဂလာပါ"
atomdb get demo.atomdb 42
atomdb scan demo.atomdb 0 100 20
atomdb check demo.atomdb
atomdb delete demo.atomdb 42
```

Value ကို CLI က hex အဖြစ် ပြသသည်။ Raw key ကို unsigned u64 ဖြင့် သတ်မှတ်ပြီး value bytes ကို သိမ်းသည်။ Duplicate put သည် value update ဖြစ်နိုင်သည်။ Scan သည် သတ်မှတ် range နှင့် limit အတွင်း အစဉ်လိုက် ထုတ်ပေးသည်။ Database ကို အတူတူ writable mode ဖြင့် process များစွာ မဖွင့်ပါနှင့်။

## Encrypted database နှင့် SQL အသုံးပြုခြင်း

ကိုယ်ပိုင် password ကို protected file ထဲ ထားပြီး optional 32-byte key file ထပ်သုံးနိုင်သည်။ Command line မှာ password တန်ဖိုးကို တိုက်ရိုက် မရေးပါနှင့်။ ဖိုင်အသစ်ဖန်တီးရာတွင် ရှိပြီးသား destination ကို overwrite မလုပ်ပါ။ စမ်းသပ်ဖိုင်သစ်ကို သီးသန့်သုံးပါ။

```sh
atomdb --encrypted password-file rel-create notes.atomdb
atomdb --encrypted password-file sql notes.atomdb "CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)"
atomdb --encrypted password-file sql notes.atomdb "INSERT INTO notes VALUES(1,'မြန်မာ')"
atomdb --encrypted password-file sql notes.atomdb "SELECT * FROM notes WHERE id=1"
atomdb --encrypted password-file rel-check notes.atomdb
```

Relational mode တွင် table/schema၊ column type၊ primary key၊ supported constraints နှင့် indexes ကို SQL ဖြင့် စီမံနိုင်သည်။ User input ကို app မှပို့ရာတွင် prepared positional parameters သုံးပါ။ `SQL_DETAILS.md` နှင့် `SQL_COMPATIBILITY.md` တွင် exact supported syntax၊ type၊ index၊ transaction စည်းမျဉ်း တစ်ခုချင်းစီကို မြန်မာလိုလည်း ဖော်ပြထားသည်။

## Backup / restore / compaction

`export demo.atomdb demo.atomrows` သည် raw plaintext stream အဖြစ် ထုတ်ပေးသည်။ အရေးကြီးဒေတာအတွက် encrypted backup သာ သုံးရန် အကြံပြုသည်။ `import new.atomdb demo.atomrows` ဖြင့် ဖိုင်အသစ်သို့ import လုပ်နိုင်သည်။

```sh
atomdb --encrypted password-file rel-backup notes.atomdb notes-backup.atombackup backup-password-file
atomdb verify-backup notes-backup.atombackup backup-password-file
atomdb --encrypted new-database-password-file restore restored.atomdb notes-backup.atombackup backup-password-file
atomdb compact demo.atomdb compacted.atomdb
```

Encrypted archive ထုတ်ရာတွင် source password နှင့် backup password သီးခြားနိုင်သည်။ Encrypted destination အတွက် restore command တွင် --encrypted prefix နှင့် destination password ပေးပါ။ Prefix မပါလျှင် plaintext restore ဖြစ်သည်။ Restore အောင်ပြီးမှ count/values/schema/reopen စစ်ပါ။ Source file ကို မဖျက်ပါ။ Compaction က လက်ရှိသိမ်းထားသော record များအတွက် အသစ်ဖန်တီးပြီး old COW pages space ပြန်ရစေသည်။ Encrypted compaction နှင့် key rotation/recovery commands ကို `atomdb help` နှင့် SECURITY_DETAILS.md တွင် ကြည့်ပါ။

## Studio
Windows preview တွင် database ဖွင့်၊ owner reauthentication နှင့် lock၊ table/schema browse၊ data page CRUD၊ SQL/history၊ index၊ integrity၊ backup/restore၊ English/Myanmar navigation စသည်တို့ လက်တွေ့စမ်းထားသည်။ Data အများကြီးအတွက် virtualized bounded 100-record pages ကို သုံးသည်။ Latest exact Windows build နှင့် Android/Linux/macOS/iOS Studio runtime အားလုံး equally verified မဟုတ်သေးပါ။

## Developer SDK
Rust၊ C/C++၊ Dart/Flutter၊ Java/JNI၊ Python၊ Go၊ JS/TS၊ C# package integration ကို [DEVELOPER_QUICKSTART_MM.md](DEVELOPER_QUICKSTART_MM.md) တွင် တိတိကျကျ ဖတ်နိုင်သည်။ Public registry မဟုတ်သေးသော source/package ကို သက်ဆိုင်ရာ platform နှင့် matching native library ဖြင့် သုံးပါ။ Data owner က self-hosted ATOM DB server ကို ကိုယ်ပိုင် auth ဖြင့် ထိန်းထားနိုင်ပြီး user data သည် ATOM developer ပိုင် VPS ကို မဖြတ်ရပါ။

## စမ်းသပ်မှုနှင့် လုံခြုံရေး
File format version မသိသော engine အဟောင်းနှင့် ရော၍ write မလုပ်ပါနှင့်။ Source ကို အရင် backup ထုတ်ပြီး migration/upgrade အပြီး exact verification လုပ်မှ app connection ပြောင်းပါ။ Password မှားသွင်းလျှင် data ဖျက်သည့် feature မပါ။ Encryption သည် malicious process၊ compromised private key၊ physical disk failure အားလုံးကို အလိုအလျောက် မကာကွယ်နိုင်ပါ။ Independent security review နှင့် full production release gate မပြီးသေးသဖြင့် sensitive production data အတွက် ယခု preview ကို မသုံးပါနှင့်။

## လိုင်စင်

ATOM DB core ကို [Apache 2.0](LICENSE) သတ်မှတ်ချက်နှင့်အညီ personal/commercial အခမဲ့သုံးနိုင်သည်။ User database ဖိုင်များသည် user ကိုယ်တိုင်ပိုင်ဆိုင်ပြီး server သို့ အလိုအလျောက်မပို့ပါ။ Optional paid support/tools/hosting သည် core အသုံးပြုခြင်းအတွက် မဖြစ်မနေမဟုတ်ပါ။ [လက်ရှိ OS စစ်ဆေးမှု](CURRENT_FEATURE_MATRIX.md#platform-evidence--do-not-conflate-earlier-os-tests-with-latest-source) ကို ကြည့်ပါ။
