# Architecture

This page is for developers and for the person who runs Omnexiar. It describes the stack, how a request travels, the data model, how server actions and background jobs work, realtime, and the security measures.

For day-to-day operation see [Deployment and operations](deployment-and-operations.md).

## Stack

| Part | What is used |
|---|---|
| Web app | Next.js 15 (App Router), React 19, TypeScript |
| Styling | Tailwind CSS v4, with design tokens in `src/app/globals.css` |
| Data | Prisma with PostgreSQL in production and SQLite for local work. The schema is written to work with both |
| Realtime | Socket.IO, with an optional Redis adapter |
| Server | A custom server, `server.ts`, run with `tsx`, that hosts Next.js and Socket.IO in one process |
| Email, push | Nodemailer (SMTP), Web Push, Apple Push (APNs) |
| AI | The Anthropic SDK for Ask Omnexiar, and the Model Context Protocol SDK for the MCP server |

## Request flow

In production the path is: browser, then Caddy, then `server.prod.mjs`, then `server.ts`, then Next.js.

1. **Caddy** terminates HTTPS, redirects `www.` to the bare domain, compresses responses and sets the visitor's real IP. It is the only public port.
2. **`server.prod.mjs`** is the production entry. It checks that `AUTH_SECRET`, `APP_URL` and `DATABASE_URL` are set, binds the port at once, runs `prisma db push` (and stops if the push would lose data), then loads `server.ts` and hands over any requests that arrived meanwhile.
3. **`server.ts`** sets the `x-real-ip` header. It trusts `X-Forwarded-For` only when `TRUST_PROXY=1`. It starts Socket.IO and the background jobs, and passes every request to Next.js.
4. **Middleware** (`src/middleware.ts`) runs for each page and API request. Public paths are a fixed list: the sign-in, register and password pages, `/verify`, the signing pages, the SSO start and callback, and a few API groups that check their own credentials (`/api/mcp`, `/api/v1/`, `/api/wise/webhook` and the internal job routes). Anyone else without a valid session is redirected to sign-in (pages) or gets 401 (APIs). Client accounts may only reach their own pages, and everything else redirects them to Boards. The middleware also creates a fresh nonce for every request and sets the Content Security Policy.
5. **Pages and actions** run in Next.js. Pages check the user again, because the middleware only reads the signed session cookie.

Pages never trust the role in the cookie. Authority (role, active, session version) is always read from the database.

## Data model

The schema is in `prisma/schema.prisma`: 78 models, in the groups below. Enum-like values are stored as strings, so the same schema works on SQLite and PostgreSQL.

### People and notifications

| Model | What it holds |
|---|---|
| User | An account: staff or client, with role, password hash, two-factor state and session version |
| Invite | A single-use invitation, stored as a SHA-256 hash, with role and optional client organisation |
| RecoveryCode | Hashed two-factor recovery codes |
| PasswordResetToken | A hashed, expiring password reset link |
| Notification | One in-app notification |
| NotificationPref | A person's per-event choices for in-app and email |
| NotificationSettings | A person's channels, daily summary, quiet hours and weekend mute |
| DevicePushToken | An iPhone push token |
| PushSubscription | A browser push subscription |
| CalendarFeedToken | A hashed, revocable calendar feed link |

### Boards and tasks

| Model | What it holds |
|---|---|
| Board | A project (top-level board) or a board inside one (`parentBoardId` set), with colour, owner and archive date |
| Column | A column on a board |
| Task | A task with assignee, priority, dates, estimate, labels and blocker |
| ChecklistItem | A checklist line on a task |
| Comment | A task comment, with replies and an internal flag |
| CommentReaction | An emoji reaction on a comment |
| CommentAttachment | A file attached to a comment |
| BoardMember | A person's Viewer or Editor access to a board |
| BoardField | A custom field defined on a board |
| TaskFieldValue | The value of a custom field on a task |
| TaskActivity | The append-only history of a task |
| BoardAutomation | An automation rule on a board |
| Milestone | A project payment milestone, which can be billed once |
| TrashedTask | A deleted task kept for 30 days, with its snapshot |
| SavedReport | A saved report setup, optionally shared with a client |

### Time and pay

| Model | What it holds |
|---|---|
| TimeEntry | A tracked interval, from a timer, by hand or from approved leave |
| Timesheet | The status of one person's week: draft, submitted, approved or sent back |
| HourlyRate | A person's pay rate, with the date it takes effect |
| PayPeriod | A two-week period and whether payroll closed it |
| PayPeriodLine | A person's frozen hours and pay for a closed period |
| TimeOff | A leave request and its approval |
| ResourceBooking | Hours booked for a person in a week, used by Planning |

