# Contractors

This page is for owners who bring in freelancers or other companies, for Finance who pays them, and for contractors themselves. It covers onboarding, the contract that sets their pay, sending invoices, approval and payment.

## What a contractor is

A contractor is a person or a company that works alongside your team but is paid through their own invoices, not through payroll.

- They sign in with a normal staff account with the **Member** role. They follow the same rules as any member: boards, tasks, chat, time tracking, notes and time off. Their menu is Overview, Boards, Chat, Notes, Times, **Invoices**, Contracts. Like members, they have no People. See [Roles and permissions](../roles-and-permissions.md).
- When their account is created they join the public chat channels only, never private chats, direct messages or chats shared with a client. An owner can add them to other chats by hand.
- People shows a **Contractor** tag next to their name.
- They are left out of payroll. Their time is never on a pay run, and their timesheets do not hold up closing a pay period.
- Their contract sets how they are paid: an hourly rate, a fixed price, or milestones.
- They send invoices in the app, under **Invoices** in the menu. Owners and Finance approve and pay them under Finance, **Bills**.

## Onboarding (owners)

Onboarding starts with the contract, the same way as People, Clients, **New client**. Go to People, **Contractors**, and choose **Add contractor**. The **Add contractor** page is the New contract page with a **Contractor** step first (on a phone, a step of its own in the contract wizard):

1. **Contractor**: pick **Individual** or **Company**. Enter their name and email. For a company, add the registered name and company number. The VAT or tax number and the address are optional. Tick the projects they will work on, if any. On a board that has a members list, they are added as an editor once their account exists. Open boards need nothing.
2. **Contract type**: how they are paid, **Hourly**, **Fixed price** or **Milestones**, then the rate, price or milestones, the payment terms and the currency.
3. The title, the **Template** and the contract text, as for any contract. A contractor contract starts from the **Contractor agreement** template (any published template can be picked instead). If the workspace has no Contractor agreement, a built-in one is added the first time it's needed; edit it under Contracts, Templates like any other. They are the first signer and you sign after them.
4. **Send for signature** adds them, emails their team invitation (as a member) and sends the contract. **Save draft** adds them and invites them, and keeps the contract as a draft to send from their page later.

You land on their page under People, Contractors. To link a contract you already made, or to start one again after it was voided or declined, use **Start contract** on their page (it also starts from the Contractor agreement unless you pick another template). If an email cannot be sent, they are still added and their page shows **Resend invite**. If the email already belongs to an active member account, that account is linked and no invitation is sent. Owner, manager, finance and client accounts cannot be made contractors.

Their page shows an **Onboarding** card with three steps:

| Step | Done when |
|---|---|
| Account | They accepted the invitation and created their account |
| Contract | Everyone has signed and the PDF is sealed |
| Payments | The signed contract has set up how they are paid |

From there owners can **Edit details**, **Start contract** (when there is none, or it was voided or declined), **Send for signature** (a draft), **Resend invite** and **End contract**. Ending stops new invoices, deactivates their account (signed out everywhere, any open invite revoked). Invoices they already sent can still be approved and paid.

**Delete** removes a contractor added by mistake or for a test: their payment schedule and any invoices that weren't approved go with it, and their account is deactivated. A contractor with approved or paid invoices can't be deleted (those are financial records); end their contract instead.

Once a contractor has an account, owners can set their **Manager** in Details on their page (or in their drawer under People, Members). That manager approves their timesheets and time off; with no manager, owners do. A contractor starts with the Member role. Owners can change it in People (for example to Manager); they stay a contractor, paid through their invoices, until their contract is ended. A contractor who is a manager gets their own Finance (Invoices and Expenses) in the menu; an owner or Finance person who is a contractor finds theirs at the end of the Finance menu.

Finance can open the Contractors list and pages too, and add bank details, but cannot add, change or end contractors.

## What the signed contract sets up

When the contract is signed by everyone and sealed, Omnexiar sets the contractor up on its own. Nothing on the client side changes: a contractor's contract never sets a client's billing rate or a project budget.

