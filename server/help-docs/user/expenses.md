# Expenses and getting paid

This page is for everyone on the team who is paid through Omnexiar: owners, managers, Finance and members. It covers your bank details for pay, seeing your own pay, and claiming back expenses. Clients are never paid through Omnexiar. Contractors are paid through their own invoices and put their costs on them, so they don't see expense claims; see [Contractors](subcontractors.md).

## Your bank details for pay

Open Settings, **Account & security**, section **Pay**, and choose **Add bank details**. Pick the currency your bank account holds and fill in the form, which asks for exactly what Wise needs for that currency and country (sort code and account number, IBAN, IFSC and so on).

The details go straight to Wise, which sets up a payee. Omnexiar keeps only a masked summary such as "GBP · Local bank account · account ••5678". The full numbers are never stored or logged in Omnexiar. Pay and expenses in another currency are converted by Wise when they are paid.

Owners and Finance can also add or change them for you: from your drawer in People, or from Finance, Payroll, next to a person with no bank details. Every change is recorded in the audit log (without account numbers).

Bank details can only be added when your owner has connected Wise. Without Wise, you're paid outside Omnexiar and the payment is recorded by hand.

## My pay

The same **Pay** section lists your closed pay periods, newest first: the dates, your approved hours, the amount and whether it is **Unpaid**, **Part paid**, **Waiting for Wise approval**, **Paid** or **Failed**. You see your own pay only. You're notified (and emailed) when a pay period is paid.

A pay period can be paid only after it's approved and closed: every timesheet with hours is approved and an owner or Finance closes the period, which freezes the amounts. See [Times](times.md).

## Claiming an expense

Open Times, **Expenses** (or go to `/expenses`) and choose **New claim**.

| Field | What to enter |
|---|---|
| What was it for? | A short title, for example "Train to the client workshop" |
| Amount and currency | What you paid, in the currency you paid it in |
| Paid on | The day you paid. It can't be in the future |
| Category | Travel, Meals, Accommodation, Software and subscriptions, Equipment, Office supplies, Training or Other |
| Project | Optional. Only projects you can see are listed. Approved claims for a project count as that project's cost in Profit |
| Notes | Optional |
| Receipt | A photo (JPG, PNG, WebP or GIF) or a PDF, up to 10 MB |

**Save draft** keeps it to yourself. **Send for approval** needs the receipt. Owners and Finance are notified and emailed.

## What happens next

| Status | Meaning |
|---|---|
| Draft | Only you see it. Edit it, attach or replace the receipt, send it or delete it |
| Waiting for approval | Owners and Finance have it in Finance, Expenses |
| Sent back | They said what to fix. Fix it, then **Send again**, or delete it |
| Approved | It will be paid to your bank account |
| Paid | The money was sent, with Wise or another way |

You're notified and emailed when a claim is approved, sent back (with the reason) and paid.

## For owners and Finance

Finance, **Expenses** lists every claim that was sent (drafts stay with the person), with filters for To approve, To pay, Sent back and Paid. The panel shows the receipt, the project and the person's bank details summary. You can:

- **Approve**, or **Send back** with a reason.
- **Approve and pay with Wise** (or **Approve and record payment**) in one step.
- **Pay with Wise**: confirm with your password. Wise may ask you to approve the transfer in Wise; the claim then shows **Approve this transfer in Wise** and **Check status**. See [Wise payments](../admin/wise.md#paying-staff).
- **Record payment**: the date, amount and reference of a payment you made another way. Part payments are fine.

Nobody approves or pays their own claim, unless there is no other owner or Finance person.

Expenses stays in Finance when the Invoicing module is off.

## Who sees what

| | Their own claims and pay | Everyone's claims | Everyone's pay |
|---|---|---|---|
| Members and managers | Yes | No | No |
| Finance and owners | Yes | Yes | Yes |

Every check is made on the server. Expense claims and staff pay are not available to Ask Omnexiar or the MCP server.
