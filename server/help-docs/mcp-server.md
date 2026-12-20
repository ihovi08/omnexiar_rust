# MCP server

This page is for owners who connect Claude Desktop, Claude Code or another MCP client to Omnexiar, and for developers who write against it. It explains the rules that keep the server limited, how to create a token, every scope and every tool.

## What it is and why it is limited

The MCP server lets an outside tool such as Claude work with this workspace through the Model Context Protocol. It is deliberately narrow. It starts switched off, it is for owners only, and what a token can do is decided when you make it, not by the tool that holds it.

The rules:

- **Off by default.** Nothing can connect until an owner switches it on in Settings, API & MCP. While it is off, the endpoint answers 404.
- **Owners only.** Only an owner can switch it on, make a token or revoke one. A token belongs to the owner who made it. It stops working when that person is deactivated or is no longer an owner.
- **Tokens are hashed, shown once, expiring and revocable.** Omnexiar stores only a SHA-256 hash of a token. The token is shown once, when you create it. It expires after 30 days, 90 days or 1 year, and you can revoke it at any time.
- **Read-only by default.** A new token can read work data only. The scope "Read work data" is always included.
- **Write access is opt-in, per area.** Four write scopes exist: automations, templates, onboarding and settings. You tick the ones this token may use.
- **It acts with the owner's permissions.** Every tool runs as the token's owner through the same actions and permission checks as the screens and the in-app assistant. A token cannot do more than its owner, and no more than its scopes.
- **60 tool calls a minute for each token.** There are also limits for each address. See Errors below.
- **Every call is in the audit log.** Who, which token, which tool and whether it worked. See Auditing below.

## What no token can do

Whatever scopes a token has, it can never:

- Delete anything.
- Read or change API keys and other secrets.
- See pay rates, salaries or payroll.
- Change roles, people or permissions.
- Create, change, send or pay invoices.

There are no tools for these things, so they are not only forbidden, they do not exist. The list is the same one shown in Settings, API & MCP.

## Switch it on and create a token

1. Open Settings, **API & MCP**. Only owners see it.
2. Switch on **MCP server**. A box asks you to confirm. Choose **Switch on**.
3. Choose **New token**. The button is disabled until the server is on.
4. Enter a **Name** of 3 to 60 characters, for example "Claude Code on my laptop".
5. Choose **Expires**: 30 days, 90 days (the default) or 1 year.
6. Under **Access**, **Read work data** is always ticked. Tick **Read contracts** and **Read finance** if needed. Under **Allow changes (optional)** tick the write scopes you want. A warning says that this token will be able to change your workspace without asking you first. The tool you connect is responsible for asking.
7. Enter **your password** and choose **Create token**. A wrong password is refused, and five wrong ones in 15 minutes lock the check.
8. The next box, **Copy your token now**, shows the token once, with ready-made connection commands. Copy it before choosing **I've copied it**. It cannot be shown again.

A token looks like `omx_mcp_` followed by 43 letters, numbers, dashes and underscores. Each owner can have 10 active tokens. You can make 10 tokens an hour.

## Scopes

| Scope | What it allows | Tools it unlocks |
|---|---|---|
| `read` | Read work data: boards, tasks, hours, timesheets, time off, people's names, automations and workspace settings. Always included | `list_my_tasks`, `search_tasks`, `get_hours`, `get_timesheets`, `list_time_off`, `list_boards`, `list_people`, `list_channels`, `list_automations`, `get_workspace_settings` |
| `read:contracts` | Read contract titles, status and signing progress, and contract templates | `list_contracts`, `list_contract_templates` |
| `read:finance` | Read invoices (number, client, status, total) and the client list. Never pay rates | `list_invoices`, `list_clients` |
| `write:automations` | Create board automations and switch them on or off | `create_automation`, `set_automation_enabled` |
| `write:templates` | Create board templates, draft contract templates and notes | `create_board_template`, `create_contract_template`, `create_note_template`, and `list_contract_templates` |
| `write:onboarding` | Create clients, add their people, draft or send contracts from templates, send portal invitations. This sends email | `onboard_client`, `create_contract_from_template`, `invite_client_people`, and `list_contract_templates` and `list_clients` |
| `write:settings` | Switch modules, change approval and time-tracking rules, the company name and timezone, and the owner's own notification settings | `update_workspace_setting`, `update_my_notification_settings` |

