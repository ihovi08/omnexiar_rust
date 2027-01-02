-- Task comments can be edited by their author: when it last was (shown as "edited"). Additive and safe to run again.
ALTER TABLE "Comment" ADD COLUMN IF NOT EXISTS "editedAt" TIMESTAMP(3);
