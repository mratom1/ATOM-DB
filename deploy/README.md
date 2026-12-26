# Container deployment recipe (development, runtime not verified)

Build from the repository root using Docker. No secrets or databases are embedded in the image. No listener is started by default. The nonroot user (UID/GID 10001) must have access only to its own private database directory and protected credential/certificate inputs. Mount writable data and audit/journal directories and read-only secret files explicitly. Do not publish ports until strict certificate and account-key provisioning, permissions, private network policy and backups are configured. For a container network listener the operator must explicitly pass `--allow-remote`; do not bind directly to the public internet. The recipe is not a tested Docker artifact on this host: Docker and Podman are unavailable. Use the separately tested native Linux server binary for current verification.

## မြန်မာလို အနှစ်ချုပ်

ကိုယ်ပိုင် server/Docker မှာ data directory နှင့် certificate/key ကို သီးခြား mount လုပ်ပါ။ TLS/permissions/backup အရင်ပြင်ပါ။ လက်ရှိ Docker runtime မအတည်ပြုရသေးသဖြင့် verified native Linux server ကို ဦးစားပေးပါ။
