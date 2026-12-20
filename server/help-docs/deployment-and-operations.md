# Deployment and operations

This page is for the person who runs Omnexiar on a server. It covers how a change reaches the server, first-time set-up, every environment setting, backups, the rules for changing the database, logs and health checks, and rotating secrets.

The architecture is described in [Architecture](architecture.md). Most keys for outside services are now saved in the app, by an owner. See [Integrations and API keys](admin/integrations-and-api-keys.md).

## How a change is deployed

1. A change is pushed to the `main` branch, usually by merging a pull request.
2. The GitHub Actions workflow `.github/workflows/deploy.yml` starts. It checks that the repository secrets `DEPLOY_SSH_KEY` and `DEPLOY_KNOWN_HOSTS` exist, sets up SSH to the server, and runs `sh docker/deploy.sh`.
3. **Backup.** `docker/deploy.sh` first runs `docker/backup.sh` on the server.
4. **Copy.** It copies the working tree to the server with rsync, leaving out what `.dockerignore` lists and keeping the server's `.env.docker`.
5. **Build.** It tags the running image as `omnexiar-app:previous`, then builds the new image while the site keeps serving.
6. **Swap.** It starts the new app and Caddy containers.
7. **Health check.** It waits up to about two minutes for the app container to report healthy. If the new version is not healthy, the script puts the previous image back by itself and the deploy fails.

Only one deploy runs at a time. A newer push waits for the running one.

**Changes that do not deploy.** The workflow ignores pushes that change only files under `docs/`, `desktop/` or `mobile/`, or any `*.md` file. A change to these documents alone does not reach the server. They are included the next time a code change deploys. The in-app Help page shows the documents that were in the last deployed image.

**Manual rollback.** In GitHub, open Actions, Deploy, **Run workflow**, and tick **Put the previous version back instead of deploying**. This runs `sh docker/deploy.sh --rollback`, which tags `omnexiar-app:previous` as the current image and restarts the app. Only one previous version is kept. A rollback does not undo database changes.

You can also run the script from a computer that has SSH access: `sh docker/deploy.sh` or `sh docker/deploy.sh --rollback`. The host name and folder come from `OMX_DEPLOY_HOST` (default `omnexiar-vps`) and `OMX_DEPLOY_DIR` (default `/opt/omnexiar`).

## First-time set-up

You need a server with Docker and Docker Compose, a domain that points at it, and ports 80 and 443 free.

1. Copy the code to the server.
2. Run `sh docker/init-env.sh YOUR-DOMAIN`. It writes `.env.docker` with fresh random secrets: the database password, `AUTH_SECRET`, `BOOTSTRAP_TOKEN` and `NEXT_SERVER_ACTIONS_ENCRYPTION_KEY`. It never prints them and refuses to overwrite an existing file. Keep this file secret and out of version control.
3. Add the production seal certificate to `.env.docker`: `SEAL_P12_BASE64` (the `.p12` file, base64-encoded) and `SEAL_P12_PASSPHRASE`. In production, contracts cannot be sealed without them. See [Contracts](user/contracts.md).
4. Start it: `docker compose --env-file .env.docker up -d --build`. The schema is applied when the app starts.
5. When the domain's DNS points at the server, Caddy gets a certificate on its own. Production uses `__Host-` cookies, so sign-in needs HTTPS.
6. Create the first owner. On an empty database, open `https://YOUR-DOMAIN/register?invite=<BOOTSTRAP_TOKEN>`, using the value from `.env.docker`. This works once, while there are no accounts.
7. Sign in and follow Settings, Setup guide. Then add email, and any other keys, under Settings, Integrations & API keys. Add `docker/backup.sh` to cron (see Backups).

If ports 80 and 443 are taken, set `OMX_HTTP_PORT` and `OMX_HTTPS_PORT` in `.env.docker`. To also serve `www.YOUR-DOMAIN`, set `OMX_WWW=1` once its DNS points here.

Demo data is only for test copies: it must never be loaded on real data.

## Environment settings that remain

These are every `process.env` name the app reads. "Required" means the app will not start, or a feature cannot work, without it.

