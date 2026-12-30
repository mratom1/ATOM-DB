# ATOM DB .NET SDK (.NET 10)

> Source candidate 0.4.2; **not published**. Existing verified releases and registry packages remain 0.4.1 until all engine/Studio/platform gates pass. Do not relabel or reuse old artifacts for this version. Authenticated adaptive PQ format is explicit opt-in; old readers reject it at OPEN.

0.4.1 source/package metadata; previously verified 0.4.0 local-feed artifacts remain historical, not renamed.
Actual Linux managed local and hybrid-TLS strict remote tests. Install the
version-matched AtomDb.0.4.1.nupkg built from this source and added to a local NuGet feed; matching Linux x64 RID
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
