# PearLink Self-Hosting Guide (`pearlink-server`)

`pearlink-server` is a lightweight (~10 MB RAM), RAM-only WebSocket signaling server for PearLink's **6-digit pairing mode** (`Connection Mode → Self-Hosted Server`).

- **Signaling only:** `pearlink-server` matches 6-digit rooms (`XXX-XXX`) and forwards the compressed handshake over WebSocket. **Zero file bytes** ever pass through the server—transfers remain 100% direct P2P over encrypted **QUIC (TLS 1.3 + SAS)**.
- **Zero-disk default:** By default, logging, dashboard, user management, and STUN are all disabled (`false`), so the container runs completely read-only with no persistent state.

---

## 1. Quickstart (Docker Compose + `.env`)

1. **Create a `.env` file** for your master token instead of placing secrets in `docker-compose.yml`:
   ```bash
   cat <<'EOF' > .env
   PEARLINK_TOKEN=<YOUR_TOKEN>
   EOF
   chmod 600 .env
   ```
2. **Uncomment `env_file:` in `docker-compose.yml`**:
   ```yaml
   env_file:
     - .env
   ```
3. **Optional persistent `/data` (only if enabling `PEARLINK_LOG`, `PEARLINK_DASHBOARD`, or `PEARLINK_USER_MANAGEMENT`)**:
   - You do **not** need to remove `read_only: true`.
   - Mount `./data:/data` and either set `user: "1000:1000"` in `docker-compose.yml` or match the distroless `nonroot` UID/GID on the host:
     ```bash
     mkdir -p data
     chown 65532:65532 ./data
     ```
   - `/data` becomes writable while the rest of the container filesystem remains strictly `read_only: true`.
4. **Start or update the container** (pulls the prebuilt multi-arch image from `ghcr.io/ritolino/pearlink-server:latest`):
   ```bash
   docker compose pull && docker compose up -d
   ```
   *(Prefer building from local source instead? Run `docker compose up -d --build`.)*

---

## 2. Network Architecture & Security

### Port Separation
| Port | Protocol | Endpoints | Exposure |
| :--- | :--- | :--- | :--- |
| **`8787`** | TCP (`HTTP`/`WS`) | `/ws`, `/healthz` | **Public** (behind TLS reverse proxy / Cloudflare Tunnel) |
| **`8788`** | TCP (`HTTP`) | `/dashboard`, `/api/*` | **LAN / VPN ONLY — NEVER expose publicly** |
| **`3478`** | UDP | Built-in STUN (optional) | Public only if `PEARLINK_STUN_ENABLED=true` |

> [!CAUTION]
> **Never expose port `8788` to the internet.** The internal admin dashboard and `/api/*` endpoints have no network authentication and are designed strictly for trusted LAN or VPN access.

### Docker Network Isolation
Attach `pearlink-server` to a dedicated Docker bridge network shared **only** with your reverse proxy or `cloudflared` container, isolated from other services on your server or NAS.

---

## 3. Cloudflare Tunnel Example

1. In Cloudflare Zero Trust → **Tunnels** → **Published application routes**, add:
   - **Public hostname:** `https://<your-domain>`
   - **Service:** `http://pearlink-server:8787`
   > **Note:** `HTTP` is used only on the internal Docker bridge between `cloudflared` and `pearlink-server`. All external traffic between clients and Cloudflare is encrypted over `HTTPS` / `WSS`.
2. In your Cloudflare zone **Network** settings, verify **WebSockets** is **On**.
3. Keep `PEARLINK_TRUST_CLOUDFLARE=true` so `pearlink-server` reads the real client IP from `CF-Connecting-IP` for rate limiting and ban enforcement.
   - If you use Nginx, Caddy, Traefik, or direct LAN instead of Cloudflare, set `PEARLINK_TRUST_CLOUDFLARE=false`.
4. **Optional WAF hardening:** Add a Cloudflare **WAF Geo-Block** (allow only expected countries) and **Rate Limiting** on `/ws`.