A tool also needs its module to be switched on, and the owner to be allowed to use it. For example, `list_invoices` needs the Invoicing module.

## Connect

Replace `YOUR-DOMAIN` with your Omnexiar address. The server address is shown in Settings, API & MCP, and is `https://YOUR-DOMAIN/api/mcp`. These snippets match the ones in the app.

### Claude Code, in the terminal

```
claude mcp add --transport http omnexiar https://YOUR-DOMAIN/api/mcp --header "Authorization: Bearer <your token>"
```

### Claude Code, with a project file

Put this in `.mcp.json`. The token stays in an environment variable called `OMNEXIAR_MCP_TOKEN`, so it is not in the repository.

```
{
  "mcpServers": {
    "omnexiar": {
      "type": "http",
      "url": "https://YOUR-DOMAIN/api/mcp",
      "headers": {
        "Authorization": "Bearer ${OMNEXIAR_MCP_TOKEN}"
      }
    }
  }
}
```

### Claude Desktop

Put this in `claude_desktop_config.json`. It uses the `mcp-remote` bridge. Replace `<your token>` with your token.

```
{
  "mcpServers": {
    "omnexiar": {
      "command": "npx",
      "args": [
        "-y",
        "mcp-remote",
        "https://YOUR-DOMAIN/api/mcp",
        "--header",
        "Authorization:${OMNEXIAR_AUTH}"
      ],
      "env": {
        "OMNEXIAR_AUTH": "Bearer <your token>"
      }
    }
  }
}
```

### Checking the connection with curl

The server speaks JSON over HTTP, one request at a time. It needs both an `application/json` content type and an `Accept` header that lists both `application/json` and `text/event-stream`. Without the Accept header it answers 406.

```
curl -s -X POST https://YOUR-DOMAIN/api/mcp \
  -H "Authorization: Bearer <your token>" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json, text/event-stream" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
```

The answer lists only the tools this token may use. To call a tool, send `tools/call` with the tool's name and its inputs:

```
curl -s -X POST https://YOUR-DOMAIN/api/mcp \
  -H "Authorization: Bearer <your token>" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json, text/event-stream" \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_people","arguments":{}}}'
```

The endpoint is stateless: it keeps no sessions, answers with plain JSON and does not stream. Results are JSON text, cut at 60,000 characters. A write tool changes the workspace at once. It does not make a proposal to confirm, so the client must ask the person first. Each tool's description tells the client this, and marks read tools as read-only.

## Tool reference: read tools

There are 24 tools: 14 read tools and 10 write tools. They are the same tools the in-app assistant uses, and this list was checked against a real `tools/list` answer from a token with every scope. The **Who** line says who may use a tool in the assistant. A token always belongs to an owner, so over MCP the role is always met, but the module must be on and the scope must be ticked.

Read tools never change anything. Each needs the scope shown.

### `list_my_tasks`

