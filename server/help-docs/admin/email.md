# Email

This page is for owners who set up the mail server Omnexiar sends through. It covers the mail settings, trading-name mailboxes, the DNS checks, which emails are sent and what happens when email is not set up.

## Mail settings

Open Settings, **Integrations & API keys**, section **Email**. There are two fields:

| Field | What it is |
|---|---|
| Mail server login | The address and login of your mail server, in the form `smtps://<user>:<password>@smtp.example.com:465`. It must use the `smtp` or `smtps` scheme. It is stored encrypted |
| Default sender | Who emails come from, like `Omnexiar <no-reply@example.com>` |

**Test connection** checks the login. **Send me a test email** sends one to you. See [Integrations and API keys](integrations-and-api-keys.md).

## Trading names and mailboxes

A trading name is the brand a client sees. Set trading names in Settings, **Trading names**. Each name has a display name, a sender address, a reply-to address, a logo, colours and a legal footer. A client picks its trading name in People, Clients.

Emails to your own team always use the default Omnexiar sender. Emails to a client, including sign-in, password and two-factor emails, use that client's trading name.

A trading name sends from its own address only when its sending domain is verified and its mailbox login is saved. Until then, its emails go from the default sender with the trading name shown as the sender's name, and replies go to the trading name's address. Add the mailbox login under **Trading name mailboxes** on the Integrations page.

### DNS checks

For each sending domain, Trading names shows the records to add where the domain is hosted, and **Check again** looks them up. Three records are checked:

- **SPF**: a TXT record on the domain that includes your mail provider. The default include is `_spf.mail.hostinger.com`. Set `MAIL_SPF_INCLUDE` on the server for another provider.
- **DKIM**: a signing key published under a selector. The checker looks for the selectors used by Hostinger Email, Proton, Google and Microsoft, and a self-managed one. Set `MAIL_DKIM_SELECTORS` on the server to change the list.
- **DMARC**: a TXT record at `_dmarc` on the domain that starts with `v=DMARC1`.

A record that is present but wrong shows as waiting. A missing one shows as missing.

## Which emails Omnexiar sends

- Invitations to join, password reset links, two-factor recovery alerts and sign-in emails.
- Contract emails: signing request, reminder, one-time code and completion.
- Invoice emails with the PDF, and payment reminders.
- Client portal invitations.
- Notification emails and the daily summary, when people have them on.
- Timesheet reminders, when the owner switches the email channel on.

## When email is not set up

In production, anything that needs email fails with a message that email is not set up. Sending an invoice by email is refused, and the dialog offers **I'll send it myself** so you can download the PDF and mark the invoice as sent. Contract sends are saved and then report which emails failed. Invitations show a link you can copy and send yourself. When running on a developer's computer with no mail login, emails are printed in the server log instead.

Set up email before you invite people or send contracts.
