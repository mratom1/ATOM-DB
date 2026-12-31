# ATOM DB .NET SDK (.NET 10)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

0.4.2 source/package metadata; previously verified 0.4.0 local-feed artifacts remain historical, not renamed.
Actual Linux managed local and hybrid-TLS strict remote tests. Install the
version-matched AtomDb.0.4.2.nupkg built locally from this source and added to a local NuGet feed (not published to public NuGet); matching Linux x64 RID
native asset included. Database.Open and Database.ConnectRemote; Execute,
Each, Query, Check (local only), Dispose. Synchronous parameterized base
types with ulong/long preserving 64-bit, byte[] BLOB, strings UTF-8.
Use using-var for lifetime, no same-handle callback re-entry; remote
provisional events and uncertain writes on connection failure are documented.
Do not ship backend private keys to web or mobile clients. Other target
native runtime assets and .NET target versions not verified in this bundle.

## မြန်မာလို အနှစ်ချုပ်

.NET/C# project တွင် target-native AtomDb package/library ကို ချိတ်ပြီး handle ကို သင့်လျော်စွာ dispose လုပ်ပါ။ Parameterized query အသုံးပြုပါ။

Mandatory PQ local owner mode uses a `pq-identity` native library with
`PqOwnerKeyPair.Generate()`, `Database.CreatePqOnly/OpenPqOnly`,
`CaptureRollbackAnchor`, `RotatePqOwner` and `ExecuteAtomicBatch`.
See Smoke/Program.cs. Retain keys and exact anchor separately.
