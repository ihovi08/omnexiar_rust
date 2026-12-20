# Roles and permissions

This page is for owners who decide who gets which role, and for anyone who wants to know why they can or cannot do something. It lists the five roles, a table of what each can do, and the rules that are not obvious from the table.

The same table is in the app at Settings, Roles & permissions (owners only). This page was checked against the code, and where the code does something the in-app table does not show, this page says so.

## The five roles

| Role | Who it is for | How it is set |
|---|---|---|
| Owner | The people who run the workspace. Called ADMIN in the database | Changed in People by an owner |
| Manager | Team leads who run a team: approvals, boards and time off | Changed in People by an owner |
| Finance | People who handle pay and invoices | Changed in People by an owner |
| Member | Everyone else on the team | Changed in People by an owner |
| Client | People at a client company, who use the portal only | Created only by a client invitation. Cannot be picked as a staff role |

A **contractor** is not a separate role. It is a Member account that an owner onboarded under People, Contractors. It has exactly a member's permissions, plus its own invoices under **Invoices** in the menu. See [Contractors](user/subcontractors.md).

## The menu

Everyone, clients included, uses the same app: the same header, menu, phone tab bar and page layouts. Only the items in the menu follow the role. The order is fixed:

| Who | Menu |
|---|---|
| Owner and Finance | Overview, Boards, Chat, Notes, Times, Finance, Contracts, People |
| Manager | Overview, Boards, Chat, Notes, Times, Contracts, People |
| Member | Overview, Boards, Chat, Notes, Times, Contracts |
| Contractor | Overview, Boards, Chat, Notes, Times, Invoices, Contracts |
| Client | Overview, Boards, Chat, Notes, Invoices, Contracts, Shared |

- Managers have no Finance item, because Finance shows pay and only owners and Finance can see pay.
- Members and contractors have no People item, and the People pages send them to Overview.
- A contractor's **Invoices** is their own invoices to the company. It is not in Times.
- Members, Finance and contractors see **Contracts** only once a contract involves them (they made it or sign it). The page still opens from a link.
- A module that an owner switched off hides its item for everyone. See [Modules](admin/modules.md).
- On a phone the tab bar shows Overview, Boards, Chat and Times (Invoices for clients), and **More** lists the whole menu in the same order.

A workspace always needs at least one active owner. An owner cannot deactivate their own account. If a person stops being an owner, any MCP tokens they made are revoked at once.

## What each role can do

A dash means no. Several areas depend on a module, which an owner can switch off. See [Modules](admin/modules.md).

### People and time

| What | Owner | Manager | Finance | Member | Client |
|---|---|---|---|---|---|
| Open People (the list of members, clients and contractors) | Yes | Yes | Yes | - | - |
| See who is working now | Everyone | Own team | - | - | - |
| Approve timesheets | Everyone | Own team, and unassigned people when the rule allows | - | - | - |
| Approve time off | Everyone except themselves | Own team members | - | - | - |
| Set hourly pay rates and see pay | Yes | - | Yes | - | - |
| Close pay periods and export payroll | Yes | - | Yes | - | - |
| Pay a closed pay period (record a payment or pay with Wise) | Yes | - | Yes | - | - |
| See their own pay for each closed period, and whether it is paid | Yes | Yes | Yes | Yes | - |
| Add their own bank details for pay | Yes | Yes | Yes | Yes (not contractors) | - |
| Add or change someone else's bank details for pay | Yes | - | Yes | - | - |
| Invite people, change roles, deactivate | Yes | - | - | - | - |
| Book other people's time in Planning | Everyone | Themselves and their team | - | - | - |

Owners do not need approval for their own timesheet: it is approved when they submit it. A sole owner can approve their own time off.

### Work

| What | Owner | Manager | Finance | Member | Client |
|---|---|---|---|---|---|
| Create boards and tasks | Yes | Yes | Yes | Yes | - |
| Edit or archive any board | Yes | Yes | Own boards | Own boards | - |
| Comment on tasks on shared boards | Yes | Yes | Yes | Yes | Yes, where shared |
| Open a board | All | All | Open boards, and ones they belong to | Open boards, and ones they belong to | Shared boards only |

### Contracts

| What | Owner | Manager | Finance | Member | Client |
|---|---|---|---|---|---|
| Create, send, void and delete contracts | Yes | - | - | - | - |
| Manage templates, clauses, folders and branding | Yes | - | - | - | - |
| See contracts | All | All | Created by them or where they sign | Created by them or where they sign | Where they sign |
| Sign a contract they are named on | Yes | Yes | Yes | Yes | Yes |
| Approve deliverables and pay invoices | - | - | - | - | Yes |

### Finance

