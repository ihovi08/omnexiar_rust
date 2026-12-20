# Finance and invoicing

This page is for owners and finance users who bill clients and run payroll. It covers billing rates, invoices, automatic invoices, reminders, payments, credit notes, VAT and Wise payment matching.

Most of Finance needs the Invoicing module. If your owner has switched it off, Finance keeps only Bills and Expenses, and Payroll moves to Times. See [Modules](../admin/modules.md).

## Who can use Finance

Only owners and the Finance role can open Finance, create and send invoices, and set billing rates and hourly pay rates. Managers can open a project's Finances page from a board, which shows hours but not amounts. Members cannot see any of it. See [Roles and permissions](../roles-and-permissions.md).

## The Finance tabs

| Tab | What it shows |
|---|---|
| Invoices | All invoices with filters for All, Drafts, Sent, Overdue and Paid, and cards for Ready to invoice, Outstanding, Overdue and Paid in the month |
| Budgets | A budget for each project, client or internal. A budget can warn owners at 80 and 100 percent |
| Profit | Revenue invoiced minus the cost of your team's time (and approved fixed-price or milestone invoices from contractors, and approved expense claims for a project), per project and per month |
| Payroll | Each person's hours in a pay period at their hourly pay rate, closing the period, and paying each person once it is closed. Contractors are not on payroll |
| Bills | Invoices contractors send in Omnexiar: approve, send back with a reason, record a payment or pay with Wise. Stays available when the Invoicing module is off. See [Contractors](subcontractors.md) |
| Expenses | Expense claims from the team, with receipts: approve, send back with a reason, record a payment or pay with Wise. Stays available when the Invoicing module is off. See [Expenses and getting paid](expenses.md) |

**Export to Xero** downloads a CSV in Xero's import format. There is no live sync with Xero.

Totals in several currencies are never added together. Each currency is shown on its own, for example "£14,490 · + €4,000 in EUR".

## Billing rates

Each client has one billing rate at a time, with a history, set in People, Clients. The rate has a mode:

| Mode | What you enter | When it is billed |
|---|---|---|
| Hourly | An hourly rate | When each pay period ends, from the approved billable hours of each hourly project |
| Fixed price | A price, per project or per pay period | Per pay period: the fee when each period ends. Per project: the share due on signing, then the rest on the delivery date |
| Milestones | A list of milestones, each with a title, a fee and a due date | Each milestone on its due date. A milestone with no date is invoiced by hand |
| Monthly retainer | A monthly fee | Every 30 days from the retainer's start |

**Applies from** is the first day of a pay period. The rate starts then and runs until the next rate starts. Rates saved for a date in the past change nothing already invoiced: invoice lines keep the price they were made with. Saving a second rate for the same period replaces the first. When a contract is signed, its fees can set the rate. Editing the rate by hand removes that link.

Hours with no hourly rate show as "approved hours have no rate yet" on the Ready to invoice card.

## Creating an invoice

Choose **New invoice**, pick the client and a mode:

- **Approved hours**: approved billable hours for a project and a period.
- **Part of price**: a percentage of a project's fixed price.
- **Period fee**: the fixed fee for one pay period.
- **Milestone** (or **Project milestone**): one of the client's billing-rate milestones, or one of the project's milestones.
- **Monthly fee**: one 30-day retainer cycle.
- **One-off**: an empty invoice for any amount.

Only the modes that fit the client's rate and the project's billing are offered. 

An invoice is a draft until it is sent. A draft can be edited, previewed as a PDF, duplicated or discarded. **Save draft** sits next to Preview PDF (on a phone, in the bottom bar): it shows "Saving…", then "Draft saved" until you change something again. Discarding a draft releases its hours so they can be invoiced again. Numbers follow the format in Settings, Invoicing and VAT (default `INV-{YYYY}-{###}`).

## Automatic invoices

Once an hour the server checks every client with a billing rate and creates **draft** invoices for anything that is due and not yet billed. Automatic invoices are never emailed to the client. Owners and finance get a notification, "Draft invoice <number> for <client>", and must check and send each one.

