# ATOM DB Studio (development)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

Community Studio source version 0.4.2; separate owner-signed [Windows 0.4.2](https://github.com/mratom1/ATOM-DB/releases/tag/studio-pro-0.4.2-windows) and [Linux 0.4.2](https://github.com/mratom1/ATOM-DB/releases/tag/studio-pro-0.4.2-linux) Studio Pro installers passed actual upgrade and launch; macOS Studio Pro 0.4.2 remains unqualified. This repository is the community source, not the separately distributed private Studio Pro.
Flutter owner-management client calling the independent Rust native engine
through the repository's Dart FFI SDK, with one native session in a worker
isolate so database operations do not block the Flutter UI.

- Local database create/open, encrypted by default and required for owner
  writes from Studio; optional 32-byte external key file.
- Plaintext databases have no cryptographic owner proof; Studio restricts them
  to a parsed native read-only SQL statement. A plaintext file is not
  protected from someone who can access it outside Studio.
- Owner is verified by opening the authenticated encrypted file with its actual
  password/key, not a UI PIN or made-up account. Sensitive schema/delete,
  SQL write and encrypted backup actions require re-opening with the owner
  credentials; a failed reauthentication leaves the session locked.
  Five-minute inactivity/manual lock closes the open native handle and clears
  displayed data/history. App pause also requests lock. In-flight operations
  complete or fail before locking; this is not a force-kill of a transaction.
  Password/key bytes are wiped in native input buffers and worker byte arrays;
  Dart immutable text and OS process memory cannot be guaranteed erased.
  No password, key contents or account are stored in preferences.
- Native explorer (SHOW TABLES, DESCRIBE, SHOW INDEXES, SHOW CHECKS,
  SHOW FOREIGN KEYS, SHOW STATUS), 100-row primary-key pages, CRUD, table
  create/rename/drop, add column, index create/drop/rebuild, SQL editor and
  history, EXPLAIN ANALYZE, authenticated archive creation and verified
  encrypted restore to a new file (never overwrite). Integrity checker.
  Bounded result collection, last SQL result only.
- English/Myanmar navigation with Material responsive layout. Local file paths
  are direct native files; run Windows first. Android/iOS document-provider
  import/export and native packaging require specific platform integration.
  Advanced SQL syntax highlighting, online clustering/remote Studio login,
  fully localized errors, fine-grained local users, production installers,
  and security review remain pending; server currently has distinct Admin,
  Writer and Read-only roles. Owner/Admin separation for multi-user server
  management is future work, not a demonstrated new role.

For Windows development: generate Flutter runner once with
flutter create --platforms=windows --project-name atom_db_studio --org com.atom --no-pub .
inside studio (preserve the existing source), use matching Rust
cargo build --release --lib from repo root, place atomdb.dll alongside
the Windows executable, pub get/build Windows. Set
ATOMDB_NATIVE_LIBRARY to the matching native binary for worker integration tests.
flutter test otherwise runs the home widget test and skips native worker.
Actual target OS status recorded separately from source; do not claim an
unexecuted platform passed.

## မြန်မာလို အနှစ်ချုပ်

ATOM DB Studio သည် Flutter management UI ဖြစ်သည်။ Database/table/query/data management ကို စမ်းသုံးနိုင်သည့် platform/build နှင့် ကျန် runtime လိုအပ်ချက်ကို test report မှာ စစ်ပါ။
