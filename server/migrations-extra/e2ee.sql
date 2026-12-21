-- End-to-end encrypted chat (e2ee area). Additive only, and safe to run again: the server applies every file in
-- server/migrations-extra at startup (migrations_extra.rs), so a deploy creates these tables on its own.
-- The server keeps only public keys, ciphertext and metadata here. It can't read messages or the key backup.

-- A person's identity key (Ed25519, from the identity account in their key backup). Safety numbers use it.
CREATE TABLE IF NOT EXISTS "E2eeIdentity" (
  "userId"    TEXT PRIMARY KEY REFERENCES "User"(id) ON DELETE CASCADE,
  "ed25519"   TEXT NOT NULL,
  "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "updatedAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- Each browser is a device with its own Olm account. `signature` is the identity key's signature over the device keys.
CREATE TABLE IF NOT EXISTS "E2eeDevice" (
  id           TEXT PRIMARY KEY,
  "userId"     TEXT NOT NULL REFERENCES "User"(id) ON DELETE CASCADE,
  "curve25519" TEXT NOT NULL,
  "ed25519"    TEXT NOT NULL,
  signature    TEXT NOT NULL,
  name         TEXT NOT NULL DEFAULT '',
  "createdAt"  TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "lastSeenAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "deletedAt"  TIMESTAMP(3)
);
CREATE INDEX IF NOT EXISTS "E2eeDevice_userId_idx" ON "E2eeDevice"("userId");

-- Published one-time keys (claimed once, then deleted) and each device's fallback key (kept until replaced).
CREATE TABLE IF NOT EXISTS "E2eeOneTimeKey" (
  "deviceId"  TEXT NOT NULL REFERENCES "E2eeDevice"(id) ON DELETE CASCADE,
  "keyId"     TEXT NOT NULL,
  key         TEXT NOT NULL,
  signature   TEXT NOT NULL,
  fallback    BOOLEAN NOT NULL DEFAULT false,
  "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY ("deviceId", "keyId")
);

-- Olm-encrypted to-device messages (room keys), queued until the device fetches and acknowledges them.
CREATE TABLE IF NOT EXISTS "E2eeToDevice" (
  id             BIGSERIAL PRIMARY KEY,
  "deviceId"     TEXT NOT NULL REFERENCES "E2eeDevice"(id) ON DELETE CASCADE,
  "senderId"     TEXT NOT NULL REFERENCES "User"(id) ON DELETE CASCADE,
  "senderDevice" TEXT NOT NULL,
  content        TEXT NOT NULL,
  "createdAt"    TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS "E2eeToDevice_deviceId_idx" ON "E2eeToDevice"("deviceId", id);

-- The key backup: a blob encrypted in the browser with a key derived from the person's recovery passphrase.
CREATE TABLE IF NOT EXISTS "E2eeBackup" (
  "userId"    TEXT PRIMARY KEY REFERENCES "User"(id) ON DELETE CASCADE,
  version     INTEGER NOT NULL DEFAULT 1,
  data        TEXT NOT NULL,
  "updatedAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- An encrypted chat message: "Message".body stays empty; this row holds the Megolm ciphertext.
CREATE TABLE IF NOT EXISTS "E2eeMessage" (
  "messageId" TEXT PRIMARY KEY REFERENCES "Message"(id) ON DELETE CASCADE,
  ciphertext  TEXT NOT NULL,
  "senderKey" TEXT NOT NULL,
  "deviceId"  TEXT NOT NULL,
  "sessionId" TEXT NOT NULL,
  "expiresAt" TIMESTAMP(3)
);
CREATE INDEX IF NOT EXISTS "E2eeMessage_expiresAt_idx" ON "E2eeMessage"("expiresAt") WHERE "expiresAt" IS NOT NULL;

-- Delivery receipts per message and member: delivered (two ticks) and read (two filled ticks).
CREATE TABLE IF NOT EXISTS "MessageReceipt" (
  "messageId"   TEXT NOT NULL REFERENCES "Message"(id) ON DELETE CASCADE,
  "userId"      TEXT NOT NULL REFERENCES "User"(id) ON DELETE CASCADE,
  "deliveredAt" TIMESTAMP(3),
  "readAt"      TIMESTAMP(3),
  PRIMARY KEY ("messageId", "userId")
);

-- Per-chat settings: the disappearing-messages timer (0 = off).
CREATE TABLE IF NOT EXISTS "ChannelE2ee" (
  "channelId"   TEXT PRIMARY KEY REFERENCES "Channel"(id) ON DELETE CASCADE,
  "timerSec"    INTEGER NOT NULL DEFAULT 0,
  "updatedAt"   TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "updatedById" TEXT
);

-- Notices shown in a chat: "<Name>'s security keys changed" (kind KEYS) and timer changes (kind TIMER).
CREATE TABLE IF NOT EXISTS "ChatNotice" (
  id          TEXT PRIMARY KEY,
  "channelId" TEXT NOT NULL REFERENCES "Channel"(id) ON DELETE CASCADE,
  kind        TEXT NOT NULL,
  "userId"    TEXT,
  "userName"  TEXT NOT NULL DEFAULT '',
  "timerSec"  INTEGER,
  "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS "ChatNotice_channelId_idx" ON "ChatNotice"("channelId", "createdAt");
