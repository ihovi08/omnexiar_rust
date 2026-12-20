# Wise payments

This page is for owners and finance users who connect Wise Business so that invoices print the right bank details and incoming payments are matched to invoices. For client invoices Omnexiar only reads from Wise. The exceptions are paying contractor invoices and paying staff (pay and expense claims), when an owner or Finance chooses **Pay with Wise** and confirms with their password (see [Paying contractors](#paying-contractors) and [Paying staff](#paying-staff)).

Settings, **Wise payments** is for owners. Finance users work with the payments list and the **Wise payments to check** list.

## What it does

- Prints the bank details for the invoice's currency (GBP, EUR or USD) on invoices, PDFs and emails.
- Shows live balances for each currency.
- Matches money received to sent invoices by the invoice number in the payment reference, and marks them paid or part paid.
- Lists any payment it cannot match with confidence, for a person to assign or dismiss.

Without a connection, invoices still print the bank details you saved, and finance marks payments as received by hand.

## Set up

1. In Wise, open Settings, Developer tools, API tokens and add a token for your Wise Business account.
2. In Omnexiar open Settings, **Integrations & API keys**, section **Wise payments**, and set **Wise API token**.
3. Choose the environment in **Wise environment**: the live address `https://api.wise.com`, or Wise's sandbox `https://api.wise-sandbox.com` for testing. Your token is sent to that address.
4. Nothing else to set up. Wise no longer lets personal API tokens read balance statements for UK and EEA accounts (the signing that used to allow it has been retired), so payments arrive without the payer's reference. Omnexiar reads the payer's name from your Wise activity instead and suggests the invoice for you to assign. Where Wise does allow statements, payments match by invoice number on their own.
5. Choose **Test connection**. It reports the Wise profile it connected to.
6. In Settings, Wise payments, check the account details printed on invoices and choose **Turn on payment matching**.

Each field change asks for your password. See [Integrations and API keys](integrations-and-api-keys.md).

## The webhook

**Turn on payment matching** asks Wise to call Omnexiar when money arrives (the event is a balance update). The server's `APP_URL` must be an `https` address on port 443, because Wise only sends webhooks there. The webhook address is `https://YOUR-DOMAIN/api/wise/webhook`.

If Wise does not let your token create the webhook, create it in Wise: Settings, Developer tools, Webhooks, event "Balance update", with that address.

Every webhook request must carry Wise's digital signature, checked against Wise's published public key (the sandbox key when the sandbox is selected). Unsigned or wrongly signed requests are refused. Each delivery is stored first, so a delivery that failed is retried.

## Matching rules

Matching never guesses. A payment is matched only when all of these are true:

- The payment reference contains exactly one invoice number. Spaces, dashes, dots, slashes and underscores between characters are ignored, so "inv 2026 014" matches `INV-2026-014`. One number inside a longer one does not match.
- The invoice is sent, not paid and not voided.
- The invoice was sent with **Mark as paid when the payment arrives** switched on.
- The payment is in the same currency as the invoice.
- The payment is no more than what is still due. A smaller amount is a part payment.

Everything else goes to **Wise payments to check**, with the reason, for example "No invoice number in the reference" or "Paid in EUR, INV-2026-014 is in GBP".

## Needs checking

Owners and finance see the list under Wise payments to check. For each payment choose the invoice it belongs to, or dismiss it. Assigning a payment is refused if the currencies differ or the amount is more than the balance. Record it by hand in that case.

## How often it runs

Besides the webhook, the server reads the last three days of each balance statement every 15 minutes, when Wise allows it, and also retries stored webhooks. When Wise refuses statements, it reads the recent activity list instead and adds the payer's name to payments waiting to be checked: only when exactly one received payment in Wise has the same amount and currency within an hour. The name puts that client's invoice for that amount first under **Wise payments to check**; you still choose **Assign**. Only payments received after matching was turned on are considered. **Check now** runs this at once. The server job can be switched off with `WISE_MATCHING=off`. See [Deployment and operations](../deployment-and-operations.md).

## Audit

Turning matching on is recorded as an audit event. Payments marked paid by matching are recorded on the invoice with the way they were paid.

## Paying contractors

Owners and Finance can pay an approved contractor invoice from Finance, **Bills**, with **Pay with Wise**. See [Contractors](../user/subcontractors.md).

**Bank details.** An owner, Finance or the contractor enters them once, for any bank account in any country and any currency Wise pays out to. The form is built from Wise's account requirements for that currency (`/v1/account-requirements`), and fields that change the form, such as the country, ask Wise again. Omnexiar sends the details to Wise, which creates a recipient account, and keeps only the recipient's id, its currency and a masked summary such as "INR · Local bank account · account ••4321". When the account currency differs from an invoice's, Wise converts on payment. The full details are never stored or logged in Omnexiar. Without a Wise connection the bank details form is not offered, and payments are recorded by hand.

**Paying.** After you confirm with your password, Omnexiar:

1. Creates a quote for exactly the amount still due, in the invoice's currency. It pays from the balance in that currency if you hold one, otherwise from the balance in the company currency.
2. Creates the transfer. Its customer transaction id is Omnexiar's payment id, so a retry can never create a second transfer.
3. Tries to fund it from the balance.

If Wise funds it, the invoice is marked **Paid**. Wise often asks for strong customer authentication (SCA) before money leaves the account, or refuses because the balance is too low. The payment then waits as **Approve in Wise**, with a link to the transfer in Wise. Approve it there, then choose **Check status**. The invoice is marked paid only when Wise reports the transfer as sent (or funded from the balance). A cancelled or returned transfer shows as **Failed**, and the invoice stays approved so you can pay it another way.

**Webhook (automatic).** Omnexiar subscribes to Wise's "Transfer update" event (`transfers#state-change`) by itself: when the Wise API token is saved, when the server starts, and before each Wise payment. Payments then move to Paid or Failed without **Check status**. Settings → Wise payments → **Contractor payouts** shows whether it's on, with **Set up now** to retry. It needs `APP_URL` to be the live https address. If Wise doesn't let the token create webhooks, add it by hand in Wise (Settings → Developer tools → Webhooks, event `transfers#state-change`, address `https://<your site>/api/wise/webhook`). Deliveries are checked with Wise's signature like the balance webhook.

The API token needs permission to create recipients, quotes and transfers. Every step is recorded in the audit log under Money.


## Paying staff

Owners and Finance can also pay the team with Wise: a closed pay period's lines (Finance, **Payroll**, **Payments**) and approved expense claims (Finance, **Expenses**). See [Expenses and getting paid](../user/expenses.md).

**Bank details.** Anyone on the team except clients and contractors (owners, managers, Finance and members) adds their own in Settings, Account & security, **Pay**. Owners and Finance can add or change them from the person's drawer in People or from Finance, Payroll. It is the same form as for contractors, built from Wise's account requirements for the currency, for any country. The details go to Wise only; Omnexiar keeps the recipient id, its currency and a masked summary. Each change is in the audit log, without account numbers.

**Paying.** Exactly as for bills: a quote for what is still due, a transfer whose customer transaction id is Omnexiar's payment id (a retry can never pay twice), then funding from the balance. Their account can be in another currency: Wise converts. If Wise asks for SCA or the balance is too low, the payment shows **Waiting for Wise approval** with a link to the transfer; approve it in Wise and choose **Check status**, or let the transfer webhook move it on. **Pay everyone with Wise** does this once per person with one password, and skips people who are paid, have a transfer on its way, or have no bank details.

Only a closed (approved) pay period and an approved claim can be paid. Every step is in the audit log under Money. Staff pay is not available to Ask Omnexiar or the MCP server.
