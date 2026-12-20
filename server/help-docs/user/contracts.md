# Contracts

This page is for people who create, send, sign or check contracts in Omnexiar. Owners create and send contracts. Everyone else can open the contracts they are allowed to see.

If your owner has switched the Contracts module off, none of this appears. See [Modules](../admin/modules.md).

## Who can do what

| Action | Owner | Manager | Finance and member |
|---|---|---|---|
| Create, save, send and void a contract | Yes | No | No |
| Create templates, clauses, folders and branding | Yes | No | No |
| See the contract list | All contracts | All contracts | Only contracts they created or must sign |
| Sign a contract they are named on | Yes | Yes | Yes |

Clients see only the contracts they are a signer on. See [Roles and permissions](../roles-and-permissions.md) and [Client portal](client-portal.md).

## Templates and clauses

**Contracts, Templates** holds reusable contracts with `{{variables}}` and a **Clause library**. Owners create a template, add clauses, and publish it. A published template can be used to make contracts. One template can be the default for new contracts. Templates keep a version number and a count of how often they were used. A template can have its own logo and letterhead, which are then locked for every contract made from it.

## Contract types

A contract has a type that shapes the payment terms and the schedule page: **Milestones**, **Fixed price**, **Hourly**, **Monthly retainer** or **Legal only**. The fees you enter here can also feed project finances and invoicing. See [Finance and invoicing](finance-and-invoicing.md).

## The new contract wizard

Choose **New contract**. The page asks, in order:

1. **Client.** Pick an existing client or add a new one on the spot.
2. **Contract type** and its fees (for milestones: name, due date and fee), the payment terms and the currency.
3. **Title** and **Template**. The client, rate and payment terms are filled in for you. **Open full editor** lets you edit the text.
4. **Folder**, optional.
5. **Signers.** Each signer has a name and email. Switch on **Sign in order** to send the contract to one signer after the other. You can add yourself as a signer.
6. **Branding.** Pick the trading name, logo and page template. The defaults follow the client's trading name.

Then **Save draft** or **Send for signature**. Only the owner who made a draft can edit it, and only while it is a draft. Placeholders such as `{{rate}}` must be filled in before it can be sent.

## Sending and signing

When a contract is sent, its text is frozen and a fingerprint (SHA-256) of the exact text is stored. Each signer gets an email with a link.

On the signing page a signer:

1. Reads the contract.
2. **Verifies identity.** Workspace members who are signed in are recognised. Everyone else asks for a one-time code by email. The code has six digits, lasts 10 minutes and allows 5 attempts. A signer can ask for at most 5 codes an hour.
3. Ticks two boxes: agreement to use electronic records and signatures, and intent to sign and be bound.
4. Draws a signature, types their full name or uploads an image (PNG or JPG, up to 2 MB), checks the preview and signs.

A signer can also **Decline to sign** and give a reason. That closes the contract for everyone.

Every step is recorded in the contract's audit trail with time, IP address and browser. Each event stores a hash that includes the one before it, so a changed row breaks the chain. The contract page shows whether the chain is intact.

## Completion and the sealed PDF

When every signer has signed, Omnexiar builds the PDF with the contract text, the signatures and a certificate of completion that carries the audit trail. It then adds a digital seal. Each signer gets a copy, and the owner and signers can download it.

## Verify

Anyone can open **Verify a document** (`/verify`) without signing in. Upload a PDF made by Omnexiar and it checks the seal, whether any bytes were added after sealing, the file's fingerprint against its records and the audit chain. You can also open the PDF in Adobe Acrobat to check the seal there. A self-signed seal shows as "unknown signer" in Acrobat until the certificate is trusted. See [Architecture](../architecture.md).

## Status, reminders, void and delete

| Status | Meaning |
|---|---|
| Draft | Not sent. The owner can edit or delete it |
| Sent | Waiting for signatures |
| Completed | Everyone signed and the PDF is sealed |
| Declined | A signer declined |
| Voided | An owner cancelled it. Give a reason |

- **Remind** a signer who has not signed. A signer can be reminded once every 6 hours.
- **Void** a contract that is a draft, sent or declined. A completed contract cannot be voided.
- **Delete** (owners) removes a contract of any status with its signers, audit trail and sealed PDF. A signed copy can then no longer be checked on Verify. The action is recorded in the audit log.
- An owner can send up to 20 contracts a day one by one.

## Change requests

If time was logged on tasks outside a contract's scope, the owner can raise a change request from that contract. It creates a draft contract that lists those tasks with their hours and prices the extra work from the original contract. It is a normal draft: review it, then send it.

## Folders

Owners organise contracts in folders (nested, with unique names within a parent). Move a contract between folders, or leave it under **Not in a folder**.

## Bulk send

**Bulk send** sends one published template to many people. Add up to 100 recipients (name, email and the values for the template's variables), review, and send. The limit is 200 contracts a day for each sender, and 10 bulk requests an hour.