### Contracts and signing

| Model | What it holds |
|---|---|
| Contract | A contract: text, status, document hash, type and fees |
| ContractFolder | A folder for organising contracts |
| Signer | A person who must sign, with their one-time code state |
| AuditEvent | One hash-chained event in a contract's audit trail |
| ContractTemplate | A reusable contract with variables and branding |
| ContractClause | A clause in the library |
| TemplateClause | Links a clause to a template, in order |

### Chat

| Model | What it holds |
|---|---|
| Channel | A public or private channel, or a direct message, optionally shared with a client |
| ChannelMember | Who is in a channel and what they have read |
| Message | A message, with replies and shared cards |
| Attachment | An uploaded file or voice note |
| Reaction | An emoji reaction on a message |

### Notes

| Model | What it holds |
|---|---|
| NoteSpace | A space of pages, private or shared |
| NoteSpaceMember | A person's level on a space |
| NotePage | A page with its blocks and plain text for search |
| NotePageMember | A person's level on one page |
| NotePageVersion | A saved version of a page |
| NotePageTask | A task linked to a page |
| NoteComment | A comment on a page |
| NoteFavorite | A page marked as a favourite |
| NoteVisit | A recently opened page |
| NoteUserState | When a person last saw updates |
| NoteSpaceFavorite | A space marked as a favourite |

### Clients and finance

| Model | What it holds |
|---|---|
| ClientOrg | The portal side of a client: its people, boards, chats and access window |
| ClientUpdate | A status update posted to a client |
| Client | The billing side of a client: name, currency, VAT, terms and trading name |
| ClientRate | An older per-person rate card, no longer used for billing |
| ClientBillingRate | A client's billing rate (hourly, fixed, milestones or retainer) with the date it applies from |
| ClientContact | A person recorded for a client |
| BoardFinance | A project's billing type, value, client and linked contract |
| ProjectBudget | A project's budget |
| Invoice | An invoice, with status, totals and an automatic key |
| InvoiceLine | A line on an invoice |
| InvoicePayment | A full or part payment |
| WisePayment | A payment seen in Wise, matched or waiting to be checked |
| WiseWebhookDelivery | A stored Wise webhook, kept until processed |
| InvoiceReminder | A reminder that was sent |
| CreditNote | A credit note against an invoice |
| InvoicedEntry | Marks a time entry as already invoiced |
| TradingName | A brand with sender, logo, colours and DNS check results |
| Contractor | A contractor (individual or company) linked to a member account: legal details, contract, signed rate, masked Wise bank details |
| ContractorProject | The projects a contractor works on |
| ContractorItem | A fixed-price or milestone payment from a signed contract, invoiced once |
| ContractorInvoice | An invoice a contractor sends (a bill): draft, submitted, approved, sent back or paid |
| ContractorInvoiceLine | A line on a contractor invoice: approved hours for a project, or one schedule payment |
| ContractorInvoicedEntry | Marks a time entry as already on a contractor invoice |
| ContractorPayment | A payment recorded by hand or sent with Wise (its id is the Wise customer transaction id) |

### Settings, security and AI

| Model | What it holds |
|---|---|
| Company | The company name, timezone, currency and chat switch (one row) |
| WorkspaceSetting | A named JSON setting: modules, approval rules, time rules, integrations and job state |
| IntegrationSecret | An encrypted integration key |
| SecurityEvent | The hash-chained audit log |
| McpToken | An MCP token, stored as a hash with its scopes and expiry |
| AssistantProposal | A change proposed by Ask Omnexiar, waiting for Confirm |

## Server actions

Most changes go through Next.js server actions in `src/lib/actions/`. The pattern is the same everywhere:

1. The file starts with `"use server"`.
2. The action calls `requireUser()` or `requireAdmin()`, which read the user from the database. Role helpers such as `isManager`, `canSeePay` and `canRunContracts` live in `src/lib/auth.ts`.
3. Input is checked with zod.
4. Writes are rate limited with `hit` or `limit` from `src/lib/rate-limit.ts`. This limiter is in memory, so limits apply per server process.
5. Important changes are written to the audit log with `audit()`.
6. The action returns `{ error?: string; ok?: string }`, or throws so that `attempt()` turns it into a message the screen can show. A redirect from an action is a thrown object with a `digest`, and is passed on.
7. It calls `revalidatePath` and, for live screens, emits a Socket.IO event.

