# Integrations and API keys

This page is for owners who connect Omnexiar to other services. It explains each card on the Integrations & API keys page, where saved keys are kept, and what happens when the server's secret changes.

Open Settings, **Integrations & API keys**. Only owners can open it. The page has five cards: AI assistant, Email, Wise payments, Push notifications and Single sign-on. Each card has a tag, **Connected** or **Not set up**, and most have a **Test connection** button.

## Set here, Environment, Not set

Every field shows where its value comes from:

| Tag | Meaning |
|---|---|
| Set here | A value saved in the app. Secret values show only the last four characters. Other values are shown in full |
| Environment | No value is saved in the app, but the server has one in its environment. It is used |
| Not set | There is no value anywhere |

The order of precedence is always the same: **a value saved in the app is used first, then the server's environment**. If you remove a value you saved, the server's own value is used again. This means a server that already has its keys in the environment keeps working, and you can take over any key from the app.

Nothing here is required in the server's environment. See [Deployment and operations](../deployment-and-operations.md) for which settings can still be set there.

## Saving, replacing and removing a key

1. Choose **Set** (or **Replace**) next to the field.
2. Enter the value and your own password. The password is checked on every save and remove. Five wrong passwords in 15 minutes lock the check for a while.
3. The value is checked for its form before it is saved, for example a mail server address must use the `smtp` or `smtps` scheme.

Keys are never shown again after you save them. Removing one asks for your password too. Changes reach other server instances within 30 seconds.

### How keys are stored

A saved value is encrypted with AES-256-GCM before it goes in the database. The encryption key is derived from the server's `AUTH_SECRET` setting, and the key's name is bound into the encrypted data, so a value cannot be moved to another field. Values are never sent to the browser, logged or written to the audit log. Only the name of a key is logged.

**If `AUTH_SECRET` is changed, every saved key becomes unreadable.** The field then shows "This saved value can't be read any more. Enter it again", and the server falls back to the environment value if there is one. Enter each key again after changing the secret. Changing `AUTH_SECRET` also signs everyone out and invalidates other things described in [Deployment and operations](../deployment-and-operations.md).

## The cards

### AI assistant

| Field | What it is |
|---|---|
| Anthropic API key | Lets Ask Omnexiar answer questions. Create one at console.anthropic.com |
| Model | Claude Opus 5.5 (most capable) is the default. Claude Sonnet 5.5 is faster and costs less |
| On for everyone | Shows or hides the Ask Omnexiar button for everyone. It can be switched on only when a key is set |

**Test connection** asks Anthropic whether the key works and can use the chosen model. See [AI assistant](../ai-assistant.md).

### Email

| Field | What it is |
|---|---|
| Mail server login | Like `smtps://<user>:<password>@smtp.example.com:465` |
| Default sender | Like `Omnexiar <no-reply@example.com>` |
| Trading name mailboxes | One login for each sending domain that a trading name uses |

**Test connection** checks the login. **Send me a test email** sends one to your address. See [Email](email.md).

### Wise payments

| Field | What it is |
|---|---|
| Wise API token | A personal token from Wise, 16 to 400 characters |
| Wise signing key (optional) | The private key for strong customer authentication |
| Wise environment | Live, or Wise's sandbox |

See [Wise payments](wise.md).

### Push notifications

Browser push keys are created automatically. Under **Use my own keys** you can set your own browser keys and the iPhone fields. See [Push notifications](push-notifications.md).

### Single sign-on

Five fields: identity provider address, client ID, client secret, button name and email domains. See [Single sign-on](single-sign-on.md).

## Test connection

**Test connection** runs a real check against the service and shows the result under the card: connected, or a plain reason such as "Anthropic rejected this key" or "The mail server refused the login". It does not change anything. Tests are limited to 10 a minute.

## What is recorded

The audit log has an entry **Integration key set** when you save a key (marked replaced or set) and **Integration key removed** when you remove one. Each entry names the field and the owner. Secret values are never in it. Changing the assistant model is recorded as a settings change. See [Settings](../user/settings.md).
