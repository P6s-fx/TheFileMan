# p6-updates

The release notes service for P6 File Manager. It keeps a record of every release and serves it, read-only, to:
- the app, for its update notice and Settings → Software updates;
- the website, for its Releases page.

The full spec is in [docs/07-UPDATES.md](../docs/07-UPDATES.md).

The service is a single Rust binary (axum + SQLite), shipped as a Docker image of about 10 MB. It does no request logging and keeps no IP addresses.

## Run it locally

```sh
cd server
P6U_DB=./data/releases.db P6U_BIND=127.0.0.1:8080 P6U_TOKEN=$(openssl rand -hex 32) cargo run
curl 'http://127.0.0.1:8080/v1/updates?from=0.10.0&os=windows'
```

To load the notes of a version from `CHANGELOG.md`:

```sh
node scripts/release-notes.mjs 0.11.0 > r.json
curl -X PUT -H "Authorization: Bearer $P6U_TOKEN" -H 'Content-Type: application/json' --data-binary @r.json http://127.0.0.1:8080/v1/releases/0.11.0
```

## Set up on the P6s server (once)

The P6s Arch server runs every app from `/srv/docker/<app>` as the `p6s` user, behind a Cloudflare tunnel; GitHub Actions reaches it over Tailscale. p6-updates follows the same pattern:

| | |
| --- | --- |
| Folder | `/srv/docker/p6-updates` (owner `p6s`) |
| Listens on | `127.0.0.1:8840` |
| Public address | `https://fileapi.p6s.in` (tunnel → `http://127.0.0.1:8840`) |
| Image | `ghcr.io/p6s-fx/p6-updates` (the server is already logged in to ghcr.io) |

**1. Folder and settings** (as `p6s`)
```sh
mkdir -p /srv/docker/p6-updates/data
cd /srv/docker/p6-updates
# copy compose.yaml, deploy.sh and .env.example here from server/deploy/
chmod 755 deploy.sh
cp .env.example .env && chmod 600 .env
sed -i "s/^P6U_TOKEN=.*/P6U_TOKEN=$(openssl rand -hex 32)/" .env
grep P6U_TOKEN .env        # this value goes into GitHub as P6U_TOKEN
```

**2. Tunnel and DNS** (needs sudo)
- In `/etc/cloudflared/config.yml`, add above the final `- service: http_status:404` line:
  ```yaml
    - hostname: fileapi.p6s.in
      service: http://127.0.0.1:8840
  ```
- Then:
  ```sh
  sudo cloudflared --config /etc/cloudflared/config.yml ingress validate
  sudo cloudflared tunnel route dns 64479050-e3ac-4135-bac3-240e8a1606e6 fileapi.p6s.in
  sudo systemctl restart cloudflared
  ```
- `route dns` creates the proxied CNAME `fileapi` → `<tunnel id>.cfargotunnel.com`. Instead of that command, you can also add the CNAME in the Cloudflare dashboard.

**3. The CI key.** On your PC:
```sh
ssh-keygen -t ed25519 -N "" -C github-actions-p6updates -f p6updates_deploy
```
On the server, add the public key to `~p6s/.ssh/authorized_keys`. It is limited to the Tailscale network and to the deploy script:
```
from="100.64.0.0/10",restrict,command="/srv/docker/p6-updates/deploy.sh" ssh-ed25519 AAAA… github-actions-p6updates
```

**4. GitHub settings** (TheFileMan → Settings → Secrets and variables → Actions)

| Kind | Name | Value |
| --- | --- | --- |
| Secret | `P6U_TOKEN` | the token from step 1 |
| Secret | `P6U_SSH_KEY` | the private key file `p6updates_deploy` |
| Secret | `P6U_SSH_HOST` | `100.64.213.110` (the server's Tailscale address) |
| Secret | `P6U_SSH_USER` | `p6s` |
| Secret | `TAILSCALE_AUTHKEY` | a Tailscale auth key (reusable, ephemeral), as in the other P6s repos |
| Variable | `P6U_URL` | `https://fileapi.p6s.in` |
| Variable | `P6U_DEPLOY` | `true` |

Then create the environment **production** (Settings → Environments).

**5. First deploy.** Push to main (or Actions → **Release service** → Run workflow). Check `https://fileapi.p6s.in/healthz` shows `ok`, then load the released versions: Actions → **Release notes** → Run workflow, once per tag.

### Another server (no tunnel)

Use the same files in any folder. Set `P6U_UID`/`P6U_GID` to the owner of `data/` (or `chown 65534:65534 data`), and either point your reverse proxy at `http://127.0.0.1:8840`, or uncomment `COMPOSE_PROFILES=caddy` and `P6U_DOMAIN` in `.env` so Caddy serves HTTPS itself (ports 80 and 443 must be free). Set `USE_TAILSCALE=false` as a repository variable if CI can reach the server directly, and put `ssh-keyscan` output in a `P6U_SSH_KNOWN_HOSTS` secret.

## Day to day

- **New release:** publish it on GitHub as usual. The Release notes workflow sends its notes and downloads to the service.
- **Fix a note:** edit `CHANGELOG.md` on main, then run Release notes again for that tag.
- **Pull a bad release** (hidden from the app and the site, kept on record):
  ```sh
  curl -X PATCH -H "Authorization: Bearer $P6U_TOKEN" -H 'Content-Type: application/json' \
    -d '{"yanked": true, "yank_reason": "Copying could stop halfway; please use 0.12.1"}' \
    https://fileapi.p6s.in/v1/releases/0.12.0
  ```
- **Roll back the service:** on the server, `/srv/docker/p6-updates/deploy.sh <older commit SHA>`.
- **Backups:** `data/backups/releases-YYYY-MM-DD.db`, one a day, the newest 14 kept. To restore: `docker compose stop`, copy one over `data/releases.db`, `docker compose start`.
- **Logs:** `docker compose logs p6-updates` (start-up, writes, backups and errors only).