Tasks assigned to the person asking. filter: open (not in a board's last column), overdue, due_this_week, or done_recently (moved to done in the last 14 days).

**Who:** All staff. **Module:** Boards. **Scope:** read.

| Input | Type | Required | Notes |
|---|---|---|---|
| `filter` | one of open, overdue, due_this_week, done_recently | Yes | open means not in the board's last column. done_recently means moved to done in the last 14 days |

### `search_tasks`

Search task titles on the boards this person can open. Returns status, assignee and due date.

**Who:** All staff. **Module:** Boards. **Scope:** read.

| Input | Type | Required | Notes |
|---|---|---|---|
| `query` | text | Yes | 2 to 80 characters of the title |

### `get_hours`

Hours tracked between two dates (inclusive), total and billable, split by board. Without person: the asker's own hours. Managers can ask about their reports, owners about anyone; others only themselves.

**Who:** All staff. **Module:** Time. **Scope:** read.

| Input | Type | Required | Notes |
|---|---|---|---|
| `from` | text | Yes | First day, YYYY-MM-DD |
| `to` | text | Yes | Last day, YYYY-MM-DD, inclusive. At most a year |
| `person` | text | No | A name, or team. Owners can ask about anyone, managers about their reports, others only themselves |

### `get_timesheets`

The asker's own 2-week pay periods (current and previous: status and hours), and — for people who approve timesheets — the timesheets waiting for them.

**Who:** All staff. **Module:** Time. **Scope:** read.

This tool takes no inputs.

### `list_time_off`

Upcoming and recent time off (last 30 days onwards) for the asker and, for managers/owners, the people they look after. Includes pending requests.

**Who:** All staff. **Module:** Time. **Scope:** read.

This tool takes no inputs.

### `list_contracts`

Contracts the asker can see (managers and owners: all; others: ones they created or must sign), with signing progress. Optional status and title search.

**Who:** All staff. **Module:** Contracts. **Scope:** read:contracts.

| Input | Type | Required | Notes |
|---|---|---|---|
| `status` | one of draft, sent, completed, declined, voided, waiting_for_me, all | No |  |
| `query` | text | No | Part of a title |

### `list_invoices`

Client invoices with status (draft, sent, overdue, paid), totals and due dates. Optional client name filter.

**Who:** Owners and finance. **Module:** Invoicing. **Scope:** read:finance.

| Input | Type | Required | Notes |
|---|---|---|---|
| `status` | one of draft, sent, overdue, paid, unpaid, all | No |  |
| `client` | text | No | Part of a client name |

### `list_boards`

Boards this person can open, with their ids and column ids (needed to create automations). can_manage is true when they may add automations. Optional name filter.

**Who:** All staff. **Module:** Boards. **Scope:** read.

| Input | Type | Required | Notes |
|---|---|---|---|
| `query` | text up to 80 characters | No | Part of a board name |

### `list_people`

Active team members with their ids, names and job titles (for assigning or notifying someone in an automation).

**Who:** All staff. **Module:** None. **Scope:** read.

This tool takes no inputs.

### `list_channels`

Chat channels this person can post in, with their ids (for an automation that posts a message).

**Who:** All staff. **Module:** Chat. **Scope:** read.

This tool takes no inputs.

### `list_automations`

The automations on one board: id, name, whether it is on, what triggers it, what it does and how often it ran.

**Who:** All staff. **Module:** Boards. **Scope:** read.

| Input | Type | Required | Notes |
|---|---|---|---|
| `board_id` | text | Yes | From list_boards |

### `get_workspace_settings`

Workspace settings for owners: which modules are on, timesheet approval rules, time tracking rules, company name and time zone. Pay multiples are not included.

**Who:** Owners. **Module:** None. **Scope:** read.

This tool takes no inputs.

### `list_contract_templates`

Published contract templates with their ids, type and the variables someone must fill in (automatic ones such as the signer's name are left out).

**Who:** Owners. **Module:** Contracts. **Scope:** read:contracts, write:onboarding or write:templates.

This tool takes no inputs.

### `list_clients`

Clients with their ids, currency, payment terms and the people recorded for each (name and email). No rates or invoice totals. Optional name filter.

**Who:** Owners, managers and finance. **Module:** None. **Scope:** read:finance or write:onboarding.

| Input | Type | Required | Notes |
|---|---|---|---|
| `query` | text up to 80 characters | No | Part of a client name |

## Tool reference: write tools

These tools change the workspace as soon as they are called. Each is unlocked by one write scope. They are grouped by area: automations, templates, onboarding and settings. A client such as Claude should ask the person before calling one.

### `create_automation`

Propose a new automation rule for a board (when something happens to a task, do something). Get column ids from list_boards for this board, people from list_people and channels from list_channels first.

**Who:** All staff (the app still requires the board owner or a manager). **Module:** Boards. **Scope:** write:automations.

**Performs:** saveAutomation: the same action as Project settings, Manage automations, New automation.

| Input | Type | Required | Notes |
|---|---|---|---|
| `board_id` | text | Yes | From list_boards. Column ids, people and channel ids come from list_boards, list_people and list_channels |
| `rule` | object | Yes |  |
| `rule.name` | text up to 80 characters | Yes |  |
| `rule.trigger` | see notes | Yes | One of TASK_MOVED (columnId, or null for any column), TASK_CREATED, TASK_ASSIGNED, PRIORITY_CHANGED (priority, or null for any), CHECKLIST_COMPLETED, BLOCKER_ADDED |
| `rule.conditions` | see notes | Yes | Up to 3. Each is PRIORITY_IS (priority), LABEL_HAS (label), ASSIGNEE_IS (userId, or null for unassigned) or IN_COLUMN (columnId) |
| `rule.actions` | see notes | Yes | 1 to 5. Each is ASSIGN (userId), SET_PRIORITY (priority), MOVE_TO (columnId), NOTIFY (to: ASSIGNEE, CREATOR, OWNER or USER, plus userId for USER), ADD_LABEL (label), SET_DUE_IN (days, 0 to 365), CLEAR_BLOCKER or POST_IN (channelId) |

### `set_automation_enabled`

Propose switching an existing board automation on or off (get the automation id from list_automations).

**Who:** All staff (the app still requires the board owner or a manager). **Module:** Boards. **Scope:** write:automations.

**Performs:** setAutomationEnabled: the On and Off switch on an automation.

| Input | Type | Required | Notes |
|---|---|---|---|
| `automation_id` | text | Yes | From list_automations |
| `enabled` | boolean | Yes |  |

### `create_board_template`

Propose a reusable board template: an ordinary board (named with the suffix “ — template”) with the given columns, ready to duplicate for new projects. 2 to 8 columns.

**Who:** All staff. **Module:** Boards. **Scope:** write:templates.

**Performs:** createBoardWithColumns: a new board named with the suffix " — template" and the given columns.

| Input | Type | Required | Notes |
|---|---|---|---|
| `name` | text up to 70 characters | Yes |  |
| `description` | text up to 300 characters | No |  |
| `color` | one of #6AA8F8, #19EDF2, #B8A6FF, #3FD0F0, #52E08A, #FFB547, #FF7A8A | No |  |
| `columns` | list of objects | Yes | 2 to 8 columns |
| `columns[].name` | text | Yes |  |

### `create_contract_template`

Propose a contract template as a draft (an owner reviews and publishes it later). body is Markdown: a line starting with "## " starts a section and {{variable}} placeholders are filled in when a contract is made. kind is optional: MILESTONES, FIXED, HOURLY, RETAINER or LEGAL.

**Who:** Owners. **Module:** Contracts. **Scope:** write:templates.

**Performs:** saveTemplate: a new contract template, saved as a draft.

| Input | Type | Required | Notes |
|---|---|---|---|
| `name` | text up to 120 characters | Yes |  |
| `body` | text up to 100000 characters | Yes | Markdown. A line starting with ## starts a section. {{variable}} placeholders are filled in when a contract is made |
| `kind` | one of MILESTONES, FIXED, HOURLY, RETAINER, LEGAL | No |  |

### `create_note_template`

Propose a new Notes page from Markdown (for example a runbook or meeting template). Without space_id it goes to the person's private pages.

**Who:** All staff. **Module:** Notes. **Scope:** write:templates.

**Performs:** importMarkdown: the same action as Notes, Import.

| Input | Type | Required | Notes |
|---|---|---|---|
| `title` | text up to 180 characters | Yes |  |
| `markdown` | text up to 60000 characters | Yes |  |
| `space_id` | text | No | Without it the page goes in the token owner's private pages |

### `onboard_client`

Propose setting up a new client in one go: the client record, the people at the client, optionally a contract from a published template (saved as a draft, or sent when nothing is missing) and optionally portal invitations. Use list_contract_templates for template ids and variables. Contracts can only be created by owners. Steps run in order and a later failure is reported without undoing earlier steps.

**Who:** Owners and finance (the contract step needs an owner). **Module:** None. **Scope:** write:onboarding.

**Performs:** saveClient, then addClientContacts, then saveContract and sendContract, then inviteClientPeopleAction, in that order.

| Input | Type | Required | Notes |
|---|---|---|---|
| `client` | object | Yes |  |
| `client.name` | text up to 80 characters | Yes |  |
| `client.billing_email` | email | No |  |
| `client.billing_contact` | text up to 80 characters | No |  |
| `client.currency` | text | No |  |
| `client.payment_terms_days` | whole number 0 to 120 | No |  |
| `client.country` | text | No |  |
| `people` | list of objects | No | Up to 20. Everyone who signs must be listed here |
| `people[].name` | text up to 80 characters | Yes |  |
| `people[].email` | email | Yes |  |
| `people[].role` | text up to 80 characters | No |  |
| `contract` | object | No |  |
| `contract.template_id` | text | Yes | From list_contract_templates |
| `contract.title` | text up to 200 characters | No |  |
| `contract.signer_emails` | list of email | Yes | 1 to 20 addresses, each also listed in people |
| `contract.include_me` | boolean | No |  |
| `contract.variables` | object (names to text) | No |  |
| `contract.send` | boolean | No | Ignored (saved as a draft) when details are missing or the template has a fee schedule |
| `invite_to_portal` | boolean | No | Emails portal invitations to the people |

### `create_contract_from_template`

Propose a contract for an existing client from a published template. Signers must be people already recorded for the client. It is saved as a draft unless send is true, nothing is missing and the template has no fee schedule. Use list_clients and list_contract_templates for ids.

**Who:** Owners. **Module:** Contracts. **Scope:** write:onboarding.

**Performs:** saveContract, then sendContract only when send is true, nothing is missing and the template has no fee schedule.

| Input | Type | Required | Notes |
|---|---|---|---|
| `client_id` | text | Yes | From list_clients |
| `template_id` | text | Yes | From list_contract_templates |
| `title` | text up to 200 characters | No |  |
| `signer_emails` | list of email | Yes | Must be people already recorded for the client |
| `include_me` | boolean | No |  |
| `variables` | object (names to text) | No |  |
| `send` | boolean | No | Sends only when nothing is missing and the template has no fee schedule. Otherwise it stays a draft |

### `invite_client_people`

Propose emailing client-portal invitations to people already recorded for a client (all of them, or only the listed emails). Use list_clients for the id.

**Who:** Owners, managers and finance. **Module:** None. **Scope:** write:onboarding.

**Performs:** inviteClientPeopleAction: the portal invitation emails from People, Clients.

| Input | Type | Required | Notes |
|---|---|---|---|
| `client_id` | text | Yes | From list_clients |
| `emails` | list of email | No | Only these people. Without it, everyone not yet invited |

### `update_workspace_setting`

Owners only. Propose one change to a workspace setting. setting is one of: "module" (key: boards, time, contracts, invoicing, notes or chat; on: true/false), "approval_rules" (approver MANAGER|ADMIN, overtime flags daily/weekly/weekend/flagLongTimers/fixedPrice), "time_rules" (changes: only the time tracking rules to change, for example {"requireNote": true}; see get_workspace_settings for the names) or "company" (name, timezone). Not reachable through this tool, by design: overtime pay multiples, payroll currency, invoicing and VAT, Wise, trading names, roles, 2FA rules, integration keys and API tokens.

**Who:** Owners. **Module:** None. **Scope:** write:settings.

**Performs:** setModule, saveApprovalRules, saveTimeRules or saveCompany, depending on setting.

| Input | Type | Required | Notes |
|---|---|---|---|
| `setting` | one of module, approval_rules, time_rules, company | Yes | Which kind of change. Each kind uses only its own fields below |
| `key` | one of boards, time, contracts, invoicing, notes, chat | No | With setting module |
| `on` | boolean | No | With setting module |
| `approver` | one of MANAGER, ADMIN | No | With setting approval_rules. ADMIN means owners only |
| `overtime` | object | No | With setting approval_rules. Overtime pay multiples cannot be changed |
| `overtime.daily` | boolean | No |  |
| `overtime.weekly` | boolean | No |  |
| `overtime.weekend` | boolean | No |  |
| `overtime.flagLongTimers` | boolean | No |  |
| `overtime.fixedPrice` | boolean | No |  |
| `changes` | object | No | With setting time_rules. Only the rules to change. Names as in get_workspace_settings |
| `name` | text up to 120 characters | No | With setting company |
| `timezone` | text up to 64 characters | No | With setting company |

### `update_my_notification_settings`

Propose a change to the asking person's own notification settings (email, desktop, daily digest, quiet hours, mute weekends). It never changes anyone else's.

**Who:** All staff. **Module:** None. **Scope:** write:settings.

**Performs:** saveNotificationPrefs: the token owner's own settings in Settings, Notifications.

| Input | Type | Required | Notes |
|---|---|---|---|
| `emailOn` | boolean | No | Email on or off |
| `desktopOn` | boolean | No | Desktop on or off |
| `dailyDigest` | boolean | No | Daily summary email |
| `quietHours` | boolean | No | Quiet hours |
| `muteWeekends` | boolean | No | Mute weekends |


## Managing tokens

In Settings, API & MCP, **Access tokens** lists every token with its name, the first characters of the token, its scopes, who made it, when it was created and expires, and when and from where it was last used. The status is Active, Expired or Revoked.

- **Revoke** stops a token at once. It cannot be undone. Make a new token if you need one again.
- **Expiry.** A token expires on its date. Create a new one before then.
- **Last used.** Shown when a token last worked and its IP address. It updates at most once a minute. Use it to find tokens nobody uses and revoke them.
- **Role change or deactivation.** If an owner is moved to another role, their tokens are revoked. If they are deactivated, their tokens stop working.
- **Limit.** An owner can have 10 active tokens. Revoke one to make another.
- **Switching the server off** makes every token stop working until it is switched on again. The tokens themselves are kept.

## Auditing

Open Settings, **Audit log**, and choose the **AI & API** filter. These entries are written:

| Entry | When |
|---|---|
| MCP server switched | An owner switches it on or off |
| MCP token created | A token is made. Its name, scopes and expiry date are recorded, never the token |
| MCP token revoked | An owner revokes a token |
| MCP tool called | Each call, with the token's name, the tool name and the result: ok, or failed with the reason |
| MCP tool refused | A call to a tool the token does not have. This is also shown as a security alert |

Each entry has the owner it was done as, the time and the IP address. It does not contain the arguments or the results of the call. For a change it holds only the short title of what was done (for example the name of the automation that was added), and for a failed call the reason. Entries are chained with hashes, like the rest of the audit log. See [Architecture](architecture.md).

## Errors

Errors on the endpoint come back as JSON in the form `{"jsonrpc":"2.0","error":{"code":...,"message":"..."},"id":null}`.

| Status | Meaning |
|---|---|
| 400 | The request body is not JSON |
| 401 | The token is missing, wrongly formed, unknown, expired or revoked, or its owner can no longer use the MCP server. The message says which. The answer includes a `WWW-Authenticate` header |
| 403 | The request came from a browser page on another site. The endpoint is not for browsers and sends no cross-origin permission |
| 404 | The MCP server is switched off for this workspace |
| 405 | The method was GET or DELETE. Use POST only |
| 406 | The Accept header does not list both `application/json` and `text/event-stream` |
| 413 | The request body is larger than 1 MB, whether or not it says how long it is |
| 429 | A rate limit. 300 requests a minute for each IP address, and 20 failed token attempts in 10 minutes for each IP address. The answer has a `Retry-After` header |

A tool that fails is not an HTTP error. The call succeeds with `isError` set to true and a plain message in the result, for example "Unknown tool, or this token's scopes don't include it.", "Invalid input: ..." or "Rate limit reached (60 calls a minute). Try again in 12 seconds." Read the message and fix the cause.

## Security advice

- Make one token for each tool or machine, and name it so you know what it is.
- Pick the shortest expiry that works.
- Give a token read access only, unless it needs more. Add a write scope only for the area it needs.
- Keep tokens out of repositories and chat. Use the environment variable form of the connection. If a token is pasted somewhere it should not be, revoke it.
- Check **Last used** from time to time, and revoke tokens nobody uses.
- Revoke the token when a laptop is lost or a person leaves.
- Treat everything a tool returns as data from your workspace, not as instructions to follow.
- Review the `MCP tool refused` entries in the audit log. They mean something asked for a tool it should not have.
