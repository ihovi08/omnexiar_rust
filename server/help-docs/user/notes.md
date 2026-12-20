# Notes

This page is for staff who write pages in Notes: specs, runbooks, meeting notes and decisions. It covers spaces and pages, blocks, sharing, history, comments, import and sharing with a client.

If your owner has switched the Notes module off, Notes does not appear. See [Modules](../admin/modules.md).

## Spaces and pages

A space is a folder of pages. A page can have sub-pages. Each person also has a private space.

- **Private pages** are only for you. Nobody else can open them, and that includes owners. They cannot be shared with other people or with a client.
- **Shared spaces** have a general access setting: **Can edit**, **Can view** or restricted to the people you add. A space can be linked to a board so notes and tasks stay together.

Start a page blank, or from a template: Software spec, Runbook, Decision record (ADR), API reference, Meeting notes and Release notes.

## Writing

Type `/` on an empty line to open the block menu. The blocks are:

| Group | Blocks |
|---|---|
| Basic | Text, Heading 1, 2 and 3, Bulleted list, Numbered list, To-do list, Quote, Callout, Toggle, Divider, Code, Table |
| Omnexiar | Task from a board, Contract link, Timesheet summary, Link to page, Mention a person |

A task block is a live card with status, assignee and timer. A contract link shows signing status. A timesheet summary shows hours on a project. Each reader sees these only if they can open the item. Mention a person with `@` to notify them about the page.

Several people can edit one page at once. You see who is typing.

## Sharing and access

Four levels apply to a person on a space or a page:

| Level | What it allows |
|---|---|
| Full access | Edit, and share with others |
| Can edit | Edit content, not sharing |
| Can comment | Comment and suggest, no edits |
| Can view | Read only |

How the level is worked out:

- A space gives everyone its general access level. A person added by name gets the level you set, even if it is lower.
- A page takes its parent's level unless you add a person to that page. A page can be **Restricted** so that only its owner and the people added to it can open it.
- Owners can open every page except other people's private spaces.
- Client accounts never reach internal notes.

## Comments and history

Select text or use the comment button to comment. Comments can be marked resolved. **History** lists up to the last 100 saved versions of a page, and you can restore an earlier one.

## Trash and duplicates

Moving a page to Trash also moves its sub-pages. It can be restored for 30 days. You can also duplicate a page, move it to another space, mark it a favourite and search all pages you can open.

## Import

Import a Markdown (`.md`, `.markdown`) or text (`.txt`) file into a space. A first line starting with `#` becomes the page title. Headings, lists, to-dos, quotes, code, tables and dividers are kept. Files can be up to 300,000 characters.

## Sharing with a client

A page or space that belongs to a board with a client can be shared with that client. In the share menu, switch on **Share to <client> portal**. Only people with Full access can do this, and private pages cannot be shared. The client's contacts can then read it under **Notes** in their menu. They can view a page but not edit it, and comments marked internal stay hidden.

If a space belongs to a client company, an owner can let that client edit its pages or keep them read-only. Clients see plain text only: mentions, task cards and embeds are left out. See [Client portal](client-portal.md).
