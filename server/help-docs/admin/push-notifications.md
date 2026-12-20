# Push notifications

This page is for owners who manage alerts in browsers and on iPhone. It covers browser push, using your own keys, iPhone push and the switches each person has.

Notifications also appear in the bell in the header and, if people choose, by email. See [Settings](../user/settings.md).

## Browser push

Browser push works without set-up. The first time it is needed, the server creates a key pair (called VAPID keys) and keeps it in the database, with the private key encrypted. Each person then turns on browser notifications for their browser from the banner or from Settings, Notifications. Browsers that revoke the permission are forgotten automatically.

Only links inside Omnexiar are sent, and the text is cut to a short length.

### Using your own keys

In Settings, **Integrations & API keys**, section **Push notifications**, choose **Use my own keys** and set:

| Field | What it is |
|---|---|
| Browser push public key | The public VAPID key, 80 to 100 letters, numbers, dashes and underscores |
| Browser push private key | The matching private key. Stored encrypted |
| Browser push contact | A `mailto:` or `https://` address that identifies you to the push services |

Changing these keys disconnects every browser that already turned notifications on, and people must turn them on again.

## iPhone push

iPhone push needs the Omnexiar iPhone app and an Apple Developer account. Set these under **Use my own keys**, in the iPhone app group:

| Field | What it is |
|---|---|
| iPhone push key ID | The 10-character key ID from Apple |
| iPhone push team ID | Your 10-character Apple developer team ID |
| iPhone push key file | The whole `.p8` file, including the BEGIN and END lines |
| iPhone app ID | The app's bundle ID |
| iPhone push environment | Production for TestFlight and App Store builds, sandbox for builds run from Xcode |

Nothing is sent to iPhones until all of the first four are set. Device tokens that Apple reports as gone are deleted. The `.p8` key is stored encrypted and never shown again.

## Per-person switches

Each person controls their own alerts in Settings, Notifications:

- Which events reach them in the app and by email. Push follows the in-app choice.
- A daily summary, quiet hours (18:00 to 08:00, in the company timezone) and **Mute weekends**. Signature requests and direct messages still get through quiet hours.
- Browser notifications, and the desktop app's native notifications.
- On iPhone, the app's own notification switch in iPhone Settings.

Owners can also set reminders for timesheets, which can use push. See [Times](../user/times.md).
