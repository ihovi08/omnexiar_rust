# Omnexiar in Rust

A Rust rebuild of Omnexiar that looks the same as the current app and uses the same Postgres database.

- `server/`: axum + sqlx. It answers `/api/*` and serves the web build. It reads and writes the Prisma tables
  as they are, so it can run side by side with the current app on the same database.
- `web/`: Leptos (WebAssembly). It uses the markup and classes of the Next.js components. Its `style.css` is
  built from `web/globals.css`, a copy of the Next app's `src/app/globals.css`, and the brand images and fonts
  are copies in `web/assets/`.

## Projects › Boards › Tasks

A **project** is a top-level board (`Board.parentBoardId` is null). Its **boards** are the boards inside it, shown as
pills on the project page. **Tasks** always live on a board, never on the project itself. The Projects page counts
only projects, and a project's task count includes the tasks of its live boards.

## Run it locally

```sh
# 1. database: any copy of the Omnexiar Postgres schema (e.g. `prisma db push` + `prisma/seed.ts`)
# 2. web build. The CSS step runs `node build-css.mjs`, which needs postcss, tailwindcss and
#    @tailwindcss/postcss (v4) in web/node_modules; this repo doesn't pin them yet.
cd web && trunk build --release
# 3. server (serves web/dist and /api), from the repo root
DATABASE_URL=postgresql://localhost/omnexiar_local \
  SESSION_SECRET=<32+ random characters> PORT=4100 WEB_DIST=web/dist \
  cargo run -p omnexiar-server
```

Open http://localhost:4100. Set `COOKIE_SECURE=1` behind HTTPS.

### The PDF seal

