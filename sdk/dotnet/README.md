# ATOM DB .NET SDK (.NET 10)
Actual Linux managed local and hybrid-TLS strict remote tests. Install the
provided AtomDb.0.4.0.nupkg from a local NuGet feed; matching Linux x64 RID
native asset included. Database.Open and Database.ConnectRemote; Execute,
Each, Query, Check (local only), Dispose. Synchronous parameterized base
types with ulong/long preserving 64-bit, byte[] BLOB, strings UTF-8.
Use using-var for lifetime, no same-handle callback re-entry; remote
provisional events and uncertain writes on connection failure are documented.
Do not ship backend private keys to web or mobile clients. Other target
native runtime assets and .NET target versions not verified in this bundle.
