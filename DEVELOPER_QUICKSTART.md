# ATOM DB Developer SDK 0.4.2 — current stable SDK source

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

Choose embedded for offline mobile/desktop/server-local storage, or remote for an application backend connecting to ATOM DB server. Both use the independent Rust engine and .atomdb files. The [verified 0.4.2 native SDK release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) includes Windows, Linux and macOS x64/ARM64, Android AAR, and iOS XCFramework. Older integrated Linux bundle examples remain historical 0.4.0. [PyPI 0.4.2](https://pypi.org/project/atomdb-sdk/0.4.2/) and [GitHub universal Node 0.4.2](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz) are live and verified; [npm registry 0.4.2](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2) published, signed provenance and fresh consumer tests passed. No full production certification.

## Start here — Linux x86-64 developer bundle

Extract the ZIP and run from its root:

    source ./use-linux-sdk.sh
    export ATOMDB_DEMO_PASSWORD='replace-with-a-strong-local-test-password'

Native library: native/linux-x64/libatomdb.so. CLI/server and static library are in the same directory. Applications should keep password/private keys in protected storage, not checked-in code or distributable clients. Examples create a NEW database; existing destinations refused.

### Python

Install from PyPI: `python -m pip install atomdb-sdk`. For the historical local wheel (no public index):

    python -m pip install --no-index packages/atomdb_sdk-0.4.0-py3-none-linux_x86_64.whl
    python examples/developer/python/quickstart.py notes.atomdb

    from atomdb import connect, Unsigned
    with connect("new.atomdb", create=True, password=b"...") as db:
        db.execute("CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)")
        db.execute("INSERT INTO notes VALUES(?,?)",(Unsigned(1),"မြန်မာ"))
        print(db.query("SELECT note FROM notes WHERE id=?",(Unsigned(1),)))

Use each() to stream large results; query collection is bounded. The packaged wheel bundles the matching native library and discovers it automatically.

### Node.js / TypeScript

Public npm 0.4.2: `npm install @mratom/atomdb@0.4.2`; checksum-identical GitHub fallback: `npm install https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz`. Universal package selects the matching native library at runtime; embedded only. The following historical local bundle example is also supported.

    mkdir my-app && cd my-app
    npm init -y
    npm install --offline ../packages/atomdb-embedded-0.4.0.tgz
    cp ../examples/developer/node/quickstart.js .
    node quickstart.js notes.atomdb

    const {Database}=require('@mratom/atomdb');
    const db=new Database('new.atomdb',{create:true,password:Buffer.from('...')});
    db.execute('CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)');
    db.execute('INSERT INTO notes VALUES(?,?)',[1n,'မြန်မာ']);
    console.log(db.query('SELECT * FROM notes'));
    db.close();

Node-API addon bundles its native shared library. Type declarations included; BigInt for 64-bit unsigned IDs; int64(BigInt) for explicit signed bind; Buffer for BLOB; Number for safe integers and finite fractional reals. Synchronous calls should run in workers for busy server/GUI use. No browser JS direct storage binding yet.

### Go

    source ./use-linux-sdk.sh
    cd examples/developer/go
    go run . notes.atomdb

In existing project use local module github.com/mratom1/ATOM-DB/sdk/go via replace pointing to extracted sdk/go; cgo and C compiler required. Import as atomdb; Open(path, Options{Create:true,Password:...}), Execute(sql, []any{uint64(...),text},callback), ReadOnly, Check, Close. Environment script sets CGO_LDFLAGS and loader path. Signed/unsigned explicit types.

### C#

    dotnet new console -n MyApp
    cd MyApp
    dotnet add package AtomDb --version 0.4.0 --source ../packages

    using AtomDb;
    using var db=Database.Open("new.atomdb",create:true,password:passwordBytes);
    db.Execute("CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)");
    db.Execute("INSERT INTO notes VALUES(?,?)",[1UL,"မြန်မာ"]);
    foreach(var row in db.Query("SELECT * FROM notes")) Console.WriteLine(row[1]);

.NET 10 managed package includes Linux x64 native RID asset. Source and actual smoke program in sdk/dotnet.

### C / C++

    source ./use-linux-sdk.sh
    cc -Iinclude examples/developer/c/quickstart.c -Lnative/linux-x64 -latomdb -o quickstart
    ./quickstart notes.atomdb

C++ uses the same extern-C header and stable ABI. Mode bits CREATE/RELATIONAL/ENCRYPTED, optionally JOURNALED on verified Unix. Dynamic library or static libatomdb.a (platform linker dependencies required). Callbacks borrow data only during call.

### Java / Kotlin

    javac -cp sdk/android/atomdb-java.jar -d . examples/developer/java/Quickstart.java
    java -Djava.library.path=native/linux-x64 -cp .:sdk/android/atomdb-java.jar Quickstart notes.atomdb

Actual Java 21 JVM test, Java library compiled to Java 8 bytecode. Kotlin can call the Java API. Android requires building JNI adapter for target ABI, with actual Android native core libraries; the Linux JNI JAR alone is not an Android AAR/device-certified release.

### Flutter / Dart

    cd sdk/dart
    dart pub get --enforce-lockfile
    dart run example/main.dart ../../native/linux-x64/libatomdb.so notes.atomdb

Use sdk/dart as local path package and matching OS library. Native DB operations in worker isolate. Java/Dart currently embedded SDKs; native remote C ABI and four language remote SDKs implemented separately.

### Rust

Use complete source checkout or delivered source package as local Cargo path dependency. RelDb::create_encrypted, sql::execute_script, PreparedStatement, RelClient. From complete source: cargo run --release --example sdk_quickstart -- NEW.atomdb.

## Backend / website

Native library built with strict hybrid X25519MLKEM768 TLS1.3 + AES-256-GCM and optional database-pinned ML-DSA owner/reader login (AUTH3). Backend holds its own scoped credentials/private key, not the browser. Provision trusted users in SECURITY_DETAILS.md, initialize schema through trusted embedded tool, then:

    native/linux-x64/atomdb-server serve-rel db.atomdb db-password-file users-file tls-cert.pem tls-key.pem audit.log 127.0.0.1:7040 --require-owner-keys --rel-journal

Python:

    from atomdb import connect_remote
    with connect_remote("127.0.0.1:7040","localhost","ca.pem","reader",account_password,
                        db_identity=trusted_db_id,private_key_der=local_private_der) as db:
        print(db.query("SELECT label FROM items"))

Go: ConnectRemote(RemoteOptions{Address, Hostname, CAFile, Username, Password, DatabaseIdentity, PrivateKeyDER}).
Node: new RemoteDatabase({address,hostname,caFile,username,password,dbIdentity,privateKeyDER}).
C#: Database.ConnectRemote(new RemoteOptions(...)).
Native exports atomdb_remote_open, atomdb_remote_sql, atomdb_remote_query (parsed read-only gate) and atomdb_remote_capability. Four wrappers use actual scoped account ACL; no bypass of verified CA/hostname. Auth3 requires password + proof, key stays client-side. Classical fallback disabled by default in new wrappers. The previous hybrid transport profile uses regular trusted certificate PKI. Explicit strict ML-DSA-65 certificate policy is available through server CLI --strict-pq-certs, Rust/C and Python require_pq_cert=True; see SECURITY_DETAILS.md.

examples/developer/python/backend.py is a real loopback-only HTTP API with bearer gate and parameterized POST/GET/PATCH/DELETE, tested against actual key-protected remote server. Create items table id UNSIGNED PRIMARY KEY, label TEXT. Environment: ATOMDB_ADDRESS, ATOMDB_HOSTNAME, ATOMDB_CA_FILE, ATOMDB_USERNAME, ATOMDB_PASSWORD_FILE, ATOMDB_DATABASE_ID, ATOMDB_PRIVATE_KEY_FILE, ATOMDB_DEMO_API_TOKEN. Production apps require own end-user auth/RBAC, validation, HTTPS reverse proxy and audit. No browser receives private database credentials.

## Deliberate limits

Remote statements/resource budgets enforced. Rows provisional until success; transport failure/cancellation may leave write outcome uncertain, never blindly retry. Embedded atomic scripts and local nested savepoints available. General multi-writer transaction semantics, complete operational key lifecycle, broader SQL/cluster features, production signing and full platform runtime remain incomplete. Native Windows/Android/Apple packages and tested SQLite/PostgreSQL/MySQL/MariaDB/MongoDB migrations now exist; see the current matrix for exact scope and caveats. See TEST_REPORT_SDK.md and CURRENT_FEATURE_MATRIX.md.

## Atomic batches and verified record interchange

Use Python RemoteDatabase.execute_batch(sql, params, on_row) with explicit batch server command 17; access to every referenced table is checked before execution. See SQL_DETAILS.md. CSV/JSONL typed migration command examples and exact verification are under tools/migration/README.md.

## မြန်မာလို အနှစ်ချုပ်

မိမိ OS/CPU နှင့် ကိုက်ညီသော native SDK ကို ရယူပြီး local project ထဲတွင် သက်ဆိုင်ရာ language wrapper ဖြင့် ခေါ်သုံးပါ။ Linux x86-64 bundle ကို ဖြည်ပြီး use-linux-sdk.sh ကို source လုပ်၍ library path သတ်မှတ်နိုင်သည်။ Password/key ကို source code ထဲ hardcode မလုပ်ပါနှင့်။ ဥပမာများသည် database ဖိုင်အသစ်ဖန်တီးပြီး မူရင်းဖိုင်ကို overwrite မလုပ်ပါ။ [မြန်မာ Developer Guide](DEVELOPER_QUICKSTART_MM.md) တွင် အဆင့်လိုက်ကြည့်နိုင်သည်။

## License and platform downloads

ATOM DB core is [Apache-2.0](LICENSE) for commercial and personal projects. Keep the license and applicable notices when redistributing. Choose a tested artifact for your OS and architecture from the [current OS evidence](CURRENT_FEATURE_MATRIX.md#platform-evidence--do-not-conflate-earlier-os-tests-with-latest-source). No mandatory ATOM account, license key or relay is needed for local embedded or self-hosted use. Use test data until the applicable production gates pass.

မြန်မာ။ ကိုယ်ပိုင် App တွင်လည်း စီးပွားဖြစ် App တွင်လည်း Apache 2.0 စည်းကမ်းအတိုင်း အသုံးပြုနိုင်သည်။ လိုအပ်သော license/notice များကို distribution ထဲထားပါ။ သင့် OS နှင့် architecture စမ်းသပ်အောင်မြင်ထားသော package ကိုသာ ရွေးပါ။

## Direct source / GitHub native SDK (no public registry required)

Download the matching OS/CPU package from [Releases](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), verify its SHA-256 against SHA256SUMS, extract it, and run from the package root. A native binary is not interchangeable across OS or CPU.

Linux/macOS, source Python wrapper:
```sh
export PYTHONPATH="$PWD/sdk/python"
python /path/to/your/app.py
```
Windows PowerShell, source Python wrapper:
```powershell
$env:PYTHONPATH = Join-Path (Get-Location) "sdk/python"
python C:\path\to\your\app.py
```
The wrapper finds the matching bundled native library automatically. An actual independently downloaded Linux x64 release archive was verified, imported from a separate consumer directory, and encrypted CRUD/reopen succeeded.

```python
from getpass import getpass
from atomdb import connect, Unsigned
password = getpass("Database owner password: ").encode("utf-8")
with connect("new.atomdb", create=True, password=password) as db:
    db.execute("CREATE TABLE items (id UNSIGNED PRIMARY KEY, name TEXT NOT NULL)")
    db.execute("INSERT INTO items VALUES (?, ?)", (Unsigned(1), "မြန်မာ"))
    print(db.query("SELECT name FROM items WHERE id=?", (Unsigned(1),)))
```

For source builds (Rust 1.90), clone the public source and build the independent engine:
```sh
git clone https://github.com/mratom1/ATOM-DB.git
cd ATOM-DB
cargo build --release --locked --lib
```
The source examples are in `examples/developer/` and `examples/sdk_quickstart.rs`. A Rust application may reference the Git source as a dependency (pin a verified tag):
```toml
[dependencies]
atomdb = { git = "https://github.com/mratom1/ATOM-DB.git", tag = "sdk-0.4.2" }
```
The release includes the native C ABI header and library; Android uses the verified AAR and Java/Kotlin wrapper; iOS uses the XCFramework. For public Python and npm registry installs, the package names are `atomdb-sdk` and `@mratom/atomdb`. The Python wheels have all six native consumer gates passed, including manylinux_2_28 repair; the npm universal gate passed. Public PyPI 0.4.2 publication succeeded; use `pip install atomdb-sdk==0.4.2`. The 0.4.2 Node universal SDK is published: `npm install @mratom/atomdb@0.4.2`; GitHub fallback: `npm install https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz`. Both 0.4.2 packages passed fresh Linux consumer installation and encrypted CRUD/reopen, including strict PQ-only rotation. No mandatory ATOM service or internet is needed for embedded use once installed.

မြန်မာ။ GitHub Release မှ OS/CPU ကိုက်ညီသည့် native SDK ရယူပါ။ Python wrapper ကို PYTHONPATH ထည့်၍ app ထဲမှာ တိုက်ရိုက် import လုပ်နိုင်သည်။ Linux x64 released SDK ကို download၊ SHA စစ်၊ သီးခြား consumer directory မှ native encrypted CRUD/reopen အမှန်တကယ် စမ်းအောင်ပြီးဖြစ်သည်။ Source code ကိုလည်း clone လုပ်၍ Rust build သို့မဟုတ် Git dependency အဖြစ် ခေါ်နိုင်သည်။ Python wheel/npm artifact များကို platform ၆ မျိုးစလုံး install runtime စမ်းပြီး public registry နှစ်ခုစလုံး တင်ထားသည်။ Public registry မှလည်း အသစ် install လုပ်ပြီး encrypted CRUD/reopen အောင်သည်။


### GitHub Python packages: automatic OS/CPU selection

`python -m pip install --no-deps --require-hashes -r https://raw.githubusercontent.com/mratom1/ATOM-DB/main/release/python-requirements-0.4.2.txt` selects the matching verified wheel among the six supported platform tags using environment markers, downloads from the public GitHub release and verifies the pinned SHA-256. Linux x64 actual fresh-venv install and encrypted CRUD/reopen passed. Requires Python >=3.10 and a supported OS/CPU (Linux glibc >=2.28, macOS >=13, supported Windows x64/ARM64).

မြန်မာ။ Command တစ်ကြောင်းဖြင့် မိမိ OS/CPU ကို အလိုအလျောက်ရွေး၊ GitHub release မှ download လုပ်ပြီး SHA-256 စစ်၍ pip install လုပ်နိုင်သည်။ Linux x64 အစစ်စမ်းအောင်ထားသည်။ PyPI 0.4.2 တွင်လည်း တင်ပြီးဖြစ်သည်။


**PyPI live — Python:** `python -m pip install atomdb-sdk==0.4.2`. [0.4.2 on PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/) includes all six Windows/Linux/macOS x64/ARM64 wheels. A fresh venv actually downloaded from PyPI and passed encrypted CRUD/reopen. This is the embedded SDK; server/PQ native builds are separate.

မြန်မာ။ PyPI တွင် Python embedded SDK ကို တင်ပြီးဖြစ်သည်။ pip က ကိုယ့် OS/CPU အတွက် wheel တစ်ခုသာ ရွေးမည်။
