# ATOM DB Go SDK 0.4.2 source (historical Linux x64 runtime tested)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.
Use module github.com/mratom1/ATOM-DB/sdk/go via local replace with this folder.
Use the matching native library; from Developer SDK root source use-linux-sdk.sh
to configure cgo link and runtime loader paths. Go 1.24.2 tested. The example
examples/developer/go is runnable. Open() for embedded, ConnectRemote() for
strict TLS remote account login. Execute() uses typed prepared params or atomic
local script, ReadOnly() streams only parsed read-only query rows. ExecuteBounded
sets explicit remote budgets. Explicit Close(), never call same handle in a
callback. Use int64/uint64, nil, bool, float64, string or []byte. Remote callback
cancellation/transport error may leave a write outcome uncertain; do not retry
blindly. Caller owns credential buffers. Go cgo runtime linking requires the
correct OS/architecture native library. Linux actual, other targets pending.

## မြန်မာလို အနှစ်ချုပ်

Go SDK သည် native C ABI ကို cgo ဖြင့်ခေါ်သည်။ ကိုက်ညီသော native library နှင့် linker path သတ်မှတ်ပြီး result ကို callback/stream ဖြင့် ဖတ်ပါ။

Mandatory PQ local owner storage: link the `pq-identity` native library,
use `GeneratePqOwner`, `CreatePqOnly`, `CaptureRollbackAnchor`,
`OpenPqOnly`, `RotatePqOwner`; `ExecuteAtomicBatch` and
`NativeGeneration` use the actual C ABI. See `pq_test.go`.