Sealed PDFs are signed with a PKCS#12 certificate. In production set `SEAL_P12_BASE64` (the .p12 file, base64)
and `SEAL_P12_PASSPHRASE`; the current app's certificate works as is. Without them the server makes a
self-signed seal on first use and keeps it in `.data/seal.p12` + `.data/seal.pass` (git-ignored; keep it, or
PDFs sealed before can't be matched to this deployment's seal on /verify). Set `APP_URL` (e.g.
https://omnexiar.com) so the certificate of completion links to the right /verify page.

## What's ported

| Area | Status |
| --- | --- |
| Sign in / out (bcrypt, 5 wrong tries lock the email for 15 min, same copy) | done |
| App header + main nav | done (no notifications, search, Ask, chat badge or resume-timer yet) |
| Projects page (grid, list, sort, new project) | done (Portfolio not yet) |
| Project page: board pills, add board, Kanban columns, add task, drag to move, add column, filter, My tasks | done |
| Board access rules (admin/manager, members, viewers, archived) | done |
| Task history (every change type the Next app logs, plus timer starts and logged time) | done |
| Two-factor sign-in, client portal | refused with a clear message, not skipped |
| Quick-add syntax (@person !priority ^date #label) and board automations (all triggers, conditions, actions) | done |
| Task drawer: title, status, assignee, priority, due date, hide from client, custom fields, estimate, labels, blocker, description, checklist, time log | done |
| Task timer start/stop (week locks, closed pay periods, split at midnight, billable default) | done |
| Comments: threads, replies, resolve, reactions, @mentions, internal vs visible to the client; Activity and Files tabs | done (file upload not yet) |
| Archive / restore, delete to Trash with Undo, restore from Trash (same snapshot format as the Next app) | done (Trash dialog not yet) |
| Notifications for assignments, comments and mentions | in-app inbox rows only (no email, push, live pop-up or bell yet) |
| Column menu (rename, delete with confirm) and the quick-add form with its live preview | done |
| Table view (?view=table): groups per column, Due with Delayed, Logged, Owner, Estimate, custom fields, Labels, row timer, Archived group with Restore | done |
| Timeline view (?view=timeline, ?zoom=weeks): bars by start/due date, status colours, progress, milestones, today marker; drag a bar or its ends, or ←/→ (Shift = due, Alt = start), to reschedule | done |
| Project settings (details, milestones, members, custom fields, archived boards, project Trash, archive/delete, template, CSV) | done |
| Automations page (/boards/{id}/automations): rule list with on/off, editor (when / only if / then), templates, test rule dry run, older board rules | done |
| Archived banner: archived board or project opens read-only with a notice and Restore (owners and managers) | done |
| Times shell (/timesheet, /times redirect): tabs per role, Approvals waiting count, Times module switch | done |
| Times → Track: now-tracking hero with live timer, start/switch/stop, Today card, day strip with week arrows, timeline with gaps and Fill gap, Pick up next, Before you submit, Add time, edit drawer, select mode (move, change date, duplicate, edit, delete) | done (Deep work panel not yet) |
| Times → Calendar: week and day grid of your entries, drag or click empty time to log it, click an entry to edit, now line, "Not logged yet" suggestions from board activity with Log | done (calendar sync is "coming soon" there too) |
| Times → Timesheet: week and pay-period grids with typed cells (1:30, 1.5, 90m; ↵/↑/↓, Esc undo), add row, copy last week's rows, managers open the people they review, status tag, Submit/Resubmit pay period dialog (owners self-approve, logged to the audit chain), Reopen, sent-back and locked notes, before-you-submit checks, pay period summary, entries with billable toggle and delete, add time manually, CSV export (scope=all: everyone for owners, their own team for managers) | done |
| Times → Approvals: who-approves-whom subtitle, pay period nav (defaults to the oldest waiting submission), submissions table with Review / Send back / Approve per person, Approve all with confirm, review panel with 14 day tiles, overtime flag and a required send-back reason, time off waiting card, previous 4 periods, waiting count on the tab refreshes; approvers and the person are notified | done |
| Times → Team (owners and managers): Working now / On break / Offline / Hours today cards with rings, manager note, status filter, sort (owner), table with status, current task link, live session clock, today, period hours with approved leave, manager column (owner), row menu (View timesheet, Open in Team); refreshes every 30 seconds; members get 403 | done |
| Times → Planning: Weeks / Months, booked vs capacity per person for 6 weeks or months (remaining task estimates spread to the due date + bookings; approved leave lowers capacity, fully-off buckets say Leave), next-week / free / over-booked cards, Everyone / My team (owner), next week by project (a project's boards add up under the project), free next week, Book time dialog with boards grouped by project and a "Book X for Wnn" shortcut (managers and owners, for their own people) | done |
| Times → Time off: annual / sick / public holiday / pending cards, team leave calendar by month (annual, sick, unpaid, pending; teammates outside your team show as Away), lowest-capacity note and bank holidays, My requests with Withdraw / Cancel, Requests to approve with overlap or balance-after line and Decline (with a reason) / Approve, Request time off dialog with a live day count; same approval rules as the current app (member → manager or owner, manager → owner, sole owner books straight away), approved paid leave pre-fills 8 h a day in the timesheet (closed pay periods skipped), notifications and audit events. Not ported: the per-person rate limits on these actions | done |
| Times → Reports: Summary / Detailed / Saved; filters for date range, person, client, board (grouped by project, "all boards" rolls a project up), approval, billable and invoice; KPI cards (billable value, labour cost and margin for owners and finance only), per-person heat map by day with week switch, per-project table with budget used, value, cost and margin; detailed log grouped by week, sortable, 50 per page; CSV export (entries, people, boards); save up to 20 views, open, delete, share with a client org (owners, managers, finance; audited). Not ported: the rate limit on saving | done |
| Overview (/dashboard; / and the logo go here; /dashboard/reports redirects to Times → Reports): owner, manager and member layouts. Owner: Needs your attention (setup guide next step, budget forecast overrun, timesheets and time off to approve, things to sign, overdue tasks), collapsible Today (team status, hours today by hour), Tasks (to do / in progress / done / overdue), Last pay period (hours per day with capacity line, period summary), Project health, Workload, My work with timers, Team right now with live clocks, Export (whole team's CSV). Manager: the same for their team, attention in the side column. Member: this pay period by weekday, today, last pay period with timesheet status (subcontractor wording too), my tasks, Up next. Refreshes every 30 seconds. Projects › Boards: Project health has one row per project with its boards added up (the forecast adds them up the same way). Not ported: the phone "Today" layout (phones get the same cards stacked) and the client portal Overview | done |
| People → Members (/team; /team/planning redirects to Times → Planning): owners, managers and Finance (members go to Overview). Table with you first, then owners, managers, Finance and members: role (owners change it in place), 2FA (owners only), open tasks, hours this week (only for people in your scope), contractor and deactivated tags, online dot for a running timer. Member details open in a centred dialog: role, approving manager, job title (owners edit, everyone else reads), pay rate and bank summary (owners and Finance), reset 2FA, deactivate / reactivate with sign-out everywhere. Owners invite teammates (several emails, a pasted list spreads over rows, one role or one per person) and resend / revoke pending invites. Every change is audited like the current app. Email isn't in the Rust build: invitations are refused unless the server runs with DEV_INVITE_LINKS=1 (local demos only), which creates them and shows the links. Not ported: Clients and Contractors tabs (they come with Finance and Contracts; the tabs show the "not in the Rust build yet" page), the Message button (Chat), the bank details form, uploaded avatars, the phone layout | done |
| Notes (/notes, /notes/s/:id, /notes/p/:id, /notes/trash, /notes/updates, /notes/templates): sidebar with Favorites, Spaces and Private trees (open state remembered per browser), Notes home (recently visited, spaces, templates, search box with / commands), ⌘P search, space pages with the page tree and "People with access" (add people, change level, remove, client portal sharing), new space / space settings, Trash (restore, delete forever, 30-day purge), Updates (marks them seen), Templates, Markdown / text import. Pages: the block editor for people who can edit (title and icon, Markdown shortcuts, / menu, @ people and # task pickers, Enter / Backspace / arrow keys, ⌘B / ⌘I / ⌘E, block menu with Turn into / Duplicate / Move / Delete, to-dos, toggles, callouts, code, tables, task / contract / timesheet embeds), autosave 0.8 s after typing with a retry every 5 s, a save when leaving the page or closing the tab, and a conflict bar (Use their version / Keep mine) when someone else saved first; properties (owner, status, project, linked tasks, tags, cover); comments on blocks and quoted text with replies and Resolve; Share popover (invite, levels, general access, client portal, copy link); page history with Restore; Export as Markdown; favorite, duplicate, move, move to Trash with Undo. Viewers and commenters get the reading view. Mentions notify the person. Access follows the current app (space and page levels, restricted spaces, owners see everything, Notes switched off per workspace). The task and board pickers only list boards the person can open. Not ported: live presence, "is typing" and instant updates from other people (no live connection in the Rust build yet), the phone sheets | done |
| Contracts, part 1 (/contracts, /contracts/:id): list with "Waiting for you to send" and "Waiting for your signature", client, owner, signatures, status and last activity columns; folders up to 5 levels (tree with open state remembered per browser, Not in a folder, breadcrumbs, subfolder cards, new / rename / delete folder with contents moving up, move a contract). Contract page: status and type tags, banners (waiting for signatures with copyable signing links and reminders, declined with Message link, voided, time logged outside the scope), the document with terms filled in and the schedule added, contract type key terms, signers with their state, and the audit trail with its hash chain check (same format as the current app, so tampering shows). Actions: send for signature (checks unfilled variables, freezes the document hash and trading name, notifies signers who have a login), send reminder (6-hour cooldown), void with a reason, duplicate / edit and resend as a new draft, delete, and move. Access follows the current app: owners create, send and organise; managers see all contracts; members see only their own and the ones they sign. Email isn't in the Rust build: owners copy signing links from the contract page. The editor, templates and bulk send are part 2 (next row) | done |
| Contracts, part 2 (/contracts/new, /contracts/:id/edit, /contracts/templates, /contracts/bulk): the contract editor (start from a template, client picker with "new client" inline, signers in order or in parallel, rich-text body with a toolbar, contract types with their terms: milestones, fixed price, hourly, retainer, legal only; trading name and branding; save as draft or send). Raise a change request from the "outside the scope" banner. Templates (owners): list, the Simple agreement page preview, edit with variables and locked clause blocks, publish / unpublish (editing a published template bumps its version), default template, duplicate, delete with Undo; clause library (add, edit with versions, archive, insert into a template). Bulk send (owners): one published template to up to 100 people from a CSV upload, pasted rows or typed rows, per-row checks, a preview of each person's contract, review, send, and results with Try again; each contract has its own values, signing link, audit trail and the trading name of the recipient's client; limits of 10 bulk sends an hour and 200 bulk contracts a day. Not yet: uploading logos and page templates, and the workspace branding settings (part 3, with the PDF tools); the phone layouts | done |
| Contracts, part 3a (sealed PDFs, /verify): the PDF engine in Rust (the classic layout with a logo header or a page template, the Simple agreement layout in Outfit, and the certificate of completion with the signers and the audit trail), sealed with a PAdES digital signature when everyone has signed, plus "Finalize & seal PDF" to retry. The contract page re-checks the seal on every view. Downloads: the signed PDF (creator, owners, managers, signers) and the signer's copy from their link; "Preview PDF" on drafts. The public /verify page checks an uploaded PDF's seal and matches it against our records (rate limited, the file isn't stored). PDFs open in pdf-lib and pass the current app's seal check. Not ported: what the current app does after sealing (client portal invites, the client's billing rate and billing email, the project budget, subcontractor setup) and the completion emails; signers with a login get an inbox notification | done |
| Contracts, part 3b and 3c: the signing page with email codes; logo and page template uploads and the workspace branding settings | not yet |
| Every other area (Chat, Finance, Settings) | not yet: shows "Not in the Rust build yet" |
