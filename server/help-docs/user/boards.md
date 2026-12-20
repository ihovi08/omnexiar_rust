# Boards and tasks

This page is for people who plan and do work in Omnexiar. It covers projects and boards, tasks, the task drawer, access, automations, Trash and archiving.

If your owner has switched the Boards module off, none of this appears. See [Modules](../admin/modules.md) (owners only).

## Projects and boards

A board is a set of columns with tasks in them. The Boards page has two views, **All boards** and **Portfolio**, and shows boards as a grid or a list. **+ New board** creates one with a name, an optional description and a colour. A new board starts with default columns. Anyone who is not a client can create a board.

A project holds boards and never tasks of its own: opening a project opens its first board, and a project with no boards only offers to create the first one. Projects that still had tasks of their own from before were given a board named **Tasks** holding them, automatically, when the app was updated. Its page is titled with the project name, and each board inside it is titled **Project ‣ Board**. Use **Add new** on a project to add a board. A new board copies the project's columns and members. A board can't have boards inside it, and you can't add one to an archived project.

Tasks live on boards, never on the project itself. A project with no boards yet shows **Start with a board**; once it has boards it opens on the first one. Older projects that still hold tasks of their own show them (you can open, edit and archive them), but you can't add new ones there: create a board and the project's tasks move into it. The server refuses a task added to a project from anywhere (the app, the API or an import) with "Add tasks to one of the project's boards." A Trello or Asana import creates a project with one board, **Tasks**, holding the imported cards.

The boards of a project show as pills under the header. People who can edit the project's boards can reorder them: drag a pill sideways, or focus it and press Space, move it with the arrow keys and press Space again (Enter still opens the board). On a phone, press and hold a pill and choose **Move to position…**. The new order is saved for everyone and shows on their screens straight away.

Each board has these views, switched at the top: **Board** (columns), **Table** and **Timeline**. All three use the full width of the page. **My tasks** shows only your own. **Finances** (owners, managers and finance) and **Project settings** are buttons in the header.

You can add, rename and delete columns. A column can only be deleted when it holds no tasks (archived ones included), and only by the board owner or a manager. Archived and view-only boards do not allow edits.

## Tasks

Click **Add task** in a column and type a title. Quick-add reads shortcuts in the same line:

| Shortcut | Sets | Examples |
|---|---|---|
| `@name` | Assignee, by first name or the start of the full name | `@tom` |
| `!priority` | Priority: low, medium, high, urgent (or 1 to 4) | `!high` |
| `^date` | Due date | `^fri`, `^tomorrow`, `^+3d`, `^2026-12-01` |
| `#label` | A label | `#backend` |

Example:

```
Fix login @tom !high ^fri #backend
```

That makes a task titled "Fix login", assigned to Tom, high priority, due next Friday, with the label backend. Words that are not a shortcut become the title. The default priority is medium. People are notified when a task is assigned to them.

### The task drawer

Click a task to open it. It has:

- **Status** (the column), **Assignee**, **Priority**, **Due date**, **Estimate (hours)** and **Labels**.
- **Blocker**: a note that marks the task Delayed and shows on the dashboard.
- **Description**, a **checklist** (add items with "+ Add an item"), comments and a time log.
- **Hide from client** on boards shared with a client.
- **Delete task** in the task menu.

Comments can have replies, reactions and attachments, and can be marked resolved. A comment marked internal is not shown to clients.

The start date must be on or before the due date. Anyone who can edit the board can change a task. Only the task's creator or assignee, the board owner, or a manager can delete it.

### Custom fields

The board owner or a manager can add up to 20 custom fields from the board menu, **Custom fields**. Types are text, number, date and select (with up to 20 options). Field names must be unique on a board. Changing a field's type clears its existing values.

## Members & access

A board is open to everyone in the workspace until you add a member. After that, only these people can see it:

- The board owner (the person who created it).
- Managers and owners.
- The members you added.

Each member is a **Viewer** (opens the board and comments) or an **Editor** (also changes tasks). When you add the first member you stay on the board as an editor. **Open to everyone** removes all members again. Only the board owner, a manager or an owner can change access. See [Roles and permissions](../roles-and-permissions.md).

## Automations

Open **Project settings** then **Manage automations**. A rule has one trigger, up to three conditions and one to five actions. A board can have up to 25 automations. Rules apply to the project and all its boards, and columns are matched by name.

| Part | Choices |
|---|---|
| Triggers | A task moves to a column, is created, is assigned, priority changes, the checklist is completed, a blocker is added |
| Conditions | Priority is, label has, assignee is, in column |
| Actions | Assign, set priority, move to a column, notify (assignee, creator, owner or a person), add a label, set a due date some days ahead, clear the blocker, post in a chat channel |

Changes made by an automation never start another automation, so rules cannot loop. **Templates** in the automations page start you from a ready-made rule, and a rule can be tested before you save it. Only the board owner or a manager can add or change rules.

### Archived tasks

Archive a task you want off the board without deleting it: from the card's **⋯** menu, the task drawer's **⋯** menu, the phone card sheet or task screen, or by dragging the card onto the **Archived** column. Anyone who can edit the board's tasks can archive and restore them.

The **Archived** column sits after the board's other columns and looks like them, with the archive icon, its name and the count; **+ Add column** comes after it. Each archived task is one line with its name and an arrow on the right: the arrow expands the row to show the assignee, due date, labels, the column it came from and when and by whom it was archived, with **Restore**, which puts the task back at the bottom of that column. Click the name to open the task read-only with a **Restore** button. On a phone, the Archived page works the same way and comes before the Add column page. Archived boards show the Archived column too, without Restore or Add column.

Archived tasks are hidden from the board's columns, Table, Timeline, My tasks, Overview and dashboard counts, search, the time tracker's task picker, workload planning and the client portal. Time already logged on them stays on timesheets, reports and invoices. The task's history records who archived and restored it.

## Trash and Undo

Deleting a task moves it to the board's **Trash** (board menu). A task stays there for 30 days and can be restored with its checklist, comments, history and time entries. After 30 days it is removed for good. Right after a delete you can also use Undo.

## Archive

An owner or manager can archive a project or a board. Archiving always asks first, saying what happens and that it can be restored. An archived project or board is read-only: it opens with a banner that says so, with **Restore** on the right for owners and managers. Restoring asks first, then the page updates. Archived boards are listed in **Project settings** with **Restore** and **Delete**. Deleting a project or board removes its tasks, comments and automations for good.

## Template boards

In **Project settings**, **Duplicate as a template board** creates a new board named "<name> — template" with the same columns and automations and no tasks. It is an ordinary board: rename it and add tasks to start a new project from it.

## Project settings and Portfolio

**Project settings** holds the name, colour and budget hours, **Members & access**, **Custom fields**, **Export CSV**, the automations list and the boards. **Portfolio** compares all your projects, including hours against budget and a forecast.

## Related pages

- [Times](times.md) for tracking time on tasks.
- [Client portal](client-portal.md) for sharing boards with clients.