Rules:

- Only dates from when the rate was set are billed. There is no back-billing of older dates.
- Each invoice carries a key naming what it bills, so nothing is billed twice. Hours already billed by hand are skipped.
- Hourly invoices cover the pay period that just ended, and the one before it if a run was missed.
- The client's VAT setting and payment terms are used.

**To switch it off.** The person who runs the server sets `INVOICE_AUTO=off` in the server environment and restarts. This stops all automatic drafts. Without it the job runs. See [Deployment and operations](../deployment-and-operations.md).

## Sending

Open a draft and choose **Review and send**:

- **Email.** The client's trading name emails the invoice with the PDF attached. This needs email to be set up. See [Email](../admin/email.md).
- **I'll send it myself.** Download the PDF and mark the invoice as sent.

In the send dialog you can switch on payment reminders and **Mark as paid when the payment arrives**. A sent invoice is frozen.

## Reminders

For sent, unpaid invoices with reminders on, Omnexiar emails the client 3 days before the due date and 3 days after it. You can also send a reminder now. It needs a billing email on the client.

## Payments, part payments and credit notes

- **Record a payment** on a sent invoice with a date and method. A payment can be part of the balance. When the balance reaches zero the invoice becomes Paid. A payment cannot exceed what is still due.
- **Issue credit note** is for sent, unpaid invoices: a part credit including VAT, up to what is still owed. When the credit clears the balance the invoice counts as settled.
- **Void** is for sent invoices with no payments. It issues a credit note for the balance and releases the hours for invoicing again. If payments exist, issue a credit note for the rest instead. Drafts are deleted, not voided.

Credit notes have their own numbers. Every one is recorded in the audit log.

## VAT

Settings, Invoicing and VAT has a list of tax rates. The default list has Standard (UK) 20 percent, Reduced (UK) 5 percent, Zero-rated, Exempt, Reverse charge (EU B2B) and two that start switched off. A client can be marked **reverse charge**, which charges no VAT on its invoices. Owners can add rates, add invoice custom fields (for example PO number), and set the number format, default payment terms, company VAT number and late fee.

## Wise payment matching

When Wise is connected, money received is matched to sent invoices by the invoice number in the payment reference, in the same currency. A match marks the invoice paid, or part paid. Anything unclear is listed under **Wise payments to check** for an owner or finance user to assign. Nothing is guessed. See [Wise payments](../admin/wise.md).

## Payroll

The Payroll tab shows each person's hours in a pay period at their hourly rate. Owners and finance set hourly pay rates. A new rate takes effect immediately and applies to every pay period that is not closed. **Close period** is possible after the period ends, once every timesheet with hours is approved. A closed period keeps the amounts it was paid at. Contractors are left out: they are paid through their invoices under Bills, and their timesheets do not hold up closing a period. See [Times](times.md) and [Contractors](subcontractors.md).

### Paying a closed pay period

Once a pay period is closed (every timesheet approved, amounts frozen), a **Payments** card appears under the table with each person, their amount, their bank details summary (or "No bank details") and a status: **Unpaid**, **Part paid**, **Waiting for Wise approval**, **Paid** or **Failed**. Only a closed period can be paid.

- **Record payment**: the date, amount and reference of a payment made another way (your bank, a payroll provider). Part payments are fine.
- **Pay with Wise**: confirm with your password. Omnexiar sends what is still due to the bank details the person added, converting the currency if their account is in another one. Wise may ask you to approve the transfer in Wise; the line then shows **Approve in Wise** and **Check status**.
- **Pay everyone with Wise**: one password, one Wise transfer per person who has bank details and something due, and a result per person. People without bank details are skipped: record their payment instead. It is safe to press again: paid people and people with a transfer on its way are skipped.

Each person is notified and emailed when their pay is paid in full, and sees it in Settings, Account & security, **Pay**. Owners and Finance can add someone's bank details from the Payments card or their drawer in People. See [Expenses and getting paid](expenses.md) and [Wise payments](../admin/wise.md#paying-staff).