The assistant and the MCP server do not have their own copies of this logic. Their write tools call these same actions. See [AI assistant](ai-assistant.md) and [MCP server](mcp-server.md).

## Background jobs

`server.ts` starts four jobs in the same process. Each can be switched off with an environment variable set to `off`.

| Job | What it does | When | Switch |
|---|---|---|---|
| Invoice reminders | Emails clients 3 days before and 3 days after an invoice is due | Hourly, first run after 1 minute | `INVOICE_REMINDERS=off` |
| Automatic invoices | Creates draft invoices from billing rates | Hourly, first run after 90 seconds | `INVOICE_AUTO=off` |
| Wise matching | Retries stored webhooks and reads recent statements | Every 15 minutes | `WISE_MATCHING=off` |
| Time reminders | Reminds people below their goal, and tells managers of missing timesheets | Every 15 minutes, first run after 90 seconds | `TIME_REMINDERS=off` |

The automatic invoice job calls a route in the same app, `/api/internal/auto-invoices`, with a token that is an HMAC of the job name made with `AUTH_SECRET`. Only the server process can make it, and without it the route answers 404. With several app instances each runs the jobs, and the database prevents duplicates: invoices carry an automatic key that the job checks before it creates one, and reminder state is stored.

## Realtime

Socket.IO runs on the same HTTP server, at `/socket.io`. Each connection is checked when it opens:

- The origin must be the app's own address.
- It needs a valid session cookie (or, for the native Mac app, a bearer token). The user is loaded from the database. Inactive accounts, revoked sessions and staff who still need to set up two-factor are refused.
- Role and organisation always come from the database row, never from the client.

A connection joins the room `user:<id>`, and staff also join `staff`. It joins `channel:<id>`, `board:<id>` and `note:<id>` rooms by asking, and each request is checked against the same access rules as the pages. Message size is limited to 64 KB, and the main events have per-connection rate limits. With `REDIS_URL` set, rooms and events are shared between several app instances through the Redis adapter. Without it everything stays in one process.

## Security

- **Sessions.** A session is a signed token (HS256, issuer and audience pinned) in an httpOnly, SameSite=Lax cookie, with the `__Host-` prefix and Secure flag in production. It lasts 7 days. Each user has a `sessionVersion`: signing out everywhere, a password change or a deactivation raises it, and every older session stops working at once, including its realtime connection.
- **Two-factor authentication.** TOTP codes work with any authenticator app. Secrets are encrypted with AES-256-GCM, using `MFA_ENCRYPTION_KEY` if set and otherwise a key derived from `AUTH_SECRET`. Each code works once, and recovery codes are stored hashed. Required roles are set by `REQUIRE_2FA_ROLES`.
- **Rate limiting.** Sign-in is limited for each IP and each account, with a lock after repeated failures and a minimum response time so it does not reveal which emails exist. Other actions have their own limits.
- **Audit log.** The `SecurityEvent` table is append-only. Each row stores a hash of the row before it, so editing or deleting a row breaks the chain, and the app can check the chain. Contracts have their own chained trail in `AuditEvent`.
- **Encryption at rest.** Integration keys use AES-256-GCM with a key derived from `AUTH_SECRET`. The Slack webhook and the automatic push private key use a key derived from `MFA_ENCRYPTION_KEY` or `AUTH_SECRET`. Changing `AUTH_SECRET` makes all of these unreadable until they are entered again.
- **MCP tokens.** Only the SHA-256 hash is stored. Tokens are owner-only, expire, and can be revoked, and the endpoint ignores cookies. See [MCP server](mcp-server.md).
- **Uploads.** Chat files are checked by their first bytes against an allow-list, not by their name. They are stored outside the web root under random names, and downloads are served with a strict sandbox policy.
- **Content Security Policy.** Each request gets a nonce, and only scripts that carry it can run. Framing is blocked. Other headers include HSTS, `nosniff` and a strict referrer policy. Authenticated pages are not cached.
- **Contract signing.** The contract text is hashed when sent. Outside signers prove their email with a one-time code, and every step is in the chained audit trail. The sealed PDF carries a digital signature.

The full security review is in `SECURITY.md` in the repository.

## Test-only switches

Two environment variables exist only for automated checks:

- `OMX_ASSISTANT_TEST=1` lets a question of the form `tool:<name> {json}` run one assistant tool without the AI model, and makes the assistant appear available without a key.
- `OMX_JOB_TEST=1` lets the automatic invoice job accept a `now` date, so a day can be simulated.

Both must stay unset in production.
