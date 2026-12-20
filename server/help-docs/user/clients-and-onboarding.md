# Clients and onboarding

This page is for owners, managers and finance, who add clients, invite their people and set how they are billed. It covers People, Clients: the client record, onboarding steps, portal invitations, billing settings and deleting a client.

Clients themselves do not see this page. They see the portal described in [Client portal](client-portal.md).

## Where to find it

Open **People**, then the **Clients** tab. Owners and managers can open it. Finance can open it while the Invoicing module is on. Members cannot.

The tab lists everyone you work for, where each is in onboarding, how they are billed and what each project earns. The buttons at the top are **Invoice a client** (a one-off invoice, for work that needs billing before a contract is signed) and **New client**. Only owners and finance can create or edit a client record and its billing. Owners create clients through a contract: **Start with contract**.

## Onboarding steps and statuses

Each client moves through three steps:

1. **Contract.** The contract is a draft, then sent, then signed.
2. **Portal access.** The client's people are invited to the portal. This starts when the contract is signed.
3. **Invoicing.** Invoices unlock after signing.

The status shown on the list is worked out from what exists:

| Status | Meaning |
|---|---|
| Draft | No contract has been sent and there are no invoices |
| Contract sent | A contract is waiting for a signature |
| Active | A contract is completed, or at least one invoice has been sent or paid |
| Overdue | A sent invoice is past its due date |

A client's contracts are the ones linked to its projects, plus any contract whose signers are the client's people.

## The client record

A client record holds the name, a billing contact and email, the currency, payment terms in days, the VAT number, whether reverse charge applies, the country, the trading name the client sees on emails and invoices, and the fields an invoice must carry (for example a PO number). Currency and billing terms take effect when the contract is signed. See [Finance and invoicing](finance-and-invoicing.md).

## People and portal invitations

A client's people are its contacts plus its portal accounts and open invitations, matched by email address.

- Add people to a client, then **invite** them. An invitation is single use, expires after 7 days and works only for the invited address. You can resend it.
- When the contract is signed, the people to invite are invited automatically.
- Inviting people creates a board named after the client, shared with them, a client notes space and a client chat channel, if there is none yet. Other boards are never shared silently.
- Someone who already has a staff account cannot also be a client person.
- **Remove** a person to delete their contact entry, deactivate their portal account and sign them out, and cancel any open invitation.
- Owners and managers can switch a client's access off. Client access can also end on a date.

Owners, managers and finance can manage a client's people. Only owners can delete a client.

## Billing

A client has one billing rate at a time, with a history. See [Finance and invoicing](finance-and-invoicing.md) for the four modes and the **Applies from** date. A rate can come from the signed contract, or an owner or finance user can set it by hand. Every change is recorded in the audit log with the old and new rate.

## Trading names

Each client can have a trading name, the brand that appears on its emails, invoices and contracts. Trading names are set in Settings. See [Settings](settings.md) and [Email](../admin/email.md).

## Deleting a client

Only owners can delete a client. The dialog first shows what goes with it: all its invoices (drafts and issued, with payments and credit notes), its contracts (with signers and audit trails), its people, rates, billing and its portal, including shared chats. The projects stay, without a client. You must type the client's exact name to confirm. Export issued invoices first, because they are accounting records. A signed copy of a deleted contract can no longer be checked on Verify.
