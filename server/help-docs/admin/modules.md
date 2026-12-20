# Modules

This page is for owners. It explains how to switch modules on and off, what disappears when you do, and how to connect Slack alerts and calendar feeds.

Go to Settings, **Modules & integrations**. Only owners can open it.

## Switching modules on and off

There are six modules:

| Module | What it covers |
|---|---|
| Boards & tasks | Kanban, table, timeline and automations |
| Time & timesheets | Timers, approvals, time off and payroll |
| Contracts & e-sign | Templates, bulk send and sealed PDFs |
| Invoicing | Bill clients from approved hours |
| Notes | Docs, specs and runbooks linked to boards |
| Chat | Channels, direct messages, files and voice notes |

Overview and People are always on (People is for owners, managers and Finance). Switching a module off hides it for everyone. Its menu item and commands disappear, and a link to one of its pages gives "This page doesn't exist". Nothing is deleted: switch the module on again and everything is back.

Some effects to know about:

- **Invoicing** off removes Finance. Payroll then shows as a tab on Times for owners and finance.
- **Chat** off stops the chat server from accepting messages as well as hiding the page.
- The assistant and the MCP server only offer tools for modules that are on.

Each change is saved in the audit log under Settings. An owner can also ask the assistant to switch a module, which needs the owner to press Confirm, or give an MCP token the write scope for workspace settings. See [AI assistant](../ai-assistant.md) and [MCP server](../mcp-server.md).

## Calendar feed

Switch on **Calendar feed (.ics)** so each person can subscribe to a private, read-only calendar of their due tasks and approved time off in Google Calendar, Outlook or Apple Calendar. People create their own link in Settings, Account & security. Switching the feed off makes every existing link stop working.

Two-way sync with Google Calendar and Outlook Calendar is shown as coming soon.

## Slack alerts

Connect Slack with an incoming webhook:

1. In Slack, create an incoming webhook for the channel you want and copy its address. It starts with `https://hooks.slack.com/services/`.
2. In Modules & integrations, choose **Connect** under Slack and paste it. Omnexiar posts a test message first and saves the webhook only if that works.
3. Choose which alerts go to the channel: **Timesheets and time off waiting for approval**, and **Contracts signed, declined or completed**.

Only those two kinds of alert are relayed, and only when they are meant for an owner or manager. Direct messages, mentions and comments are never sent to Slack. The webhook address is stored encrypted and only a hint of it is shown. You can send a test message again, change the alerts, or disconnect. Other host names are refused.

The encryption key for the webhook comes from `AUTH_SECRET` (or `MFA_ENCRYPTION_KEY` if the server sets one). If the person who runs the server changes it, reconnect Slack. See [Deployment and operations](../deployment-and-operations.md).

## Other cards on the page

- **Wise Business**: balances and payment matching. See [Wise payments](wise.md).
- **Xero**: **Export CSV** gives a Xero import file from Finance. There is no live sync.
- **Stripe**, **QuickBooks** and the calendar apps are marked coming soon.
- **Single sign-on**: see [Single sign-on](single-sign-on.md).
- **Ask Omnexiar**: add an API key and switch the assistant on. See [AI assistant](../ai-assistant.md).
