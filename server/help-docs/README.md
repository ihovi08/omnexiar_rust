# Omnexiar documentation

This is the documentation for Omnexiar. It is for people who use it, the owner who administers it, and whoever runs it.

## What Omnexiar is

Omnexiar is one workspace for a services business. It brings together the work and the money.

- **Boards and tasks** hold the work, grouped into projects, with automations and a client view.
- **Times** tracks hours against tasks, runs two-week timesheets, approvals, time off and planning.
- **Contracts** are written from templates and signed online, then sealed in a PDF that anyone can verify.
- **Finance** turns approved hours and agreed prices into invoices, tracks payments and matches Wise payments.
- **Notes** and **Chat** keep the talking next to the work, with client channels and shared pages.
- **The client portal** shows clients their own boards, contracts, invoices and chat, and nothing else.
- **Ask Omnexiar** and the **MCP server** let an AI assistant read your workspace and propose changes, within strict limits.

It is built with Next.js and runs in Docker on one server. Five roles decide who can do what: Owner, Manager, Finance, Member and Client.

## Using Omnexiar

- [Overview](user/dashboard.md): what each card shows and who sees what.
- [Boards and tasks](user/boards.md): boards, tasks, access, automations, Trash and archive.
- [Times](user/times.md): timers, timesheets, pay periods, approval, time off and planning.
- [Chat](user/chat.md): channels, direct messages, files and client chats.
- [Notes](user/notes.md): spaces, pages, sharing and history.
- [Contracts](user/contracts.md): templates, signing, the sealed PDF, verify and bulk send.
- [Clients and onboarding](user/clients-and-onboarding.md): client records, people and portal invitations.
- [Finance and invoicing](user/finance-and-invoicing.md): billing rates, invoices, automatic invoices and payments.
- [Contractors](user/subcontractors.md): onboarding freelancers and companies with a contract, their invoices, approval and payment.
- [Expenses and getting paid](user/expenses.md): your bank details for pay, your own pay, and claiming expenses back.
- [Client portal](user/client-portal.md): what a client sees and does.
- [Settings](user/settings.md): every Settings page and who can open it.
- [Roles and permissions](roles-and-permissions.md): what each role can do, and the rules behind it.

## Administering

These pages are for owners.

- [Integrations and API keys](admin/integrations-and-api-keys.md): saved keys, how they are stored and tested.
- [Modules](admin/modules.md): switch modules on and off, Slack alerts and calendar feeds.
- [Single sign-on](admin/single-sign-on.md): connect an identity provider.
- [Email](admin/email.md): the mail server, trading names and DNS checks.
- [Wise payments](admin/wise.md): connect Wise, match payments to invoices, and pay contractors and staff.
- [Push notifications](admin/push-notifications.md): browser and iPhone alerts.

## AI and integrations

- [Ask Omnexiar](ai-assistant.md): what the assistant answers and proposes, and what it never does.
- [MCP server](mcp-server.md): connect Claude with limited, revocable tokens. Includes every tool.

## Running it

These pages are for the person who runs the server.

- [Architecture](architecture.md): the stack, the data model, jobs, realtime and security.
- [Deployment and operations](deployment-and-operations.md): deploying, set-up, settings, backups and rotating secrets.

## Other files

`figma-source-of-truth.md` records which Figma frames the screens were built from. It is for designers and developers.

Documents are plain Markdown in the `docs` folder of the repository. The app shows them under Help & docs. Pages for administering and running Omnexiar are shown to owners only.
