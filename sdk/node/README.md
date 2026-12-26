# ATOM DB Node / TypeScript SDK
Local developer-preview npm package, no publication. Install the supplied
atomdb-embedded-0.4.0.tgz with npm install --offline. Linux x64 Node-API
addon and matching native library bundled; TypeScript declarations included.
Database (embedded) and RemoteDatabase (strict hybrid TLS, key login) call
the actual independent native engine. Execute supports typed binds, each
streams native read-only rows, query returns bounded collected rows, check
local integrity, close explicitly. Use BigInt unsigned keys, int64(BigInt)
for signed 64-bit, Buffer for BLOB; safe Number for integer/finite real
(whole-number floating parameters currently typed as integers). Remote
write outcomes may be uncertain after failure/cancel. No public-front-end
private keys. Synchronous; use workers/queues. Native binary is Linux x64
only in this package; other OS require matching tested native addon/library.

## မြန်မာလို အနှစ်ချုပ်

Node.js/TypeScript တွင် local native addon သုံးပါ။ 64-bit ID အတွက် BigInt သုံးပြီး synchronous query များကို busy event loop မှ သီးခြား worker ထဲ run သင့်သည်။