---

## 4. Master Token vs. Friend Tokens & Internal Dashboard

- **Master Token (`PEARLINK_TOKEN` in `.env`):**
  - Administrative / owner token.
  - Does **not** appear in *Users & Tokens*, is never auto-banned, and cannot be revoked from the dashboard UI.
- **Friend Tokens (`PEARLINK_USER_MANAGEMENT=true` + `PEARLINK_DASHBOARD=true`):**
  - Open `http://192.168.x.x:8788/dashboard` from your LAN/VPN.
  - Create individual **Friend Tokens** that can be renamed, suspended, banned, or revoked at any time, with per-user transfer statistics.
  - **Multi-IP anomaly detection:** flags tokens seen from `2+` simultaneous IPs or `3+` distinct IPs within 24 hours; set `PEARLINK_AUTO_SUSPEND_MULTI_IP=true` to suspend them automatically.
  - **Failed-attempt ban:** after `PEARLINK_MAX_FAILED_ATTEMPTS` (default `3`) failed pairing attempts, the IP (and friend token) is banned in `/data/bans.json` and can be unbanned in 1 click from the dashboard.

---

## 5. Environment Variables Reference

| Variable | Default | Description |
| :--- | :--- | :--- |
| `PEARLINK_PORT` | `8787` | Public signaling WebSocket / health port (`/ws`, `/healthz`) |
| `PEARLINK_TOKEN` | *(unset)* | Optional Master Pre-Shared Key (recommended via `.env`) |
| `PEARLINK_TTL_SECS` | `300` | 6-digit room expiration in seconds |
| `PEARLINK_MAX_ROOMS` | `256` | Maximum concurrent active rooms in RAM |
| `PEARLINK_MAX_CONNECTIONS` | `10` | Maximum concurrent WebSocket connections |
| `PEARLINK_TRUST_CLOUDFLARE` | `true` | Trust `CF-Connecting-IP` header (`false` outside Cloudflare) |
| `PEARLINK_MAX_FAILED_ATTEMPTS` | `3` | Failed attempts before permanent IP/token ban |
| `PEARLINK_STUN_ENABLED` | `false` | Enable built-in RFC 5389 UDP STUN responder |
| `PEARLINK_STUN_PORT` | `3478` | UDP port for built-in STUN |
| `PEARLINK_LOG` | `false` | Opt-in JSONL transfer summary log (`/data/transfers.jsonl`, max 5,000 lines) |
| `PEARLINK_DASHBOARD` | `false` | Enable internal LAN-only admin dashboard |
| `PEARLINK_USER_MANAGEMENT` | `false` | Enable opt-in Friend Tokens & multi-IP anomaly detection |
| `PEARLINK_AUTO_SUSPEND_MULTI_IP` | `false` | Automatically suspend Friend Tokens on multi-IP anomalies |
| `PEARLINK_ADMIN_PORT` | `8788` | Internal-only admin/dashboard HTTP port |
| `PEARLINK_LOG_RETENTION_DAYS` | `7` | Retention window in days for `/data/transfers.jsonl` |
| `PEARLINK_DATA_DIR` | `/data` | Directory for optional logs, users, and bans |

---

## 6. Post-Deploy Verification (`curl`)

1. **Unauthenticated check (must return `401 Unauthorized` when `PEARLINK_TOKEN` is set):**
   ```bash
   curl -i https://<your-domain>/healthz
   ```
2. **Authenticated check (must return `200 OK`):**
   ```bash
   curl -i -H "Authorization: Bearer <YOUR_TOKEN>" https://<your-domain>/healthz
   ```
   Expected JSON body:
   ```json
   {"ok":true,"version":"2.0.0","auth_required":true,"stun_port":null}
   ```
3. **Normal runtime behavior:**
   - Once two peers pair and start transferring, **`Active Rooms` returns to `0`** because `pearlink-server` only handles initial signaling (bytes travel direct P2P over QUIC).
   - Transfer statistics and logs update once the transfer completes.