| Contract | What is set up |
|---|---|
| Hourly | The hourly rate becomes their pay (cost) rate from the start of the pay period it was signed in. They invoice approved time at that rate. The estimate, if any, shows on their Invoices page as their budget |
| Fixed price | One payment to invoice for the price, due on the deadline. When the contract splits the price (part on signing, the rest on delivery), there are two payments |
| Milestones | One payment to invoice per milestone, with its title, fee and due date |

Each payment can be on one invoice only. If an invoice is deleted, its payments are free to invoice again.

If the contract is signed before they have created their account, the rest is set up when they join.

## Sending an invoice (contractors)

Open **Invoices** in the menu (on a phone, under **More**). The page shows your contract, your budget for hourly work, where you are paid, and your invoices.

When there is something to invoice, a **Ready to invoice** card says what: the approved hours not yet invoiced and what they come to, or the contract payments that are due. Hours still waiting for timesheet approval are shown too, so you know they are coming.

1. Choose **Invoice it now** on that card, or **New invoice**. Everything is filled in for you:
   - **Hourly**: the dates cover your approved, not-yet-invoiced time. As you change them you see the hours and the amount before anything is created. Only approved time that is not time off and not on another invoice is included, at your contract rate, one line per project.
   - **Fixed price or milestones**: the payments that are due are already ticked.
   - **Invoice number**: the next one after your last invoice (INV-007 → INV-008). **VAT / tax**: the rate you used last time. Change either if you need to.
2. Attach your own PDF if you have one (optional, PDF only, up to 10 MB). The total including VAT shows at the bottom.
3. Choose **Send for approval**. It is created, your PDF is attached and it goes to the owners and Finance in one step. **Save draft** keeps it to finish later instead.

If an owner or Finance sends it back, you see their reason on the invoice. Fix it (number, VAT, notes or PDF) and choose **Send again for approval**, or delete it and make a new one. You get a notification and an email when an invoice is approved, sent back or paid.

You can also add your bank details here when the workspace pays with Wise: any bank account in any country, in any currency Wise pays out to. Pick the account's currency and Omnexiar shows the fields Wise needs for it (for example sort code, IBAN, IFSC, CLABE, BSB or SWIFT), including any that depend on the country you pick. They are sent to Wise and Omnexiar keeps only the last digits.

## Approving and paying (owners and Finance)

Invoices arrive under Finance, **Bills**. Bills is always there for owners and Finance, even when the Invoicing module is off (Finance then shows only Bills). Owners and Finance get a notification and an email for each one. The tabs filter by **To approve**, **To pay**, **Sent back** and **Paid**. Drafts never show here.

- **Approve** an invoice that is waiting. Paying straight away? **Approve and pay with Wise** (or **Approve and record payment**) does both in one step.
- **Send back** with a reason. It goes back to the contractor to fix and resubmit. An approved invoice with no payments can also be sent back.
- **Record payment** for money paid outside Omnexiar: amount, date and reference. Part payments are allowed. The invoice is **Paid** once payments cover the total.
- **Pay with Wise** sends what is still due from the Wise balance to their bank account. It shows when Wise is connected and the contractor has bank details. Their account can be in another currency than the invoice: Wise converts. If you hold the invoice currency in Wise, exactly the amount due leaves that balance and is converted; otherwise they receive the amount due converted at Wise's rate, paid from your company currency balance. You confirm with your password. See [Wise payments](../admin/wise.md#paying-contractors).

Every step is in the audit log (Money).

## Cost and profit

Finance, **Profit** counts contractors as cost:

- Hourly contractors are in the time cost already, like everyone else: their hours times their contract rate.
- Fixed price and milestone invoices count as cost in the month they are approved, on the project the contractor works on (the first one ticked), excluding VAT. Invoices in another currency than the company's are left out, as they are for revenue.

## Rules that are not obvious

- A contractor only ever sees their own invoices, payments and contract. Members never see other people's rates or invoices.
- Approving and paying are for owners and Finance only. Ask Omnexiar and the MCP server cannot approve or pay contractor invoices.
- Managers see every contract, so they can see a contractor's signed rate on the contract itself.
