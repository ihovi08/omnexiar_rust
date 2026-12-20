# Settings

This page is for everyone who uses Settings. It lists each page in the order of the Settings menu and says who can open it.

Everyone on staff can open **Account & security** and **Notifications**. Everything under **Workspace** is for owners only. Other roles see a note that these are managed by their workspace owner. Owners can search the list with the search box at the top of Settings. On a phone, Settings opens as a list of the same pages.

## At the top

### Setup guide (owners)

A checklist that shows how many steps are done, for example "7 of 8". Steps: company and timezone, invite your team, single sign-on, roles and permissions, hourly rates and pay periods, approval rules, invoicing and VAT, notifications, add your first client and bring your data. **Bring your data** imports a Trello JSON export or an Asana CSV into a new board. Nothing existing changes. Files can be up to 4 MB and 2,000 tasks.

## You

### Account & security (everyone on staff)

- **Profile**: photo (JPG or PNG, at least 256 by 256 pixels, up to 5 MB), full name and designation.
- **Company** (owners only): the company name and timezone. The company timezone is the first clock in the header.
- **Header clocks**: up to 3 extra clocks after the company clock. Only you see them.
- **Password**: change it. A password needs at least 10 characters with letters plus a number or symbol.
- **Two-factor authentication**: set up with an authenticator app, save 10 recovery codes, or turn it off. Owners, managers and finance must use it by default. See [Roles and permissions](../roles-and-permissions.md).
- **Sessions**: **Sign out everywhere** signs you out on every device.
- **Calendar feed**: a private link that puts your due tasks and approved time off in Google Calendar, Outlook or Apple Calendar. It is read-only and appears when an owner switches the feed on.

### Notifications (everyone on staff)

Choose how much reaches you: **Everything**, **Important only** (recommended) or **Mentions & approvals**, or customise each event for in-app and email. You also set where to reach you (bell, email, browser, desktop app), a daily summary email, quiet hours and **Mute weekends**. Phones follow the in-app column.

## Workspace (owners only)

### Modules & integrations

Switch modules on and off, turn on the calendar feed, connect Slack, set up Wise and single sign-on, and add the AI key. See [Modules](../admin/modules.md).

### Integrations & API keys

Encrypted keys for the AI assistant, email, Wise, push and sign-in. See [Integrations and API keys](../admin/integrations-and-api-keys.md).

### API & MCP

Switch the MCP server on and make revocable tokens for Claude Desktop and Claude Code. See [MCP server](../mcp-server.md).

### Roles & permissions

A table of what each role can see and do, with the number of people in each role, and the single sign-on status. Roles are changed in People. See [Roles and permissions](../roles-and-permissions.md).

### Approval rules

Who approves timesheets (line manager, or owners only), people without a manager (always approved by owners), overtime rules and their pay multiples (owners set them), and who signs off time off. See [Times](times.md).

### Time tracking

Rules for entries, rounding, the idle check, deep work, goals, reminders and locking. See [Times](times.md).

### Invoicing & VAT

VAT and tax rates, invoice custom fields, number format, default payment terms, company VAT number, late fee, and the logo, colours and legal footer. See [Finance and invoicing](finance-and-invoicing.md).

### Trading names

The brands your clients see on emails, invoices and contract PDFs. Each name has a sender address and a sending domain with SPF, DKIM and DMARC checks. A client picks its trading name in People, Clients. Emails to your own team always use Omnexiar. See [Email](../admin/email.md).

### Wise payments

Account details printed on invoices, live balances, recent payments and payment matching. See [Wise payments](../admin/wise.md).

### Audit log

A record of every sign-in, change and export. Filter by **Security**, **Money**, **Contracts**, **People**, **Approvals**, **Settings** or **AI & API**, and by date (last 7 days, 30 days or custom). Each row shows when, who, what, the category and the IP address and device. **Export CSV** downloads the rows. Entries are chained with hashes, so a changed or removed row can be detected. See [Architecture](../architecture.md).
