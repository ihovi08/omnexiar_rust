# Ask Omnexiar (AI assistant)

This page is for everyone who uses the assistant and for owners who switch it on. It explains what the assistant can answer, what it can propose, why nothing changes until you press Confirm, and what is sent to Anthropic.

Ask Omnexiar is a panel you open from the header. Clients never see it. It appears only when an owner has added an Anthropic API key and left the switch on. See [Integrations and API keys](admin/integrations-and-api-keys.md).

## What it can answer

It answers questions about your own work, using only what you are allowed to see. For example: "What's overdue for me?", "How many hours did I log this week?", "Which contracts are waiting for my signature?" and, for owners and finance, "Which invoices are overdue?". It cannot answer from outside Omnexiar and it does not guess: if a tool does not cover the question, it says so.

When it mentions a task, contract or invoice, it adds a link to it.

## What it can propose

The assistant can propose changes, grouped by area. Each one is a **Proposed change** card that you read and either **Confirm** or **Cancel**.

| Area | What it can propose | Who gets it |
|---|---|---|
| Automations | Add an automation to a board. Switch an automation on or off | Anyone who can use Boards. The board's owner or a manager must be the one asking, as in the app |
| Templates | Create a board template. Create a contract template as a draft. Create a Notes page from Markdown | Board and Notes tools: all staff. Contract template: owners |
| Onboarding | Set up a new client with its people, a contract from a published template and portal invitations. Create a contract for an existing client. Invite a client's people to the portal | Onboarding a client: owners and finance. Contract tools: owners. Portal invitations: owners, managers and finance |
| Settings | Switch a module, change approval rules, time tracking rules, the company name or timezone | Owners only |
| Your notifications | Change your own notification settings | Everyone on staff |

A contract with a fee schedule (milestones, fixed price, hourly or retainer) is always saved as a draft. Contracts with missing details are saved as drafts too. They are sent only when nothing is missing and no fee schedule is needed, and only if you asked for it.

## Nothing changes until you press Confirm

A proposal does not write anything. The assistant checks the request, then stores a proposal and shows you a card with the title, the details and any warnings. Only when you press **Confirm** does Omnexiar make the change, as you, through the same code the screens use. That means every permission check, validation and audit entry still applies.

- A proposal expires after 30 minutes.
- A proposal can be confirmed once. If two people or two tabs try, only one succeeds.
- The assistant can make at most 3 proposals for one question.
- If your role or the module settings change before you confirm, the change is refused.
- The proposal is recorded under your name. Confirmed changes appear in the audit log as **Assistant change confirmed**, and failed ones as **Assistant change failed**.

## What it can never do

The assistant has no tools for these, so it cannot do them even if asked:

- Delete anything.
- Change roles, people, two-factor rules or permissions.
- Create, change, send or pay invoices, or record or match payments.
- Read or change API keys and other secrets.
- See pay rates, salaries or payroll, or client billing amounts.
- Change overtime pay multiples, VAT, Wise, trading names or MCP tokens.

## Who gets which tools

The assistant is given a tool only if the person's role and the module switches allow it. Tools it does not offer cannot be called.

| Tool group | Who | Module needed |
|---|---|---|
| My tasks, search tasks, boards, automations | All staff | Boards |
| Hours, timesheets, time off | All staff, limited to the people they may see | Time |
| Contracts | All staff, limited to contracts they may see | Contracts |
| Contract templates | Owners | Contracts |
| Invoices | Owners and finance | Invoicing |
| Clients | Owners, managers and finance | None |
| People | All staff | None |
| Chat channels | All staff | Chat |
| Workspace settings | Owners | None |

The table of every tool, with its inputs, is in [MCP server](mcp-server.md). The same tools are used there.

## The model and the on/off switch

In Settings, Integrations & API keys, owners choose the model: **Claude Opus 5.5** (the default, most capable) or **Claude Sonnet 5.5** (faster, lower cost). Owners can also switch the assistant off for everyone. Without a key, the button is hidden.

## Limits

| Limit | Value |
|---|---|
| Questions per person | 12 in 10 minutes and 150 a day |
| Question length | 1,000 characters |
| Earlier turns sent with a question | The last 12 in the panel |
| Proposals per question | 3 |
| Lookups per question | 8 rounds of tool calls |
| Confirmations per person | 20 in 10 minutes |
| Proposal lifetime | 30 minutes |

If you go over a limit, the panel tells you when to try again.

## What is logged

- Confirmed and failed proposals are in the audit log, with the person, the tool and a short description.
- A proposal is stored in the database with its details. Proposals older than 7 days are removed the next time that person creates one.
- Your questions and the answers are not stored by Omnexiar.

## What is sent to Anthropic

For each question, Omnexiar sends Anthropic:

- Your question and the earlier turns in the panel.
- A short instruction that includes your name, your role, the company name, the company timezone and today's date.
- The names and descriptions of the tools you can use.
- The results of the lookups needed to answer, cut to 30,000 characters each. These can include task titles, names, hours, contract titles and invoice totals that you are allowed to see.

It does not send keys, passwords, pay rates, or data from outside your permissions. Anthropic processes this under its own terms for the API. If that is a problem for your company, leave the key out and the assistant stays off. See [Architecture](architecture.md) for how keys are stored.
