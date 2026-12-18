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

## Set up the Arch Linux server (once)

These steps assume a domain such as `updates.example.com` whose DNS A/AAAA records point at the server.

**1. Docker**
```sh
sudo pacman -Syu --needed docker docker-compose
sudo systemctl enable --now docker
```

**2. A deploy user that can only run the deploy script**
```sh
sudo useradd --system --create-home --shell /bin/sh p6deploy
sudo usermod -aG docker p6deploy
sudo mkdir -p /opt/p6-updates/data
sudo chown -R p6deploy: /opt/p6-updates
sudo chown 65534:65534 /opt/p6-updates/data      # the service runs as nobody
```

**3. The files.** Copy `server/deploy/*` to `/opt/p6-updates`, including `.env.example`:
```sh
scp server/deploy/compose.yaml server/deploy/Caddyfile server/deploy/deploy.sh server/deploy/.env.example you@server:/tmp/
sudo mv /tmp/{compose.yaml,Caddyfile,deploy.sh,.env.example} /opt/p6-updates/
sudo chown p6deploy: /opt/p6-updates/*  /opt/p6-updates/.env.example
sudo chmod 755 /opt/p6-updates/deploy.sh
```

**4. Settings**
```sh
cd /opt/p6-updates
sudo -u p6deploy cp .env.example .env
sudo -u p6deploy chmod 600 .env
sudo -u p6deploy nano .env     # P6U_TOKEN (openssl rand -hex 32), P6U_DOMAIN
```
- **Caddy or your own proxy.** With `COMPOSE_PROFILES=caddy`, Caddy runs here and gets the HTTPS certificate itself; ports 80 and 443 must be free and open.
- If nginx (or another proxy) already serves 80/443, leave `COMPOSE_PROFILES` empty and proxy the domain to `http://127.0.0.1:8080`.

**5. The CI key.** On your own computer, make a key used only for this:
```sh
ssh-keygen -t ed25519 -N '' -C p6-updates-deploy -f p6u_deploy
```
Put the public key on the server, limited to the deploy script:
```sh
sudo -u p6deploy mkdir -p ~p6deploy/.ssh
echo 'command="/opt/p6-updates/deploy.sh",no-port-forwarding,no-agent-forwarding,no-X11-forwarding,no-pty '"$(cat p6u_deploy.pub)" | sudo -u p6deploy tee -a ~p6deploy/.ssh/authorized_keys
sudo chmod 600 ~p6deploy/.ssh/authorized_keys
```

**6. GitHub settings** (repository → Settings → Secrets and variables → Actions)

| Kind | Name | Value |
| --- | --- | --- |
| Secret | `P6U_TOKEN` | the same token as in `.env` |
| Secret | `P6U_SSH_KEY` | the private key file `p6u_deploy` (then delete your local copy or keep it offline) |
| Secret | `P6U_SSH_KNOWN_HOSTS` | output of `ssh-keyscan -p 22 your.server` |
| Secret | `P6U_SSH_HOST` | the server's address |
| Secret | `P6U_SSH_USER` | `p6deploy` |
| Secret | `P6U_SSH_PORT` | only if SSH is not on 22 |
| Variable | `P6U_URL` | `https://updates.example.com` |
| Variable | `P6U_DEPLOY` | `true` |

In Settings → Environments, create **production** (optionally with yourself as required reviewer, so each deploy waits for a click).

**7. The first deploy.** Run the **Release service** workflow (Actions → Release service → Run workflow). The image is published at `ghcr.io/p6s-fx/p6-updates`.
- The first push makes the package private: open it under your GitHub profile → Packages → p6-updates → Package settings and set it to **Public**, so the server can pull it without logging in.
- Then load the notes of the versions released so far: Actions → **Release notes** → Run workflow, once per tag.

## Day to day

- **New release:** publish it on GitHub as usual. The Release notes workflow sends its notes and downloads to the service.
- **Fix a note:** edit `CHANGELOG.md` on main, then run Release notes again for that tag.
- **Pull a bad release** (hidden from the app and the site, kept on record):
  ```sh
  curl -X PATCH -H "Authorization: Bearer $P6U_TOKEN" -H 'Content-Type: application/json' \
    -d '{"yanked": true, "yank_reason": "Copying could stop halfway; please use 0.12.1"}' \
    https://updates.example.com/v1/releases/0.12.0
  ```
- **Roll back the service:** on the server, `sudo -u p6deploy /opt/p6-updates/deploy.sh <older commit SHA>`.
- **Backups:** `data/backups/releases-YYYY-MM-DD.db`, one a day, the newest 14 kept. To restore, stop the service, copy one over `data/releases.db`, start it again.
- **Logs:** `docker compose logs p6-updates` (start-up, writes, backups and errors only).