| What | Owner | Manager | Finance | Member | Client |
|---|---|---|---|---|---|
| Open Finance, create and send invoices | Yes | - | Yes | - | - |
| Set client billing rates and budgets | Yes | - | Yes | - | - |
| Open a project's Finances page (managers see hours only, not amounts) | Yes | Hours only | Yes | - | - |
| Onboard, change and end contractors | Yes | - | - | - | - |
| See contractors, add their bank details for Wise | Yes | - | Yes | - | - |
| Approve, send back and pay contractor invoices (Bills) | Yes | - | Yes | - | - |
| Send invoices for their own work (Invoices in the menu) | - | - | - | Contractors only | - |
| Claim expenses and see their own claims (Times, Expenses) | Yes | Yes | Yes | Yes (not contractors) | - |
| See everyone's expense claims; approve, send back and pay them (Finance, Expenses) | Yes | - | Yes | - | - |
| See their own company's invoices | - | - | - | - | Yes |

### Notes

| What | Owner | Manager | Finance | Member | Client |
|---|---|---|---|---|---|
| Create pages and spaces | Yes | Yes | Yes | Yes | Only in a space shared to edit |
| Open pages | Every page except other people's private spaces | As shared | As shared | As shared | Shared pages only |
| Read someone else's private space | - | - | - | - | - |

### Client portal and chat

| What | Owner | Manager | Finance | Member | Client |
|---|---|---|---|---|---|
| Add a client's people and send portal invitations | Yes | Yes | Yes | - | - |
| Switch a client's access on or off, share boards | Yes | Yes | - | - | - |
| Share a chat channel with a client | Yes | Yes | - | - | - |
| Chat | Yes | Yes | Yes | Yes | Shared channels and chats they are in |
| Join chats automatically when the account is created | Public channels | Public channels | Public channels | Public channels (contractors too) | Channels shared with their company |

A new staff account joins the public channels only. It is never added on its own to private chats, direct messages or External chats (shared with a client). An owner can add a contractor, or anyone, to other chats by hand.

### Workspace

| What | Owner | Manager | Finance | Member | Client |
|---|---|---|---|---|---|
| Company timezone, modules, integrations and API keys | Yes | - | - | - | - |
| Approval rules, time rules, trading names, Wise settings, audit log | Yes | - | - | - | - |
| Ask Omnexiar (the AI assistant) | Yes | Yes | Yes | Yes | - |
| Create API and MCP tokens | Yes | - | - | - | - |
| Two-factor authentication | Required | Required | Required | Optional | Not used. Email code to sign |

Differences from the table in the app: Finance can also add a client's people and send portal invitations, and a client can create notes in a space that was shared with them to edit. The app table shows "Create pages and spaces" as not allowed for clients and "Invite clients" as not allowed for Finance.

## Rules that are not obvious

### Board access

A board with no members is open to everyone on staff. Once someone is added as a member, only these people can open it: the board owner, owners, managers and the members. A member is a Viewer (can open and comment) or an Editor (can also change tasks). Owners and managers can always change a board. Details are in [Boards and tasks](user/boards.md).

### Contract visibility

Owners and managers see every contract. Finance and members see only contracts they created or are named on as a signer. Clients see only contracts they are named on. Only owners can create, send, void and delete contracts, and only the owner who made a draft can edit it. See [Contracts](user/contracts.md).

### Who approves timesheets

Owners assign each member, finance person, contractor or manager to a manager in People: in the person's drawer (Manager), on their phone page, or for a contractor on their page under People, Contractors. The choices are the active managers and owners. Choose **No manager** to hand the person back to the owners.

Owners choose in Settings, Approval rules. By default a person's line manager approves their time, and owners can always step in. If the rule is "Owners only", managers approve nothing. A manager approves only the people assigned to them. People without a manager are managed by the owners: only owners approve their timesheets and time off, and a manager who tries is refused. Nobody approves their own time, except that owners are approved automatically and a sole owner can approve their own time off. Managers approve time off only for their own team members, and owners approve everyone else's. See [Times](user/times.md).

### Two-factor authentication policy

By default owners, managers and finance users must set up two-factor authentication. Until they do, every page, action and realtime connection sends them to the setup screen. Members can turn it on if they wish. The person who runs the server can change the list of roles with the `REQUIRE_2FA_ROLES` setting, or set it empty to switch the requirement off. See [Deployment and operations](deployment-and-operations.md).

### What the assistant and MCP inherit

- **Ask Omnexiar** acts as the person asking. Each tool is offered only if that person's role and the module switches allow it, and each change goes through the same checks as the screen would. See [AI assistant](ai-assistant.md).
- **MCP tokens** belong to an owner and act with that owner's permissions, limited further by the token's scopes. A token stops working if its owner is deactivated or is no longer an owner. See [MCP server](mcp-server.md).
- Neither can delete anything, change roles, read keys, see pay rates or create, send or pay invoices. Neither can approve, send back or pay contractor invoices. Neither can see or change bank details, staff pay or expense claims.