| Name | Required | What it does |
|---|---|---|
| `ALLOWED_EMAIL_DOMAINS` | No | A comma list of email domains. When set, only addresses at those domains can be invited |
| `APP_URL` | Yes | The public address, like `https://YOUR-DOMAIN`. Used in emails, PDFs, SSO, the MCP address and the Wise webhook. Docker sets it from the domain |
| `AUTH_SECRET` | Yes | A random string of at least 32 characters. Signs sessions and job tokens, and is the base for encrypting saved keys. See Rotating secrets |
| `BOOTSTRAP_TOKEN` | First set-up | The one-time token in the link that creates the first owner on an empty database |
| `CHAT_STORAGE_QUOTA_GB` | No | The total chat file storage in gigabytes. Default 10 |
| `CHAT_UPLOAD_MAX_MB` | No | The largest chat file in megabytes. Default 25 |
| `DATABASE_URL` | Yes | The database address. PostgreSQL in Docker. A `file:` path means SQLite |
| `INVOICE_REMINDERS` | No | Set to `off` to stop automatic invoice payment reminders |
| `MAIL_DKIM_SELECTORS` | No | A comma list of DKIM selectors the sending-domain check looks for |
| `MAIL_SPF_INCLUDE` | No | The SPF include the sending-domain check expects. Default `_spf.mail.hostinger.com` |
| `MFA_ENCRYPTION_KEY` | No | A 32-byte key, base64-encoded, for encrypting two-factor secrets and the Slack webhook. If unset, a key is derived from `AUTH_SECRET` |
| `NODE_ENV` | Yes | `production` on a live server. The production start sets it |
| `OMX_ASSISTANT_TEST` | Never in production | Test-only switch for the assistant. Leave unset |
| `OMX_JOB_TEST` | Never in production | Test-only switch for the automatic invoice job. Leave unset |
| `PORT` | No | The port the app listens on. Default 3000 |
| `REDIS_URL` | No | A Redis address. When set, realtime is shared between several app instances. Docker sets it |
| `REQUIRE_2FA_ROLES` | No | The roles that must use two-factor authentication. Default `ADMIN,MANAGER,FINANCE`. Set it empty to switch the requirement off |
| `SEAL_CONTACT` | No | The contact address written in the sealed PDF. Default `legal@omnexiar.com` |
| `SEAL_P12_BASE64` | Yes in production | The seal certificate (a `.p12` file), base64-encoded |
| `SEAL_P12_PASSPHRASE` | Yes in production | The passphrase for the seal certificate |
| `TIME_REMINDERS` | No | Set to `off` to stop timesheet reminders |
| `TRUST_PROXY` | No | Set to `1` when a trusted proxy such as Caddy sets `X-Forwarded-For`. Docker sets it |
| `UPLOAD_DIR` | No | Where chat files are kept. Default `.data/uploads`. Docker sets `/data/uploads` |
| `WISE_MATCHING` | No | Set to `off` to stop Wise payment matching |
| `__NEXT_PRIVATE_ORIGIN` | Internal | Set by the server itself for Next.js. Do not set it |

Two more settings are read by name or by Next.js, not through `process.env`:

| Name | What it does |
|---|---|
| `INVOICE_AUTO` | Set to `off` to stop automatic draft invoices. See [Finance and invoicing](user/finance-and-invoicing.md) |
| `NEXT_SERVER_ACTIONS_ENCRYPTION_KEY` | A fixed key that keeps server action IDs the same between deploys, so open browser tabs keep working after a deploy. It is set at build time and at run time. Do not change it casually |

## Settings that moved into the app

These are saved by an owner in Settings, **Integrations & API keys**, and encrypted. A value saved in the app wins. If there is none, the server environment is used, so a server that already sets them keeps working. None of them is required in the environment.

| Name | Where in Settings | What it is |
|---|---|---|
| `ANTHROPIC_API_KEY` | AI assistant | The key for Ask Omnexiar |
| `SMTP_URL` | Email, Mail server login | The mail server login |
| `MAIL_FROM` | Email, Default sender | The default sender |
| `SMTP_URL_<DOMAIN>` | Email, Trading name mailboxes | A mailbox login for one trading name's sending domain |
| `WISE_API_TOKEN` | Wise payments | The Wise API token |
| `WISE_PRIVATE_KEY` | Wise payments | The Wise signing key |
| `WISE_API_BASE` | Wise payments | Live or sandbox |
| `VAPID_PUBLIC_KEY`, `VAPID_PRIVATE_KEY`, `VAPID_SUBJECT` | Push notifications | Your own browser push keys. Otherwise they are created automatically |
| `APNS_KEY_ID`, `APNS_TEAM_ID`, `APNS_KEY_P8`, `APNS_BUNDLE_ID`, `APNS_ENV` | Push notifications | iPhone push |
| `SSO_ISSUER`, `SSO_CLIENT_ID`, `SSO_CLIENT_SECRET`, `SSO_PROVIDER_NAME`, `SSO_DOMAINS` | Single sign-on | The identity provider |

