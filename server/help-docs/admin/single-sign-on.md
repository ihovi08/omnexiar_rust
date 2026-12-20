# Single sign-on

This page is for owners who want people to sign in with a company identity provider such as Okta, Microsoft Entra ID or Google Workspace. It covers the set-up steps, the rules, how two-factor authentication fits in, and how to test.

Omnexiar uses OpenID Connect with the authorization code flow and PKCE. Sign-in stays invite-only: SSO never creates an account.

## Before you start

You need an owner account, the address of your identity provider's OpenID Connect service, and permission to create an app there.

## Set-up

1. In your identity provider, create an OpenID Connect web app.
2. Set its redirect URL to `https://YOUR-DOMAIN/api/auth/sso/callback`. Use your real Omnexiar address. Omnexiar builds this URL from the server's `APP_URL` setting, so that must be your public address.
3. Copy the client ID and client secret.
4. In Omnexiar open Settings, **Integrations & API keys**, section **Single sign-on**, and set the five fields:

| Field | What to put in it |
|---|---|
| Identity provider address | The `https://` address of your provider, like `https://acme.okta.com`. It must serve `/.well-known/openid-configuration` |
| Client ID | From the app you created |
| Client secret | From the same app. It is stored encrypted and never shown again |
| Button name | The name on the sign-in button, for example Okta. Up to 40 characters |
| Email domains | Optional. The domains that sign in this way, separated by commas, for example `example.com` |

Only the first three are needed. The address, client ID and client secret together switch SSO on. Each change asks for your password. See [Integrations and API keys](integrations-and-api-keys.md).

5. Choose **Test connection**. It checks that Omnexiar can read your provider's settings. It does not sign anyone in.

## Rules

- **Invite-only.** A person must already have an active Omnexiar account with the same email address. If not, SSO refuses them with a message that there is no account. Invite people first in People.
- **Verified email.** The provider must report a verified email address.
- **Domains.** The optional list of email domains is shown on the single sign-on screen. It does not stop anyone from signing in with a password.
- **Roles are not mapped.** Each person's role is set in People. Group-to-role mapping and SCIM are not available.
- **Failed attempts** (no account, deactivated account) are written to the audit log, and successful ones are too.

## Two-factor authentication

If your provider says it already used a second factor (it reports `mfa`, `otp`, `hwk`, `swk`, `sms` or `fido` in the sign-in token), Omnexiar accepts that. If not, and the person has turned on two-factor in Omnexiar, they still enter their authenticator code. Roles that must use two-factor still have to set it up in Omnexiar. See [Roles and permissions](../roles-and-permissions.md).

## Testing

1. Keep one owner signed in with a password in another browser.
2. Sign out in a private window and choose the SSO button on the sign-in page.
3. Sign in at the provider. You should land in Omnexiar.
4. Check the audit log for a sign-in entry that says SSO.

If it fails, the sign-in page shows why: provider off, no account, or an expired attempt. Check the redirect URL first.

## Removing SSO

Use **Remove** on the three required fields. People then sign in with their passwords again.