## Settings read by Docker

These are in `.env.docker`. They are read by `docker-compose.yml`, not by the app.

| Name | What it does |
|---|---|
| `OMX_DOMAIN` | The public domain |
| `OMX_TLS` | Empty for Let's Encrypt, `tls internal` for `.local` names |
| `OMX_HTTP_PORT`, `OMX_HTTPS_PORT` | Published ports, if 80 and 443 are taken |
| `OMX_WWW` | Set to `1` to also serve `www` and redirect it |
| `POSTGRES_PASSWORD` | The database password |

## Backups and restore

`docker/backup.sh` writes a compressed PostgreSQL dump and a tar of the uploads folder to `/opt/omnexiar-backups` (or `OMX_BACKUP_DIR`), and keeps them for 14 days (or `OMX_BACKUP_DAYS`). The deploy script runs it before every deploy. Run it every night with cron:

```
echo '15 3 * * * root /opt/omnexiar/docker/backup.sh >> /var/log/omnexiar-backup.log 2>&1' > /etc/cron.d/omnexiar-backup
```

Uploads live in the `omnexiar-uploads` Docker volume, mounted at `/data/uploads`. The database is in the `omnexiar-postgres` volume. Copy the backups off the server as well.

To restore the database, from the folder with `.env.docker`:

```
docker compose --env-file .env.docker exec -T postgres pg_restore -U omnexiar -d omnexiar --clean --if-exists < db-STAMP.dump
```

To restore uploads, extract the matching file into `/data` in the app container:

```
docker compose --env-file .env.docker exec -T app tar -C /data -xzf - < uploads-STAMP.tgz
```

Practise a restore on a test copy before you need one. Keep `.env.docker` safe as well: without `AUTH_SECRET`, saved keys cannot be read.

## Schema rules

When the app starts, `server.prod.mjs` runs `prisma db push`. It does not use migration files. Prisma refuses a change that would lose data, and the app then does not start. So every change to `prisma/schema.prisma` must follow these rules:

- New tables are fine.
- A new column on an existing table must be optional (nullable) or have a default value.
- Never add `@unique` to an existing table. Check uniqueness in code instead, and add an index only if it is not unique.
- Never drop or rename a column or a table. Add the new one, move the data, and stop using the old one.
- After a schema change on a development computer, run `npx prisma db push --skip-generate` and `npx prisma generate`.

Because a failed push stops the start, a rule broken in a pull request shows up as a failed deploy, and the previous version is put back.

## Logs and health

- Logs: `docker compose --env-file .env.docker logs -f app`. Caddy's access log is JSON in `logs caddy`. Log lines carry a tag such as `[socket]`, `[reminders]` or `[auto-invoices]`. Secrets and tokens are not logged.
- Health check: Docker asks the app for `/login` every 15 seconds. Check it with `docker inspect -f '{{.State.Health.Status}}' omnexiar-app-1`.
- The audit log in the app (Settings, Audit log) records sign-ins, changes and exports.

## Rotating secrets

### AUTH_SECRET

Changing `AUTH_SECRET` is a big step. Plan it, and tell people. It does all of this:

- Signs everyone out, because sessions are signed with it.
- Makes every key saved under Integrations & API keys unreadable. Enter each one again. The server falls back to an environment value where there is one.
- Makes the Slack webhook and any automatically created browser push key unreadable, unless `MFA_ENCRYPTION_KEY` is set. Reconnect Slack. For push, enter your own keys in the app.
- Makes stored two-factor secrets unreadable if `MFA_ENCRYPTION_KEY` is not set. People then need an owner to reset their two-factor.
- Makes one-time signing codes that were already emailed stop working. Signers can ask for a new one.
- Ends logo or letterhead uploads that were in progress and not yet saved on a contract.

MCP tokens are not affected. To change it, edit `.env.docker`, restart with `docker compose --env-file .env.docker up -d`, then re-enter keys.

### NEXT_SERVER_ACTIONS_ENCRYPTION_KEY

Changing it changes the IDs of server actions. Tabs that were open before the change fail on their next action until they are reloaded. It has no other effect. Change it only for a reason, and then deploy straight away.

### Other secrets

- A leaked MCP token: revoke it in Settings, API & MCP.
- A leaked integration key: replace it in Settings, Integrations & API keys, and rotate it at the provider too.
- A leaked `BOOTSTRAP_TOKEN` only matters while the database has no accounts.
